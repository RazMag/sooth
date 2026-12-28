//! One round of a sync.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use host::files::{FilePath, Tree};
use host::systemd::{Action, Active, UnitState};
use quadlet::image::{ImageRef, image_line};
use quadlet::{ServiceName, UnitKind, refs};

use crate::git::{APPLIED, Repo, is_or_is_in};
use crate::machine::Machine;
use crate::plan::{Name, Plan, Work, places};
use crate::record::{Failure, Notes, Record, Step, short};
use crate::settings::Settings;
use crate::staged::Quadlets;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Everything is as in the repository. This says what was done.
    Done(String),
    /// Not everything is, but that is no news.
    StillFailing(Failure),
    Failed(Failure),
}

/// How a round ended that didn't fail.
enum Round {
    Changed(String),
    /// The server had nothing new, or nothing worth trying again.
    Nothing(String),
}

pub struct Sync<M> {
    settings: Settings,
    machine: M,
    repo: Repo,
    notes: Notes,
    /// Whether the server has said what it has.
    asked: AtomicBool,
}

/// Puts a step to an error.
fn at<E: fmt::Display>(step: Step, commit: Option<&str>) -> impl Fn(E) -> Failure {
    move |e| Failure::new(step, commit, e)
}

fn is_up(state: Option<&UnitState>) -> bool {
    state.is_some_and(|state| {
        matches!(
            state.active,
            Active::Active | Active::Activating | Active::Reloading
        )
    })
}

/// Up, or meant to be.
fn is_wanted(state: Option<&UnitState>) -> bool {
    is_up(state) || state.is_some_and(|state| state.active == Active::Failed)
}

impl<M: Machine> Sync<M> {
    pub fn new(settings: Settings, machine: M) -> Self {
        Self {
            repo: Repo::new(&settings),
            notes: Notes::new(settings.own_state()),
            settings,
            machine,
            asked: AtomicBool::new(false),
        }
    }

    pub async fn run(&self) -> Outcome {
        let mut record = self.notes.record();
        let round = self.round(&record).await;
        // Only people miss it if this doesn't work.
        if let Ok(head) = self.repo.head().await {
            let mut state = self.notes.state();
            state.update(head, self.asked.load(Ordering::Relaxed));
            let _ = self.notes.set_state(&state);
        }
        let (outcome, saved) = match round {
            Ok(Round::Changed(said)) => {
                let saved = self.notes.set_record(&Record::default());
                (Outcome::Done(said), saved)
            }
            Ok(Round::Nothing(commit)) => {
                // Whatever was in the way before, isn't any more.
                record.waiting = None;
                let about = |failure: &Failure| failure.commit.as_ref() == Some(&commit);
                record.commit = record.commit.filter(about);
                let saved = self.notes.set_record(&record);
                let outcome = match record.commit {
                    Some(failure) => Outcome::StillFailing(failure),
                    None => Outcome::Done(format!("up to date at {}", short(&commit))),
                };
                (outcome, saved)
            }
            Err(failure) => {
                let is_new = record.add(failure.clone());
                let saved = self.notes.set_record(&record);
                let outcome = match is_new {
                    true => Outcome::Failed(failure),
                    false => Outcome::StillFailing(failure),
                };
                (outcome, saved)
            }
        };
        match saved {
            Ok(()) => outcome,
            Err(e) => Outcome::Failed(Failure::new(
                Step::Prepare,
                None,
                format!("can't write to {}: {e}", self.settings.state.display()),
            )),
        }
    }

    async fn round(&self, record: &Record) -> Result<Round, Failure> {
        let repo = &self.repo;
        repo.prepare().await.map_err(at(Step::Prepare, None))?;
        if let Some(plan) = self.notes.unfinished() {
            let said = self.carry_out(&plan, true).await?;
            println!("finished what was interrupted: {said}");
        }
        let link = self.link()?;
        let is_shown = link.as_deref() == Some(&*self.leads_to());
        let head = repo.commit("HEAD").await;
        let head = head.map_err(at(Step::Prepare, None))?;
        let edited = match &head {
            Some(_) => repo.edited().await.map_err(at(Step::Prepare, None))?,
            None => Vec::new(),
        };
        let discarded = self.notes.take_discarded();
        let kept = edited.iter().filter(|file| !discarded.contains(file));
        let kept: Vec<_> = kept.cloned().collect();

        let fetched = repo.fetch().await;
        self.asked.store(fetched.is_ok(), Ordering::Relaxed);
        if !kept.is_empty() {
            // Those that are in the repository by now are no edits any more.
            let kept = match &fetched {
                Ok(new) => repo.differing(new, &kept).await,
                Err(_) => Ok(kept),
            };
            let kept = kept.map_err(at(Step::Prepare, None))?;
            if !kept.is_empty() {
                return Err(Failure::edited(kept));
            }
        }
        let new = fetched.map_err(at(Step::Fetch, None))?;
        if let Some(head) = &head {
            self.refuse_own_commits(head, &new).await?;
        }
        let is_there = head.as_ref() == Some(&new);
        let was_refused = record.commit.as_ref().is_some_and(|failure| {
            failure.commit.as_ref() == Some(&new) && failure.step != Step::Start
        });
        if edited.is_empty() && (is_there && is_shown || was_refused) {
            return Ok(Round::Nothing(new));
        }
        // The edits go away all the same if the new commit can't be used.
        if let Some(head) = head.clone().filter(|_| was_refused) {
            let said = self.go_to(&head, Some(&head), &edited, link).await?;
            println!("{said}");
            return Ok(Round::Nothing(new));
        }
        let said = self.go_to(&new, head.as_deref(), &edited, link).await?;
        Ok(Round::Changed(said))
    }

    /// From what is there now to a commit, without the edits.
    async fn go_to(
        &self,
        new: &str,
        head: Option<&str>,
        edited: &[String],
        link: Option<String>,
    ) -> Result<String, Failure> {
        let repo = &self.repo;
        let is_shown = link.as_deref() == Some(&*self.leads_to());
        // If something else is shown so far, every file is another one.
        let files = match head {
            Some(head) if is_shown => repo.changed(head, new).await,
            _ => repo.files(new).await,
        };
        let mut files = files.map_err(at(Step::Prepare, None))?;
        files.extend(edited.iter().cloned());
        let copy = self.settings.own_state().join("next");
        let copied = repo.copy(new, &copy).await;
        copied.map_err(at(Step::Prepare, Some(new)))?;
        let plan = self.plan(new, &files, is_shown).await;
        let removed = repo.remove_copy(&copy).await;
        let mut plan = plan?;
        removed.map_err(at(Step::Prepare, Some(new)))?;
        plan.before = head.map(str::to_string);
        plan.link_before = link;
        plan.stash = !edited.is_empty();
        self.carry_out(&plan, false).await
    }

    /// Where the link in the quadlet folder has to lead.
    fn leads_to(&self) -> String {
        let path = self.repo.folder.join(self.settings.path.as_str());
        // Without a path there would be a slash at the end.
        let path: PathBuf = path.components().collect();
        path.to_string_lossy().into_owned()
    }

    /// Where it leads now. It's a failure if something else is in its place.
    fn link(&self) -> Result<Option<String>, Failure> {
        let place = self.settings.shown_at();
        let taken = |what: &str| {
            let reason = format!("there is already {what} at {}", place.display());
            Err(Failure::new(Step::Prepare, None, reason))
        };
        match fs::read_link(&place) {
            Ok(to) if to.starts_with(self.settings.own_state()) => {
                Ok(Some(to.to_string_lossy().into_owned()))
            }
            Ok(_) => taken("another link"),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(_) => match fs::read_dir(&place).map(|mut entries| entries.next()) {
                Ok(None) => Ok(None),
                Ok(Some(_)) => taken("a folder"),
                Err(_) => taken("something"),
            },
        }
    }

    fn set_link(&self, to: Option<&str>) -> io::Result<()> {
        let place = self.settings.shown_at();
        let Some(to) = to else {
            return match fs::remove_file(place) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        };
        if let Some(folder) = place.parent() {
            fs::create_dir_all(folder)?;
        }
        // An empty folder may be in its place.
        let _ = fs::remove_dir(&place);
        // One step, so that systemd never finds nothing there.
        let new = self.settings.quadlets.join(".sooth-sync.new");
        let _ = fs::remove_file(&new);
        symlink(to, &new)?;
        fs::rename(new, place)
    }

    /// A branch that was rewritten on the server is followed. Commits that were
    /// made here are kept.
    async fn refuse_own_commits(&self, head: &str, new: &str) -> Result<(), Failure> {
        let ours = async {
            let applied = self.repo.commit(APPLIED).await?;
            Ok(applied.as_deref() != Some(head) && !self.repo.includes(new, head).await?)
        };
        match ours
            .await
            .map_err(at::<crate::git::GitError>(Step::Prepare, None))?
        {
            false => Ok(()),
            true => Err(Failure::new(
                Step::Prepare,
                None,
                "there are commits on this machine that aren't in the repository",
            )),
        }
    }

    /// Works out what the commit means, and gets everything ready for it. Nothing
    /// that runs has changed when this is over.
    async fn plan(&self, new: &str, files: &[String], is_shown: bool) -> Result<Plan, Failure> {
        let folder = self.settings.folder.as_str();
        let path = self.settings.path.as_str();
        let refused = |reason: String| Err(Failure::new(Step::Check, Some(new), reason));
        let copy = self.settings.own_state().join("next").join(path);
        if !copy.is_dir() {
            return refused(format!("there is no folder {path} in the repository"));
        }
        let read = Quadlets::read(&copy, folder);
        let next = read.map_err(at(Step::Prepare, Some(new)))?;
        if !next.not_text.is_empty() {
            let names: Vec<_> = next.not_text.iter().map(FilePath::as_str).collect();
            return refused(format!("not text: {}", names.join(", ")));
        }
        let now = Quadlets::read(&self.settings.quadlets, "");
        let now = now.map_err(at(Step::Prepare, Some(new)))?;

        let is_ours = |file: &&FilePath| is_or_is_in(file.as_str(), folder);
        let old = now.texts.keys().chain(&now.not_text).filter(is_ours);
        let gone = old.filter(|file| !next.texts.contains_key(file));
        let mut changes: Vec<_> = gone.map(|file| (file.clone(), None)).collect();
        let there = next.texts.iter();
        changes.extend(there.map(|(file, text)| (file.clone(), Some(text.clone()))));
        let check = self.machine.check(&changes).await;
        let check = check.map_err(at(Step::Prepare, Some(new)))?;
        if !check.errors.is_empty() {
            return refused(check.errors.join("; "));
        }
        for warning in &check.warnings {
            println!("{warning}");
        }

        let shown_at = self.settings.shown_at();
        let mut plan = Plan::new(&check, &places(files, path, &shown_at.to_string_lossy()));
        plan.commit = new.to_string();
        let is_read = |file: &String| {
            let inside = match path {
                "" => Some(file.as_str()),
                path => file.strip_prefix(path).and_then(|f| f.strip_prefix('/')),
            };
            let file = inside.and_then(|file| FilePath::parse(&format!("{folder}/{file}")));
            file.is_some_and(|file| file.is_quadlet() || file.is_drop_in())
        };
        plan.reload = !is_shown
            || !plan.load.is_empty()
            || !check.lost.is_empty()
            || files.iter().any(is_read);

        let in_the_way = self.repo.in_the_way(new).await;
        let in_the_way = in_the_way.map_err(at(Step::Prepare, Some(new)))?;
        if !in_the_way.is_empty() {
            let names = in_the_way.join(", ");
            let reason =
                format!("these files aren't from the repository, but it has them too: {names}");
            return Err(Failure::new(Step::Prepare, Some(new), reason));
        }

        let all: Vec<_> = plan.stop.iter().chain(&plan.restart).collect();
        let states = self.states(all.into_iter()).await;
        let states = states.map_err(at(Step::Prepare, Some(new)))?;
        plan.stop.retain(|work| is_wanted(states.get(&work.name.0)));

        let others = now.texts.into_iter().filter(|(file, _)| !is_ours(&file));
        let tree = Tree::of(others.chain(next.texts));
        let wanted = plan.restart.iter();
        let wanted = wanted.filter(|work| is_wanted(states.get(&work.name.0)));
        let to_run = wanted.chain(&plan.start);
        let to_run: BTreeSet<_> = to_run.map(|work| &work.name.0).collect();
        let images = self
            .images(&tree, &to_run)
            .await
            .map_err(at(Step::Prepare, Some(new)))?;
        let missing = self.machine.missing_images(&images).await;
        for image in missing.map_err(at(Step::Prepare, Some(new)))? {
            println!("downloading {image}");
            let pulled = self.machine.pull(&image).await;
            pulled.map_err(|e| Failure::new(Step::Pull, Some(new), format!("{image}: {e}")))?;
        }
        Ok(plan)
    }

    /// The images these services run, as far as a plain download gets them. The
    /// others come when the service starts.
    async fn images(
        &self,
        tree: &Tree,
        services: &BTreeSet<&ServiceName>,
    ) -> host::Result<Vec<String>> {
        let all = host::model::whole(tree);
        let variables = self.machine.variables().await?;
        let mut images = BTreeSet::new();
        for unit in &all {
            if unit.kind() != UnitKind::Container || !services.contains(&unit.service()) {
                continue;
            }
            let Ok(line) = image_line(unit, &all) else {
                continue;
            };
            // An `.image` can say how to log in, or for which kind of machine it is.
            let has_more = line.unit.kind() == UnitKind::Image
                && line.unit.file.entries().any(|entry| {
                    entry.section == UnitKind::Image.section() && entry.key != "Image"
                });
            let image = refs::filled_in(line.unit, line.value, &variables);
            let image = image.filter(|image| !image.contains('%') && !has_more);
            let is_local = |image: &str| ImageRef::parse(image).is_none_or(|i| i.is_local());
            images.extend(image.filter(|image| !is_local(image)).map(String::from));
        }
        Ok(images.into_iter().collect())
    }

    async fn states(
        &self,
        work: impl Iterator<Item = &Work>,
    ) -> host::Result<BTreeMap<ServiceName, UnitState>> {
        let services: Vec<_> = work.map(|work| work.name.0.clone()).collect();
        match services.is_empty() {
            true => Ok(BTreeMap::new()),
            false => self.machine.states(&services).await,
        }
    }

    /// Changes the files and the services. `again` if the last attempt was ended
    /// in the middle.
    async fn carry_out(&self, plan: &Plan, again: bool) -> Result<String, Failure> {
        let commit = Some(&*plan.commit);
        if !again {
            let saved = self.notes.set_unfinished(Some(plan));
            saved.map_err(at(Step::Prepare, commit))?;
        }
        let done = self.change(plan, again).await;
        // Finished either way: a failure has been undone, or can't be.
        let forgotten = self.notes.set_unfinished(None);
        let said = done?;
        forgotten.map_err(at(Step::Update, commit))?;
        Ok(said)
    }

    async fn change(&self, plan: &Plan, again: bool) -> Result<String, Failure> {
        let commit = Some(&*plan.commit);
        // While their files are there: without them systemd doesn't know how to
        // clean up after a container.
        for work in &plan.stop {
            let service = &work.name.0;
            let problem = match self.machine.act(service, Action::Stop).await {
                Ok(outcome) => outcome.problem,
                Err(e) => Some(e.to_string()),
            };
            // The last attempt may have stopped it, and removed its file.
            if let Some(problem) = problem.filter(|_| !again) {
                let reason = format!("{service}: {problem}");
                let reason = self.with_restored(reason, plan).await;
                return Err(Failure::new(Step::Stop, commit, reason));
            }
        }

        let updated = match self.repo.put(&plan.commit, again || plan.stash).await {
            Ok(()) => self
                .set_link(Some(&self.leads_to()))
                .map_err(|e| format!("can't make the link: {e}")),
            Err(e) => Err(e.to_string()),
        };
        if let Err(reason) = updated {
            let reason = self.undo(reason, plan).await;
            return Err(Failure::new(Step::Update, commit, reason));
        }

        if plan.reload
            && let Err(reason) = self.load(&plan.load).await
        {
            let reason = self.undo(reason, plan).await;
            return Err(Failure::new(Step::Load, commit, reason));
        }

        let (said, problems) = self.start(plan).await;
        match problems.is_empty() {
            true => Ok(format!("now at {}{said}", short(&plan.commit))),
            false => Err(Failure::new(Step::Start, commit, problems.join("; "))),
        }
    }

    /// Has systemd read the files, and looks whether the services are there.
    async fn load(&self, services: &[Name]) -> Result<(), String> {
        self.machine.reload().await.map_err(|e| e.to_string())?;
        let services: Vec<_> = services.iter().map(|name| name.0.clone()).collect();
        if services.is_empty() {
            return Ok(());
        }
        let states = self.machine.states(&services).await;
        let states = states.map_err(|e| e.to_string())?;
        // Systemd has no state for a template.
        let missing = states.iter().filter(|(_, state)| !state.loaded);
        let missing: Vec<_> = missing.map(|(service, _)| service.as_str()).collect();
        match missing.is_empty() {
            true => Ok(()),
            false => Err(format!("systemd doesn't have {}", missing.join(", "))),
        }
    }

    /// Puts the old files back and starts what was stopped. Adds to the reason what
    /// went wrong with that.
    async fn undo(&self, reason: String, plan: &Plan) -> String {
        let link = self.set_link(plan.link_before.as_deref());
        let files = match &plan.before {
            Some(commit) => self.repo.put(commit, true).await,
            None => self.repo.take_out().await,
        };
        let files = files.map_err(|e| e.to_string());
        let link = link.map_err(|e| e.to_string());
        let loaded = self.machine.reload().await.map_err(|e| e.to_string());
        let problems = [link, files, loaded].into_iter().filter_map(Result::err);
        let reason = problems.fold(reason, |reason, problem| {
            format!("{reason}; putting the old files back failed: {problem}")
        });
        self.with_restored(reason, plan).await
    }

    /// Starts what was stopped, and adds to the reason what doesn't start.
    async fn with_restored(&self, mut reason: String, plan: &Plan) -> String {
        for work in &plan.stop {
            if let Err(problem) = self.act(&work.name.0, Action::Start).await {
                reason.push_str("; ");
                reason.push_str(&problem);
            }
        }
        reason
    }

    async fn act(&self, service: &ServiceName, action: Action) -> Result<(), String> {
        let problem = match self.machine.act(service, action).await {
            Ok(outcome) => outcome.problem,
            Err(e) => Some(e.to_string()),
        };
        match problem {
            None => Ok(()),
            Some(problem) => Err(format!("{service}: {problem}")),
        }
    }

    /// Restarts and starts what is meant to run. Gives what was done, for the log,
    /// and what went wrong. One that fails doesn't keep the others from starting.
    async fn start(&self, plan: &Plan) -> (String, Vec<String>) {
        let all = plan.restart.iter().chain(&plan.start);
        let pods = all.clone().filter_map(|work| work.pod.as_ref());
        let mut services: Vec<_> = pods.map(|name| name.0.clone()).collect();
        services.extend(all.map(|work| work.name.0.clone()));
        let states = match services.is_empty() {
            true => BTreeMap::new(),
            false => match self.machine.states(&services).await {
                Ok(states) => states,
                Err(e) => return (String::new(), vec![e.to_string()]),
            },
        };
        let state = |name: &Name| states.get(&name.0);
        let mut problems = Vec::new();
        // Pods that came up here have started their members too.
        let mut up = BTreeSet::new();
        let (mut restarted, mut started) = (0, 0);

        for work in &plan.restart {
            let now = state(&work.name);
            // One that does something and ends, and is at it: this program, for one.
            let is_at_it = now.is_some_and(|s| s.active == Active::Activating) && work.oneshot;
            if !is_wanted(now) || is_at_it {
                continue;
            }
            let service = &work.name.0;
            // Starting what has started only waits for it.
            let action = match work.pod.as_ref().is_some_and(|pod| up.contains(&pod.0)) {
                true => Action::Start,
                false => Action::Restart,
            };
            restarted += 1;
            problems.extend(self.act(service, action).await.err());
            up.insert(service);
        }
        for work in &plan.start {
            let service = &work.name.0;
            let with_pod = work.pod.as_ref();
            let with_pod = with_pod.is_some_and(|pod| up.contains(&pod.0) || is_up(state(pod)));
            if is_up(state(&work.name)) {
                continue;
            }
            let wanted = match with_pod {
                true => Ok(true),
                // Systemd's own conclusion, not what the file asks for.
                false => self.machine.starts_at_boot(service).await,
            };
            match wanted {
                Ok(false) => {}
                Ok(true) => {
                    started += 1;
                    problems.extend(self.act(service, Action::Start).await.err());
                    up.insert(service);
                }
                Err(e) => problems.push(format!("{service}: {e}")),
            }
        }

        let counts = [
            (plan.stop.len(), "stopped"),
            (restarted, "restarted"),
            (started, "started"),
        ];
        let said = counts.iter().filter(|(count, _)| *count > 0);
        let said = said.map(|(count, what)| format!(", {count} {what}"));
        (said.collect(), problems)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::DISCARD;
    use crate::testing::{Origin, Place};

    /// A pod with a member, a container with an env file, and a volume.
    const FILES: [(&str, &str); 6] = [
        ("p.pod", "[Pod]\n"),
        (
            "in.container",
            "[Container]\nImage=example.com/in:1\nPod=p.pod\n",
        ),
        (
            "web.container",
            "[Container]\nImage=example.com/web:1\nEnvironmentFile=./web.env\n[Install]\nWantedBy=default.target\n",
        ),
        ("web.env", "A=1"),
        ("off.container", "[Container]\nImage=example.com/off:1\n"),
        ("data.volume", "[Volume]\n"),
    ];

    /// After the first sync, with the pod started by hand.
    async fn synced() -> Place {
        let place = Place::new("");
        place.origin.commit(&FILES);
        let said = place.done().await;
        assert!(said.ends_with(", 1 started"), "{said}");
        assert_eq!(
            place.log(),
            [
                "check",
                "pull example.com/in:1",
                "pull example.com/off:1",
                "pull example.com/web:1",
                "reload",
                "start web"
            ]
        );
        for service in ["p-pod", "in"] {
            place.set(service, Active::Active);
        }
        place
    }

    #[tokio::test]
    async fn the_first_time_and_then_nothing() {
        let place = synced().await;
        let link = fs::read_link(place.settings.shown_at()).unwrap();
        assert_eq!(link, place.settings.own_state().join("repo"));
        assert!(place.done().await.starts_with("up to date at "));
        assert_eq!(place.log(), [""; 0]);
        let notes = Notes::new(place.settings.own_state());
        let state = notes.state();
        let commit = state.commit.clone().unwrap();
        assert_eq!((commit.id.len(), &*commit.subject), (40, "x"));
        assert!(state.asked >= state.since && state.since >= commit.time);
        // Nobody knows what the server has, but the files are where they were.
        place.origin.hide(true);
        place.sync().run().await;
        assert_eq!(notes.state(), state);
        place.origin.hide(false);
        // Only a file that nobody uses.
        place.origin.commit(&[("README.md", "x")]);
        assert!(place.done().await.starts_with("now at "));
        assert_eq!(place.log(), ["check"]);
    }

    #[tokio::test]
    async fn restarts_only_what_changed() {
        let place = synced().await;
        place.origin.commit(&[
            ("web.env", "A=2"),
            ("off.container", "[Container]\nImage=example.com/off:2\n"),
            (
                "in.container",
                "# new\n[Container]\nImage=example.com/in:1\nPod=p.pod\n",
            ),
        ]);
        place.done().await;
        // One is stopped on purpose, and a comment changes nothing.
        assert_eq!(place.log(), ["check", "reload", "restart web"]);

        place.set("web", Active::Failed);
        place
            .origin
            .commit(&[("container.d/10-all.conf", "[Container]\nUser=1\n")]);
        place.done().await;
        assert_eq!(
            place.log(),
            ["check", "reload", "restart in", "restart web"]
        );
    }

    #[tokio::test]
    async fn pods_and_their_members() {
        let place = synced().await;
        let more = "[Container]\nImage=example.com/more:1\nPod=p.pod\n";
        place.origin.commit(&[("more.container", more)]);
        place.done().await;
        assert_eq!(
            place.log(),
            ["check", "pull example.com/more:1", "reload", "start more"]
        );
        place.origin.commit(&[
            ("p.pod", "[Pod]\nPublishPort=80:80\n"),
            (
                "in.container",
                "[Container]\nImage=example.com/in:2\nPod=p.pod\n",
            ),
        ]);
        place.done().await;
        assert_eq!(
            place.log(),
            [
                "check",
                "pull example.com/in:2",
                "reload",
                "restart p-pod",
                "start in"
            ]
        );
    }

    #[tokio::test]
    async fn removed_ones_stop_before_their_files_go() {
        let place = synced().await;
        place.origin.commit(&[
            ("web.container", ""),
            ("off.container", ""),
            ("data.volume", ""),
        ]);
        place.watch("web.container");
        let said = place.done().await;
        assert!(said.ends_with(", 1 stopped"), "{said}");
        assert_eq!(place.log(), ["check", "stop web (file there)", "reload"]);
        assert!(!place.settings.shown_at().join("web.container").exists());
    }

    #[tokio::test]
    async fn a_refused_commit_is_tried_once() {
        let place = synced().await;
        let good = fs::read_link(place.settings.shown_at()).unwrap();
        place
            .origin
            .commit(&[("web.container", "[Container]\nBroken=1\n")]);
        let failure = place.failed().await;
        assert_eq!(failure.step, Step::Check);
        assert_eq!(place.log(), ["check"]);
        assert_eq!(place.still_failing().await, failure);
        assert_eq!(place.log(), [""; 0]);
        let text = fs::read_to_string(good.join("web.container")).unwrap();
        assert!(text.contains("web:1"));

        // The network fails for a while, which is news, but only once.
        place.origin.hide(true);
        assert_eq!(place.failed().await.step, Step::Fetch);
        assert_eq!(place.still_failing().await.step, Step::Fetch);
        place.origin.hide(false);
        assert_eq!(place.still_failing().await, failure);
        assert_eq!(place.log(), [""; 0]);

        // Forgetting it costs one more try.
        fs::remove_file(place.settings.own_state().join("failures.json")).unwrap();
        assert_eq!(place.failed().await.step, Step::Check);
        place.log();
        place.origin.commit(&[FILES[2]]);
        place.done().await;
        assert_eq!(place.log(), ["check"]);
        assert_eq!(place.sync().notes.record(), Record::default());
    }

    #[tokio::test]
    async fn a_failed_download_is_tried_again() {
        let place = synced().await;
        let web = FILES[2].1.replace("web:1", "web:2");
        place.origin.commit(&[("web.container", &web)]);
        place.fail("pull example.com/web:2");
        let failure = place.failed().await;
        assert_eq!(failure.step, Step::Pull);
        assert_eq!(failure.reason, "example.com/web:2: test failed: no");
        assert_eq!(place.still_failing().await.step, Step::Pull);
        place.log();
        place.fail("");
        place.done().await;
        assert_eq!(
            place.log(),
            ["check", "pull example.com/web:2", "reload", "restart web"]
        );
    }

    #[tokio::test]
    async fn goes_back_if_systemd_does_not_have_it() {
        let place = synced().await;
        place.origin.commit(&[
            ("p.pod", ""),
            ("in.container", ""),
            ("new.container", "[Container]\nImage=example.com/web:1\n"),
        ]);
        place.fail("load new");
        let failure = place.failed().await;
        assert_eq!(failure.step, Step::Load);
        assert_eq!(failure.reason, "systemd doesn't have new.service");
        assert_eq!(
            place.log(),
            [
                "check",
                "stop p-pod",
                "stop in",
                "reload",
                "reload",
                "start p-pod",
                "start in"
            ]
        );
        assert!(place.settings.shown_at().join("p.pod").exists());
        assert!(!place.settings.shown_at().join("new.container").exists());
        assert_eq!(place.still_failing().await, failure);
        assert_eq!(place.log(), [""; 0]);
    }

    #[tokio::test]
    async fn goes_back_to_nothing() {
        let place = Place::new("");
        place.origin.commit(&FILES);
        place.fail("load web");
        let failure = place.failed().await;
        assert_eq!(failure.reason, "systemd doesn't have web.service");
        assert!(fs::symlink_metadata(place.settings.shown_at()).is_err());
        let repo = place.sync().repo;
        assert!(!repo.folder.join("web.env").exists());
        // What a container has left there.
        fs::write(repo.folder.join("data.db"), "x").unwrap();
        assert_eq!(place.still_failing().await.step, Step::Load);
        place.fail("");
        place.origin.commit(&[("web.env", "A=2")]);
        place.done().await;
        assert!(place.settings.shown_at().join("web.env").exists());
        assert!(repo.folder.join("data.db").exists());
    }

    #[tokio::test]
    async fn one_that_does_not_start_is_left_alone() {
        let place = synced().await;
        place
            .origin
            .commit(&[("web.env", "A=2"), ("p.pod", "[Pod]\nPublishPort=80:80\n")]);
        place.fail("restart web");
        let failure = place.failed().await;
        assert_eq!(failure.step, Step::Start);
        assert_eq!(failure.reason, "web.service: test failed: no");
        assert_eq!(
            place.log(),
            ["check", "reload", "restart p-pod", "restart web"]
        );
        assert_eq!(place.still_failing().await, failure);
        assert_eq!(place.log(), [""; 0]);
        // What was pushed stays.
        let env = place.settings.shown_at().join("web.env");
        assert_eq!(fs::read_to_string(env).unwrap(), "A=2");
    }

    #[tokio::test]
    async fn finishes_what_was_interrupted() {
        for files_are_there in [false, true] {
            let place = synced().await;
            let before = place.sync().repo.commit("HEAD").await.unwrap();
            let new = place
                .origin
                .commit(&[("web.env", "A=2"), ("in.container", "")]);
            let work = |name: &str| Work {
                name: Name(ServiceName::parse(name).unwrap()),
                pod: None,
                oneshot: false,
            };
            let plan = Plan {
                commit: new.clone(),
                before,
                link_before: Some(place.sync().leads_to()),
                stop: vec![work("in.service")],
                restart: vec![work("web.service")],
                reload: true,
                ..Plan::default()
            };
            place.sync().notes.set_unfinished(Some(&plan)).unwrap();
            let sync = place.sync();
            sync.repo.fetch().await.unwrap();
            match files_are_there {
                true => sync.repo.put(&new, false).await.unwrap(),
                // Half of it.
                false => fs::write(sync.repo.folder.join("web.env"), "A=").unwrap(),
            }
            place.done().await;
            assert_eq!(place.log(), ["stop in", "reload", "restart web"]);
            let env = place.settings.shown_at().join("web.env");
            assert_eq!(fs::read_to_string(env).unwrap(), "A=2");
            assert_eq!(place.sync().notes.unfinished(), None);
        }
    }

    #[tokio::test]
    async fn nothing_of_the_users_is_overwritten() {
        let place = synced().await;
        place.origin.commit(&[("web.env", "A=2"), ("new.env", "x")]);
        let env = place.settings.shown_at().join("web.env");
        fs::write(&env, "mine").unwrap();
        let failure = place.failed().await;
        assert_eq!(failure.step, Step::Prepare);
        assert_eq!(
            failure.reason,
            "these files were changed on this machine: web.env"
        );
        fs::write(&env, "A=1").unwrap();
        let new = place.settings.shown_at().join("new.env");
        fs::write(&new, "mine").unwrap();
        let reason = place.failed().await.reason;
        assert!(reason.ends_with("it has them too: new.env"), "{reason}");
        fs::remove_file(new).unwrap();
        place.done().await;

        // A folder that was there before.
        let place = Place::new("");
        place.origin.commit(&FILES);
        fs::create_dir_all(place.settings.shown_at()).unwrap();
        fs::write(place.settings.shown_at().join("a.container"), "").unwrap();
        let reason = place.failed().await.reason;
        assert!(
            reason.starts_with("there is already a folder at "),
            "{reason}"
        );
        fs::remove_file(place.settings.shown_at().join("a.container")).unwrap();
        place.done().await;
    }

    #[tokio::test]
    async fn edits_that_are_in_the_repository_by_now() {
        let place = synced().await;
        let env = place.settings.shown_at().join("web.env");
        fs::write(&env, "A=2").unwrap();
        assert_eq!(place.failed().await.edited, ["web.env"]);
        place.origin.hide(true);
        assert_eq!(place.still_failing().await.edited, ["web.env"]);
        place.origin.hide(false);
        place
            .origin
            .commit(&[("web.env", "A=2"), ("off.container", "")]);
        place.done().await;
        // It hasn't had that file since it started.
        assert_eq!(place.log(), ["check", "reload", "restart web"]);
        assert_eq!(fs::read_to_string(env).unwrap(), "A=2");
        assert!(place.done().await.starts_with("up to date at "));
    }

    #[tokio::test]
    async fn edits_go_if_someone_says_so() {
        let place = synced().await;
        let there = |name: &str| place.settings.shown_at().join(name);
        let edit = || {
            fs::write(there("web.container"), "[Container]\nImage=localhost/x\n").unwrap();
            fs::remove_file(there("off.container")).unwrap();
        };
        let discard = |files: &[&str]| {
            let files = serde_json::to_string(files).unwrap();
            fs::write(place.settings.own_state().join(DISCARD), files).unwrap();
        };
        edit();
        discard(&["web.container"]);
        assert_eq!(place.failed().await.edited, ["off.container"]);
        assert!(!there("off.container").exists());
        // It was asked for only once.
        discard(&["off.container"]);
        assert_eq!(place.failed().await.edited, ["web.container"]);
        assert_eq!(place.log(), [""; 0]);
        discard(&["off.container", "web.container"]);
        place.done().await;
        assert_eq!(place.log(), ["check", "reload", "restart web"]);
        let text = fs::read_to_string(there("web.container")).unwrap();
        assert_eq!(text, FILES[2].1);
        assert!(there("off.container").exists());

        // Also while the newest commit can't be used, which isn't tried again.
        place
            .origin
            .commit(&[("web.container", "[Container]\nBroken=1\n")]);
        let refused = place.failed().await;
        edit();
        place.failed().await;
        place.log();
        discard(&["off.container", "web.container"]);
        assert_eq!(place.still_failing().await, refused);
        assert_eq!(place.log(), ["check", "reload", "restart web"]);
        let text = fs::read_to_string(there("web.container")).unwrap();
        assert_eq!(text, FILES[2].1);
    }

    #[tokio::test]
    async fn follows_a_rewritten_branch_but_keeps_own_commits() {
        let place = synced().await;
        place.origin.rewrite(&[("web.env", "A=3")]);
        place.done().await;
        let repo = place.sync().repo.folder.clone();
        fs::write(repo.join("web.env"), "A=4").unwrap();
        Origin::commit_all(&repo);
        let reason = place.failed().await.reason;
        assert!(reason.starts_with("there are commits on"), "{reason}");
        place.origin.commit(&[("web.env", "A=5")]);
        place.still_failing().await;
        // Somebody pushes them.
        place.origin.take_from(&repo);
        assert!(place.done().await.starts_with("up to date at "));
    }

    #[tokio::test]
    async fn only_one_folder_of_the_repository() {
        let place = Place::new("machines/nas");
        place.origin.commit(&[
            (
                "machines/nas/web.container",
                "[Container]\nImage=localhost/x\nEnvironmentFile=../../shared.env\n",
            ),
            ("machines/other/web.container", "[Container]\nBroken=1\n"),
            ("shared.env", "A=1"),
        ]);
        place.done().await;
        assert_eq!(place.log(), ["check", "reload"]);
        place.set("web", Active::Active);
        place.origin.commit(&[("machines/other/web.container", "")]);
        place.done().await;
        assert_eq!(place.log(), ["check"]);
        place.origin.commit(&[("shared.env", "A=2")]);
        place.done().await;
        assert_eq!(place.log(), ["check", "reload", "restart web"]);

        place.origin.commit(&[("machines/nas/web.container", "")]);
        let failure = place.failed().await;
        assert_eq!(failure.step, Step::Check);
        assert_eq!(
            failure.reason,
            "there is no folder machines/nas in the repository"
        );
        assert_eq!(place.log(), [""; 0]);
    }
}
