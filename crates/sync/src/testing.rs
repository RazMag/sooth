//! A git server and a machine for the tests. The server is a folder with a real
//! repository. The machine is made up: its "podman" knows just enough to tell
//! which services there are and what is in them.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;

use host::check::{Check, Generated};
use host::files::{FilePath, Tree};
use host::systemd::{Action, Active, Outcome as Acted, UnitState};
use host::{Error, Result};
use quadlet::{ServiceName, UnitKind};
use tempfile::TempDir;

use crate::machine::Machine;
use crate::record::Failure;
use crate::settings::Settings;
use crate::staged::Quadlets;
use crate::sync::{Outcome, Sync};

pub(crate) struct Origin(TempDir);

fn git(folder: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .arg("-C")
        .arg(folder)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

impl Origin {
    pub(crate) fn new() -> Self {
        let origin = Self(tempfile::tempdir().unwrap());
        fs::create_dir(origin.folder()).unwrap();
        git(
            &origin.folder(),
            &["init", "--quiet", "--initial-branch=main"],
        );
        origin
    }

    pub(crate) fn folder(&self) -> std::path::PathBuf {
        self.0.path().join("repo")
    }

    /// Writes these files, or removes those without a text, and commits that.
    pub(crate) fn commit(&self, files: &[(&str, &str)]) -> String {
        for (name, text) in files {
            let path = self.folder().join(name);
            if text.is_empty() {
                fs::remove_file(path).unwrap();
            } else {
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, text).unwrap();
            }
        }
        Self::commit_all(&self.folder())
    }

    pub(crate) fn commit_all(folder: &Path) -> String {
        git(folder, &["add", "--all"]);
        git(folder, &["commit", "--quiet", "--message=x"]);
        git(folder, &["rev-parse", "HEAD"])
    }

    /// So that `main` can be pushed to.
    pub(crate) fn checkout(&self, branch: &str) {
        git(&self.folder(), &["checkout", "--quiet", "-b", branch]);
    }

    pub(crate) fn link(&self, to: &str, at: &str) {
        git(&self.folder(), &["checkout", "--quiet", "main"]);
        std::os::unix::fs::symlink(to, self.folder().join(at)).unwrap();
    }

    pub(crate) fn show(&self, what: &str) -> String {
        git(&self.folder(), &["show", what])
    }

    /// The same instead of the last commit.
    pub(crate) fn rewrite(&self, files: &[(&str, &str)]) {
        self.commit(files);
        let tree = git(&self.folder(), &["rev-parse", "HEAD^{tree}"]);
        let other = git(&self.folder(), &["commit-tree", &tree, "-m", "other"]);
        git(&self.folder(), &["reset", "--quiet", "--hard", &other]);
    }

    /// The commits of another repository instead of its own.
    pub(crate) fn take_from(&self, other: &Path) {
        let other = other.to_string_lossy();
        git(&self.folder(), &["fetch", "--quiet", &other, "main"]);
        git(
            &self.folder(),
            &["reset", "--quiet", "--hard", "FETCH_HEAD"],
        );
    }

    /// As if the network were down.
    pub(crate) fn hide(&self, hidden: bool) {
        let (here, away) = (self.folder(), self.0.path().join("away"));
        match hidden {
            true => fs::rename(here, away).unwrap(),
            false => fs::rename(away, here).unwrap(),
        }
    }
}

pub(crate) fn settings(home: &Path, origin: &Origin, path: &str) -> Settings {
    let home = home.to_string_lossy();
    let values = BTreeMap::from([
        (
            "SYNC_REMOTE",
            origin.folder().to_string_lossy().into_owned(),
        ),
        ("SYNC_BRANCH", "main".to_string()),
        ("SYNC_PATH", path.to_string()),
        ("SYNC_FOLDER", "apps/media".to_string()),
        (
            "SYNC_QUADLETS",
            format!("{home}/.config/containers/systemd"),
        ),
        ("SYNC_STATE", format!("{home}/.local/state/sooth-sync")),
    ]);
    Settings::from_variables(|name| values.get(name).cloned()).unwrap()
}

#[derive(Default)]
struct Inside {
    log: Vec<String>,
    /// What doesn't work, as it's written in the log.
    failing: String,
    /// A file to look for whenever something stops.
    watched: Option<std::path::PathBuf>,
    images: Vec<String>,
    loaded: BTreeMap<ServiceName, String>,
    states: BTreeMap<ServiceName, Active>,
}

#[derive(Clone)]
pub(crate) struct Fake {
    settings: Settings,
    inside: Rc<RefCell<Inside>>,
}

fn no() -> Error {
    Error::Failed {
        what: "test".to_string(),
        code: 1,
        message: "no".to_string(),
    }
}

impl Fake {
    fn place(&self) -> host::check::Place {
        host::check::Place {
            folder: self.settings.quadlets.to_string_lossy().into_owned(),
            home: "/nobody".to_string(),
        }
    }

    fn files(&self) -> BTreeMap<FilePath, String> {
        let quadlets = Quadlets::read(&self.settings.quadlets, "");
        quadlets.map(|q| q.texts).unwrap_or_default()
    }

    /// A line for each key, with the paths filled in.
    fn generate(&self, files: BTreeMap<FilePath, String>) -> Generated {
        let units = host::model::whole(&Tree::of(files));
        let mut out = Generated::default();
        for unit in &units {
            let mut lines = vec![format!("SourcePath=/x/{}", unit.name)];
            for entry in unit.file.entries() {
                if entry.key == "Broken" {
                    out.said.push(format!("unsupported key in {}", unit.name));
                }
                let folder = self.settings.quadlets.join(unit.folder.as_str());
                let mut folder = folder.as_path();
                let mut value = entry.value;
                while let Some(rest) = value.strip_prefix("../") {
                    (folder, value) = (folder.parent().unwrap(), rest);
                }
                let value = match value
                    .strip_prefix("./")
                    .or((value != entry.value).then_some(value))
                {
                    Some(rest) => format!("{}/{rest}", folder.display()),
                    None => value.to_string(),
                };
                lines.push(match entry.key {
                    "WantedBy" => format!("WantedBy={value}"),
                    key => format!("ExecStart={key} {value}"),
                });
            }
            if let Some(pod) = unit.get("Pod") {
                let pod = units.iter().find(|p| p.name.as_str() == pod).unwrap();
                lines.push(format!("BindsTo={}", pod.service()));
            }
            if unit.kind() == UnitKind::Pod {
                let members = units.iter();
                let members = members.filter(|m| m.get("Pod") == Some(unit.name.as_str()));
                lines.extend(members.map(|m| format!("Wants={}", m.service())));
            }
            out.services.insert(unit.service(), lines.join("\n"));
        }
        if !out.said.is_empty() {
            out.services.clear();
        }
        out
    }

    fn log(&self, what: String) -> Result<()> {
        let mut inside = self.inside.borrow_mut();
        let fails = inside.failing == what;
        inside.log.push(what);
        if fails { Err(no()) } else { Ok(()) }
    }
}

impl Machine for Fake {
    async fn check(&self, changes: &[(FilePath, Option<String>)]) -> Result<Check> {
        self.log("check".to_string())?;
        let old = self.files();
        let mut new = old.clone();
        for (path, text) in changes {
            match text {
                Some(text) => new.insert(path.clone(), text.clone()),
                None => new.remove(path),
            };
        }
        let (old, new) = (self.generate(old), self.generate(new));
        Ok(Check::compare(self.place(), old, new, &[]))
    }

    async fn missing_images(&self, images: &[String]) -> Result<Vec<String>> {
        let there = &self.inside.borrow().images;
        let missing = images.iter().filter(|image| !there.contains(image));
        Ok(missing.cloned().collect())
    }

    async fn pull(&self, image: &str) -> Result<()> {
        self.log(format!("pull {image}"))?;
        self.inside.borrow_mut().images.push(image.to_string());
        Ok(())
    }

    async fn variables(&self) -> Result<BTreeMap<String, String>> {
        Ok(BTreeMap::new())
    }

    async fn states(&self, services: &[ServiceName]) -> Result<BTreeMap<ServiceName, UnitState>> {
        let inside = self.inside.borrow();
        let state = |service: &ServiceName| UnitState {
            loaded: inside.loaded.contains_key(service),
            active: inside
                .states
                .get(service)
                .copied()
                .unwrap_or(Active::Inactive),
            sub: String::new(),
        };
        Ok(services.iter().map(|s| (s.clone(), state(s))).collect())
    }

    async fn starts_at_boot(&self, service: &ServiceName) -> Result<bool> {
        let inside = self.inside.borrow();
        let text = inside.loaded.get(service);
        Ok(text.is_some_and(|text| text.contains("WantedBy=default.target")))
    }

    async fn act(&self, service: &ServiceName, action: Action) -> Result<Acted> {
        let (verb, active) = match action {
            Action::Start => ("start", Active::Active),
            Action::Stop => ("stop", Active::Inactive),
            Action::Restart => ("restart", Active::Active),
        };
        let watched = self.inside.borrow().watched.clone();
        let seen = match watched.filter(|_| action == Action::Stop) {
            Some(path) if path.exists() => " (file there)",
            Some(_) => " (file gone)",
            None => "",
        };
        self.log(format!("{verb} {}{seen}", service.base()))?;
        let mut inside = self.inside.borrow_mut();
        inside.states.insert(service.clone(), active);
        Ok(Acted {
            state: UnitState {
                loaded: true,
                active,
                sub: String::new(),
            },
            problem: None,
        })
    }

    async fn reload(&self) -> Result<()> {
        self.log("reload".to_string())?;
        let mut services = self.generate(self.files()).services;
        let mut inside = self.inside.borrow_mut();
        if let Some(name) = inside.failing.strip_prefix("load ") {
            services.retain(|service, _| service.base() != name);
        }
        inside.loaded = services;
        Ok(())
    }
}

/// A server, a machine, and a sync of the one to the other.
pub(crate) struct Place {
    pub(crate) origin: Origin,
    pub(crate) settings: Settings,
    fake: Fake,
    _home: TempDir,
}

impl Place {
    pub(crate) fn new(path: &str) -> Self {
        let (home, origin) = (tempfile::tempdir().unwrap(), Origin::new());
        let settings = settings(home.path(), &origin, path);
        fs::create_dir_all(&settings.quadlets).unwrap();
        let fake = Fake {
            settings: settings.clone(),
            inside: Rc::default(),
        };
        Self {
            origin,
            settings,
            fake,
            _home: home,
        }
    }

    pub(crate) fn sync(&self) -> Sync<Fake> {
        Sync::new(self.settings.clone(), self.fake.clone())
    }

    pub(crate) async fn done(&self) -> String {
        match self.sync().run().await {
            Outcome::Done(said) => said,
            other => panic!("{other:?}"),
        }
    }

    pub(crate) async fn failed(&self) -> Failure {
        match self.sync().run().await {
            Outcome::Failed(failure) => failure,
            other => panic!("{other:?}"),
        }
    }

    pub(crate) async fn still_failing(&self) -> Failure {
        match self.sync().run().await {
            Outcome::StillFailing(failure) => failure,
            other => panic!("{other:?}"),
        }
    }

    /// What was done since the last time.
    pub(crate) fn log(&self) -> Vec<String> {
        std::mem::take(&mut self.fake.inside.borrow_mut().log)
    }

    pub(crate) fn set(&self, service: &str, active: Active) {
        let service = ServiceName::parse(&format!("{service}.service")).unwrap();
        self.fake.inside.borrow_mut().states.insert(service, active);
    }

    pub(crate) fn fail(&self, what: &str) {
        self.fake.inside.borrow_mut().failing = what.to_string();
    }

    pub(crate) fn watch(&self, file: &str) {
        let path = self.settings.shown_at().join(file);
        self.fake.inside.borrow_mut().watched = Some(path);
    }
}
