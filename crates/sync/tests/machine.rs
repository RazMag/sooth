//! Sets a sync up on a real machine, and lets it run with a real podman: on this one,
//! or the one `SOOTH_TEST_HOST` names. `just test-machine [host]`.
//!
//! Podman reads quadlets only from one folder, so this works in the user's own, with
//! names nobody else has. What it makes it also removes; a failed test leaves it, to
//! be looked at.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use host::files::{FilePath, Files, Revision};
use host::model::LiveUnit;
use host::systemd::{Action, Active};
use host::{ChangeError, Cmd, Machine, SshHost, Transport};
use quadlet::{FileName, FolderPath};
use sync::Step;
use sync::setup::{self, Edited, Found, IMAGE, Schedule, Setup, SetupError};

struct Place {
    transport: Transport,
    machine: Machine,
    /// Has the repository in it.
    dir: String,
    image: String,
    is_root: bool,
}

impl Place {
    async fn new() -> Self {
        let transport = match std::env::var("SOOTH_TEST_HOST") {
            Ok(host) if !host.is_empty() => {
                Transport::ssh(SshHost::parse(&host).expect("a host")).unwrap()
            }
            _ => Transport::Local,
        };
        // To try one that isn't published.
        let image = std::env::var("SOOTH_SYNC_IMAGE").unwrap_or(IMAGE.to_string());
        let mut place = Self {
            machine: Machine::start(Files::new(transport.clone())),
            transport,
            dir: String::new(),
            image,
            is_root: false,
        };
        place.dir = place.sh("mktemp -d -- \"$HOME/sooth-test-XXXXXX\"").await;
        place.is_root = place.sh("id -u").await == "0";
        if place.image == IMAGE {
            place.sh(&format!("podman pull -q {IMAGE}")).await;
        }
        let mut follower = place.machine.follow();
        while follower.snapshot().supplies.is_none() {
            let update = follower.next();
            let after = std::time::Duration::from_secs(30);
            tokio::time::timeout(after, update).await.unwrap().unwrap();
        }
        place
    }

    async fn sh(&self, script: &str) -> String {
        let cmd = Cmd::script("test", script).timeout(std::time::Duration::from_secs(300));
        let out = self.transport.run(cmd).await.unwrap();
        out.text().trim().to_string()
    }

    /// With the git in the image, because the machine may have none.
    async fn git(&self, script: &str) {
        let user = if self.is_root { "" } else { "--userns=keep-id" };
        let (dir, image) = (&self.dir, &self.image);
        let run = format!(
            "podman run --rm -i {user} --security-opt label=disable --entrypoint sh -v '{dir}:/w' \
             -w /w {image} -e <<'END'\n\
             git() {{ command git -c user.name=x -c user.email=x@localhost \"$@\"; }}\n\
             {script}\nEND"
        );
        self.sh(&run).await;
    }

    async fn commit(&self, message: &str, quadlet: &str) {
        let save = format!(
            "mkdir -p apps\ncat > apps/{}.container <<'FILE'\n{quadlet}FILE\n",
            self.name()
        );
        let commit = format!("git add --all\ngit commit --quiet -m '{message}'");
        self.git(&format!("{save}{commit}")).await;
    }

    /// The folder, and the container in it.
    fn name(&self) -> String {
        format!("sooth-test-{}", std::process::id())
    }

    fn quadlet(&self, more: &str) -> String {
        format!(
            "[Container]\nImage={}\nPull=never\nEntrypoint=sleep\nExec=600\n{more}\n\
             [Service]\nTimeoutStopSec=2\n[Install]\nWantedBy=default.target\n",
            self.image
        )
    }

    fn live(&self, file: &str) -> Option<LiveUnit> {
        let snapshot = self.machine.snapshot();
        let live = snapshot.units.get(&FileName::parse(file).unwrap());
        live.map(|live| LiveUnit::clone(live))
    }

    async fn state(&self) -> Active {
        let service = format!("{}.service", self.name());
        let state = format!("systemctl --user show -P ActiveState {service}");
        match &*self.sh(&state).await {
            "active" => Active::Active,
            "inactive" => Active::Inactive,
            _ => Active::Other,
        }
    }

    async fn read(&self, file: &FileName) -> Option<Found> {
        let all = setup::read(&self.machine).await.unwrap();
        all.into_iter().find(|found| found.file == *file)
    }
}

#[tokio::test]
#[ignore = "needs a machine"]
async fn from_setting_up_to_removing() {
    let place = Place::new().await;
    let machine = &place.machine;
    let name = place.name();
    place.git("git init --quiet -b main").await;
    place.commit("first", &place.quadlet("")).await;

    let folder = FolderPath::new(&name).unwrap();
    // The address is only one that is allowed. See below for the real one.
    let new = Setup::new("https://git.invalid/x", "main", "apps", None).unwrap();
    let wrong = Schedule::Calendar("at tea time".to_string());
    let why = setup::add(machine, &folder, &new, &wrong).await;
    assert!(why.unwrap_err().to_string().contains("calendar"));
    let file = setup::add(machine, &folder, &new, &Schedule::Never).await;
    let file = file.unwrap();
    assert_eq!(file.as_str(), format!("{name}-sync.container"));
    let again = setup::add(machine, &folder, &new, &Schedule::Never).await;
    assert!(matches!(again, Err(SetupError::Taken(_))), "{again:?}");
    let found = place.read(&file).await.unwrap();
    assert_eq!((found.setup, found.timer), (new.clone(), None));

    let yearly = Schedule::Calendar("yearly".to_string());
    let other = Setup {
        branch: "other".to_string(),
        ..new.clone()
    };
    setup::change(machine, &file, &other, &yearly)
        .await
        .unwrap();
    let found = place.read(&file).await.unwrap();
    let timer = found.timer.unwrap();
    assert_eq!((found.setup, timer.active), (other, Active::Active));
    assert!(timer.next.is_some() && timer.starts_at_boot);
    let keep = Schedule::Keep;
    setup::change(machine, &file, &new, &keep).await.unwrap();

    // Podman can't do that for root.
    let user = if place.is_root { "UserNS=\n" } else { "" };
    let image = format!("[Container]\nImage={}\nPull=never\n{user}", place.image);
    let drop_in = FilePath::parse(&format!("sooth/{file}.d/test.conf")).unwrap();
    machine.save(&drop_in, &image, None).await.unwrap();
    // Nobody has that address.
    setup::run(machine, &file).await.unwrap();
    let found = place.read(&file).await.unwrap();
    assert_eq!(found.record.waiting.unwrap().step, Step::Fetch);
    assert_eq!(found.state.commit, None);

    let dir = &place.dir;
    let real = format!("{image}Environment=SYNC_REMOTE=/srv/repo\nVolume={dir}:/srv/repo:ro\n");
    let before = Revision::of(&image);
    machine.save(&drop_in, &real, Some(&before)).await.unwrap();
    setup::run(machine, &file).await.unwrap();
    let found = place.read(&file).await.unwrap();
    assert_eq!(
        (&found.record.waiting, &found.record.commit),
        (&None, &None)
    );
    assert_eq!(found.state.commit.as_ref().unwrap().subject, "first");
    assert!(found.state.asked > 0);
    assert_eq!(place.state().await, Active::Active);

    // Nobody edits what the next run would find.
    let container = format!("{name}.container");
    let live = place.live(&container).unwrap();
    let based_on = Revision::of(&live.unit.file.to_string());
    let path = FilePath::of(&live.unit);
    let saved = machine.save(&path, "", Some(&based_on)).await;
    assert!(matches!(saved, Err(ChangeError::Synced(_))), "{saved:?}");
    let removed = machine.remove_folder(&folder).await;
    assert!(matches!(removed, Err(ChangeError::Synced(_))));

    place.commit("broken", &place.quadlet("Broken=1")).await;
    setup::run(machine, &file).await.unwrap();
    let found = place.read(&file).await.unwrap();
    let failure = found.record.commit.unwrap();
    assert!(failure.reason.contains("Broken"), "{failure}");
    assert_eq!(failure.step, Step::Check);
    assert_eq!(found.state.commit.unwrap().subject, "first");
    assert_eq!(place.state().await, Active::Active);

    // As its timer does it. That it's known already is no failure.
    let sync = place.live(file.as_str()).unwrap().service;
    let systemd = machine.systemd().unwrap();
    let outcome = systemd.act(&sync, Action::Start).await.unwrap();
    assert_eq!(outcome.problem, None);
    place.commit("good", &place.quadlet("Label=a=b")).await;
    let outcome = systemd.act(&sync, Action::Start).await.unwrap();
    assert_eq!(outcome.problem, None);
    let found = place.read(&file).await.unwrap();
    assert_eq!(found.state.commit.unwrap().subject, "good");
    let label = format!("podman inspect --format '{{{{.Config.Labels.a}}}}' systemd-{name}");
    assert_eq!(place.sh(&label).await, "b");

    // Someone edits a file there. Then it's for a person to decide what counts.
    let there = format!("~/.config/containers/systemd/{name}/{container}");
    place.sh(&format!("printf '# mine\\n' >> {there}")).await;
    let found = setup::run_anew(machine, &file).await.unwrap();
    let waiting = found.record.waiting.unwrap();
    let edited = format!("apps/{container}");
    assert_eq!(waiting.edited, [edited.as_str()]);
    assert_eq!(waiting.step, Step::Prepare);
    let files = [edited, "apps/no.container".to_string()];
    let now = setup::edited(machine, &file, &files).await.unwrap();
    let mine = place.quadlet("Label=a=b") + "# mine\n";
    assert_eq!(now, [Edited::Text(mine), Edited::Gone]);
    setup::discard(machine, &file, &files[..1]).await.unwrap();
    let found = setup::run_anew(machine, &file).await.unwrap();
    assert_eq!(found.record.waiting, None);
    let text = place.sh(&format!("cat {there}")).await;
    assert_eq!(text, place.quadlet("Label=a=b").trim());

    let along = [drop_in];
    setup::remove(machine, &file, &along, true).await.unwrap();
    assert_eq!(place.state().await, Active::Inactive);
    assert!(place.read(&file).await.is_none());
    let left = format!(
        "ls -d ~/.config/containers/systemd/{name} ~/.config/containers/systemd/sooth/{file}* \
         ~/.config/systemd/user/{name}-sync.timer 2>/dev/null; true"
    );
    assert_eq!(place.sh(&left).await, "");
    // Someone's data may be in there, but not here.
    let rest = format!("ls ~/.local/state/sooth-sync/{name}");
    assert!(place.sh(&rest).await.lines().any(|name| name == "repo"));
    place
        .sh(&format!(
            "rm -rf ~/.local/state/sooth-sync/{name} '{}'\n\
             rmdir ~/.local/state/sooth-sync ~/.config/containers/systemd/sooth 2>/dev/null; true",
            place.dir
        ))
        .await;
}

#[tokio::test]
#[ignore = "needs a machine"]
async fn a_key() {
    let place = Place::new().await;
    let name = format!("{}-key", place.name());
    let made = place.machine.make_key(&name).await.unwrap();
    assert!(made.starts_with("ssh-ed25519 ") && made.ends_with(&name));
    let supplies = place.machine.snapshot().supplies.clone().unwrap();
    assert!(supplies.secrets.iter().any(|s| s.name == name));
    let shown = place.machine.public_key(&name).await.unwrap();
    assert_eq!(shown, made);
    assert!(place.machine.make_key(&name).await.is_err());
    place
        .machine
        .set_secret(&name, "no key", true)
        .await
        .unwrap();
    assert!(place.machine.public_key(&name).await.is_err());
    place.machine.remove_secret(&name).await.unwrap();
    place.sh(&format!("rmdir '{}'", place.dir)).await;
}
