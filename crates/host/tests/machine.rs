//! Runs against a real machine: this one, or the one `SOOTH_TEST_HOST` names
//! in the form `ssh` takes. `just test-machine [host]`.
//!
//! Leaves the machine as it was. Quadlets go to a temporary folder, and units
//! have names of their own in the folder systemd forgets at reboot.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use host::activity::What;
use host::alerts::{AlertState, Target, TargetKind};
use host::backups::{BackupError, Job, Step};
use host::check::Loaded;
use host::files::{FilePath, Files, Revision, WriteError};
use host::journal::last_words;
use host::model::{LinkState, LiveUnit};
use host::supplies::Supplies;
use host::systemd::{Action, Active, Change, Systemd};
use host::timers::{Since, When};
use host::{ChangeError, Cmd, Error, Follower, HostKey, Machine, SshHost, SshProblem, Transport};
use quadlet::ServiceName;

fn machine() -> Transport {
    match std::env::var("SOOTH_TEST_HOST") {
        Ok(host) if !host.is_empty() => {
            Transport::ssh(SshHost::parse(&host).expect("a host")).unwrap()
        }
        _ => Transport::Local,
    }
}

async fn sh(machine: &Transport, script: &str, args: &[&str]) -> String {
    let cmd = args
        .iter()
        .fold(Cmd::script("test", script), |c, a| c.arg(*a));
    machine.run(cmd).await.unwrap().text().trim().to_string()
}

fn path(p: &str) -> FilePath {
    FilePath::parse(p).unwrap()
}

/// An empty quadlet folder. Removed by [`Folder::remove`]; a failed test
/// leaves it, to be looked at.
struct Folder {
    machine: Transport,
    dir: String,
    files: Files,
}

impl Folder {
    async fn new() -> Self {
        let machine = machine();
        let script = "mktemp -d \"$XDG_RUNTIME_DIR/sooth-test-XXXXXX\"";
        let dir = sh(&machine, script, &[]).await;
        let files = Files::at(machine.clone(), &format!("{dir}/q"));
        Self {
            machine,
            dir,
            files,
        }
    }

    async fn sh(&self, script: &str) -> String {
        let script = format!("cd \"$1/q\" || exit 1\n{script}");
        sh(&self.machine, &script, &[&self.dir]).await
    }

    async fn remove(self) {
        sh(&self.machine, "rm -r -- \"$1\"", &[&self.dir]).await;
    }
}

/// A unit that isn't a quadlet, so that no image is needed.
struct TestUnit {
    machine: Transport,
    service: ServiceName,
}

impl TestUnit {
    async fn new(name: &str, service: &str) -> Self {
        let machine = machine();
        let name = format!("sooth-test-{}-{name}.service", std::process::id());
        let script = "mkdir -p \"$XDG_RUNTIME_DIR/systemd/user\"\n\
                      printf %s \"$2\" > \"$XDG_RUNTIME_DIR/systemd/user/$1\"";
        sh(&machine, script, &[&name, service]).await;
        Self {
            machine,
            service: ServiceName::parse(&name).unwrap(),
        }
    }

    async fn remove(self) {
        let script = "systemctl --user stop \"$1\"\n\
                      rm \"$XDG_RUNTIME_DIR/systemd/user/$1\"\n\
                      systemctl --user reset-failed \"$1\" 2>/dev/null\n\
                      systemctl --user daemon-reload";
        sh(&self.machine, script, &[self.service.as_str()]).await;
    }
}

/// As a program in a container runs them, though this one isn't in any.
#[tokio::test]
#[ignore = "needs a machine"]
async fn commands_through_systemd() {
    if !matches!(machine(), Transport::Local) {
        return;
    }
    let dir = sh(
        &machine(),
        "mktemp -d \"$XDG_RUNTIME_DIR/sooth-test-XXXXXX\"",
        &[],
    )
    .await;
    let run = std::path::Path::new(&dir).join("it's $HOME %h");
    let outside = Transport::outside(run.clone()).await.unwrap();
    let odd = "it's $(id) `id` \"x\" ${HOME} %h \\ \n\ttab é 😀";
    let echo = Cmd::script("test", "printf %s \"$1\"; echo no >&2; exit 7").arg(odd);
    let out = outside.output(echo).await.unwrap();
    assert_eq!((out.code, &*out.text(), &*out.stderr), (7, odd, "no"));
    // It isn't a child of this process.
    let service = "case $(cat /proc/self/cgroup) in *sooth-run-*) echo yes;; esac";
    assert_eq!(sh(&outside, service, &[]).await, "yes");

    let started = Instant::now();
    let slow = Cmd::program(&["sleep", "20"]).timeout(Duration::from_secs(1));
    let error = outside.run(slow).await.unwrap_err();
    assert!(matches!(error, Error::Timeout { .. }), "{error:?}");
    assert!(started.elapsed() < Duration::from_secs(5));

    assert_eq!(std::fs::read_dir(&run).unwrap().count(), 0);
    let left = "systemctl --user list-units --all --no-legend 'sooth-run-*'";
    assert_eq!(sh(&machine(), left, &[]).await, "");
    sh(&machine(), "rm -r -- \"$1\"", &[&dir]).await;
}

#[tokio::test]
#[ignore = "needs a machine"]
async fn commands() {
    let machine = machine();
    let odd = "it's $(id) `id` \"x\" \\ \n\ttab é 😀 -n %s";
    let echo = Cmd::script("test", "printf %s \"$1\"").arg(odd);
    assert_eq!(machine.run(echo).await.unwrap().text(), odd);
    assert_eq!(sh(&machine, "echo $#", &["", "a b", ""]).await, "3");

    // More than any pipe holds, both ways.
    let long = "0123456789abcdef".repeat(200_000);
    let echo = Cmd::script("test", "printf %s \"$1\"; printf %s \"$1\" >&2").arg(&long);
    let out = machine.run(echo).await.unwrap();
    assert!(out.text() == long && out.stderr == long);

    let fail = |code: &str| Cmd::script("test", &format!("echo no >&2; exit {code}"));
    let error = machine.run(fail("7")).await.unwrap_err();
    assert!(
        matches!(&error, Error::Failed { code: 7, message, .. } if message == "no"),
        "{error:?}"
    );
    // ssh's own exit code can't be mistaken for the script's.
    let error = machine.run(fail("255")).await.unwrap_err();
    assert!(
        matches!(error, Error::Failed { code: 254, .. }),
        "{error:?}"
    );

    let started = Instant::now();
    let slow = Cmd::program(&["sleep", "20"]).timeout(Duration::from_secs(1));
    let error = machine.run(slow).await.unwrap_err();
    assert!(matches!(error, Error::Timeout { .. }), "{error:?}");
    assert!(started.elapsed() < Duration::from_secs(3));

    // A secret isn't in any process's arguments.
    let ps =
        "printf %s \"$1\" | cat >/dev/null; case $(ps -eo args) in *\"$2$3\"*) echo seen;; esac";
    let seen = sh(&machine, ps, &["sooth-se-cret", "sooth-se", "-cret"]).await;
    assert_eq!(seen, "");
}

#[tokio::test]
#[ignore = "needs a machine"]
async fn facts() {
    let facts = machine().facts().await.unwrap();
    println!("{facts:#?}");
    assert!(!facts.hostname.is_empty() && !facts.user.is_empty() && !facts.system.is_empty());
    assert!(facts.podman.unwrap().major >= 5);
    assert!(facts.systemd.unwrap().major >= 250);
    assert!(facts.generator);
}

#[tokio::test]
#[ignore = "needs a machine"]
async fn reading_and_writing() {
    let t = Folder::new().await;
    let files = &t.files;

    // The folder doesn't exist yet.
    let tree = files.read_tree().await.unwrap();
    assert!(tree.units.is_empty() && tree.folders.is_empty());
    let nothing = files.stamp().await.unwrap();
    assert_eq!(tree.stamp, nothing);

    let web = path("media/web.container");
    let one = "[Container]\nImage=one # é\n\n";
    files.write(&web, one, None).await.unwrap();
    let conf = path("media/web.container.d/10-a.conf");
    files.write(&conf, "[Container]\n", None).await.unwrap();
    files
        .write(&path("env/web.env"), "PASSWORD=x\n", None)
        .await
        .unwrap();
    t.sh(
        "mkdir empty .git .sooth; echo x > .git/no.container; echo x > .sooth/port-notes.toml; echo x > readme.md
          printf 'a\\377' > bad.volume; echo > 'two words.pod'
          mkdir ../elsewhere; echo '[Network]' > ../elsewhere/a.network; ln -s ../elsewhere linked
          echo > media/web.container.d/no.container; ln -s /nowhere broken.container",
    )
    .await;
    let modes = t.sh("stat -c %a media/web.container env/web.env").await;
    assert_eq!(modes, "644\n600");

    let tree = files.read_tree().await.unwrap();
    let units: Vec<_> = tree
        .units
        .iter()
        .map(|u| FilePath::of(u).to_string())
        .collect();
    assert_eq!(
        units,
        ["linked/a.network", "two words.pod", "media/web.container"]
    );
    assert_eq!(tree.units[2].file.to_string(), one);
    let folders: Vec<_> = tree.folders.iter().map(|f| f.as_str()).collect();
    assert_eq!(folders, ["empty", "env", "linked", "media"]);
    let empty: Vec<_> = tree.empty.iter().map(|f| f.as_str()).collect();
    assert_eq!(empty, ["empty"]);
    assert_eq!(tree.drop_ins.keys().collect::<Vec<_>>(), [&conf]);
    assert_eq!(tree.not_text, [path("bad.volume")]);
    assert_eq!(files.stamp().await.unwrap(), tree.stamp);
    assert_eq!(files.read(&web).await.unwrap().as_deref(), Some(one));
    assert_eq!(files.read(&path("gone.pod")).await.unwrap(), None);

    // An edit keeps the file's mode, and is noticed.
    t.sh("chmod 640 media/web.container").await;
    let two = "[Container]\nImage=two";
    files
        .write(&web, two, Some(&Revision::of(one)))
        .await
        .unwrap();
    assert_eq!(t.sh("stat -c %a media/web.container").await, "640");
    assert_ne!(files.stamp().await.unwrap(), tree.stamp);

    // Based on an old version, or on none: refused, with what is there now.
    for based_on in [Some(Revision::of(one)), None] {
        let refused = files.write(&web, "x", based_on.as_ref()).await.unwrap_err();
        assert!(
            matches!(&refused, WriteError::Conflict { current: Some(c) } if c == two),
            "{refused:?}"
        );
    }
    let refused = files
        .remove(&web, &Revision::of(one), &[])
        .await
        .unwrap_err();
    assert!(matches!(refused, WriteError::Conflict { .. }));
    assert_eq!(files.read(&web).await.unwrap().as_deref(), Some(two));

    files.remove(&web, &Revision::of(two), &[]).await.unwrap();
    let refused = files
        .write(&web, "x", Some(&Revision::of(two)))
        .await
        .unwrap_err();
    assert!(matches!(refused, WriteError::Conflict { current: None }));

    // Writing through a link changes the file, not the link.
    t.sh("echo old > ../real; ln -s ../real l.volume").await;
    let old = Revision::of("old\n");
    files
        .write(&path("l.volume"), "new", Some(&old))
        .await
        .unwrap();
    assert_eq!(
        t.sh("cat ../real; test -L l.volume && echo link").await,
        "newlink"
    );

    // Moving never replaces a file, nor does it move one that has changed.
    let text = "[Volume]\n";
    let rev = Revision::of(text);
    for file in ["m.volume", "there/m.volume"] {
        files.write(&path(file), text, None).await.unwrap();
    }
    let (from, to) = (path("m.volume"), path("new/er/m.volume"));
    let refused = files
        .rename(&from, &path("there/m.volume"), &rev, &[])
        .await;
    assert!(matches!(refused, Err(WriteError::Other(_))), "{refused:?}");
    let refused = files.rename(&from, &to, &old, &[]).await;
    assert!(matches!(
        refused,
        Err(WriteError::Conflict { current: Some(_) })
    ));
    files.rename(&from, &to, &rev, &[]).await.unwrap();
    assert_eq!(files.read(&from).await.unwrap(), None);
    assert_eq!(files.read(&to).await.unwrap().as_deref(), Some(text));

    // Of a link, only the link is moved or removed.
    let (from, to) = (path("l.volume"), path("new/l.volume"));
    let rev = Revision::of("new");
    files.rename(&from, &to, &rev, &[]).await.unwrap();
    assert_eq!(files.read(&to).await.unwrap().as_deref(), Some("new"));
    files.remove(&to, &rev, &[]).await.unwrap();
    assert_eq!(files.read(&to).await.unwrap(), None);
    assert_eq!(t.sh("test -L l.volume || cat ../real").await, "new");
    assert_eq!(t.sh("find .. -name '.sooth-*'").await, "");
    t.remove().await;
}

#[tokio::test]
#[ignore = "needs a machine"]
async fn what_goes_along() {
    let t = Folder::new().await;
    let files = &t.files;
    let unit = "[Container]\nEnvironmentFile=./web.env\n";
    let rev = Revision::of(unit);
    let web = path("media/web.container");
    let env = path("media/web.env");
    let conf = path("media/web.container.d/10-a.conf");
    for (path, text) in [(&web, unit), (&env, "A=1\n"), (&conf, "[Container]\n")] {
        files.write(path, text, None).await.unwrap();
    }
    let modes = "stat -c %a media/web.env media/web.container.d/10-a.conf";
    assert_eq!(t.sh(modes).await, "600\n644");

    // Nothing moves if one of them can't.
    let to = path("tv/web.container");
    let along = [
        (env.clone(), path("tv/web.env")),
        (conf.clone(), path("tv/web.container.d/10-a.conf")),
        (path("media/gone.env"), path("tv/gone.env")),
    ];
    files.write(&along[0].1, "B=2\n", None).await.unwrap();
    let refused = files.rename(&web, &to, &rev, &along).await.unwrap_err();
    assert!(refused.to_string().contains("tv/web.env"), "{refused}");
    assert!(files.read(&web).await.unwrap().is_some());
    t.sh("rm tv/web.env").await;
    files.rename(&web, &to, &rev, &along).await.unwrap();
    let there = "find media tv -type f | sort; ls media";
    let expected = "tv/web.container\ntv/web.container.d/10-a.conf\ntv/web.env";
    assert_eq!(t.sh(there).await, expected);

    // A folder that isn't empty says why it stays.
    let folder = |p: &str| quadlet::FolderPath::parse(p).unwrap();
    let refused = files.remove_folder(&folder("tv")).await.unwrap_err();
    assert!(refused.to_string().contains("web.env"), "{refused}");
    let refused = files.rename_folder(&folder("tv"), &folder("media")).await;
    assert!(refused.is_err());
    files.remove_folder(&folder("media")).await.unwrap();
    files
        .rename_folder(&folder("tv"), &folder("a/b"))
        .await
        .unwrap();
    assert_eq!(
        t.sh("ls; ls a/b").await,
        "a\nweb.container\nweb.container.d\nweb.env"
    );

    let all = [path("a/b/web.env"), path("a/b/web.container.d/10-a.conf")];
    files
        .remove(&path("a/b/web.container"), &rev, &all)
        .await
        .unwrap();
    assert_eq!(t.sh("find . -type f; ls a/b").await, "");

    // Of a link only the link.
    t.sh("mkdir ../far; echo > ../far/x; ln -s ../far near")
        .await;
    files
        .rename_folder(&folder("near"), &folder("a/near"))
        .await
        .unwrap();
    assert_eq!(t.sh("ls a/near").await, "x");
    files.remove_folder(&folder("a/near")).await.unwrap();
    assert_eq!(t.sh("ls ../far").await, "x");
    t.remove().await;
}

#[tokio::test]
#[ignore = "needs a machine"]
async fn env_files() {
    use host::env::{Content, EnvFile};
    let t = Folder::new().await;
    let one = "A=1\n\nB=\"é\"";
    for (file, text) in [("media/web.env", one), ("env/old.env", "C=1\n")] {
        t.files.write(&path(file), text, None).await.unwrap();
    }
    t.sh(
        "printf 'a\\000b' > media/zero.env; printf 'a\\377' > media/odd.env
          mkdir ../far; echo D=1 > ../far/far.env; echo E=1 > ../up.env; ln -s ../far near",
    )
    .await;
    let q = t.sh("pwd -P").await;
    let up = q.strip_suffix("/q").unwrap();
    let full = format!("{q}/env/old.env");
    let asked = [
        ("media", "./web.env", Some("media/web.env"), Some(one)),
        (
            "media",
            "../env/old.env",
            Some("env/old.env"),
            Some("C=1\n"),
        ),
        ("", &full, Some("env/old.env"), Some("C=1\n")),
        ("near", "far.env", Some("near/far.env"), Some("D=1\n")),
        // From where the link leads.
        ("near", "../up.env", None, None),
        ("media", "zero.env", Some("media/zero.env"), None),
        ("media", "odd.env", Some("media/odd.env"), None),
        ("media", "%t/x.env", None, None),
        ("media", "%h/no-such.env", None, None),
    ];
    let all: Vec<_> = asked
        .iter()
        .map(|(folder, file, ..)| {
            let folder = quadlet::FolderPath::parse(folder).unwrap();
            (folder, file.to_string())
        })
        .collect();
    let found = t.files.env_files(&all).await.unwrap();
    for ((_, file, at, text), found) in asked.iter().zip(&found) {
        assert_eq!(found.path, at.map(path), "{file}: {found:?}");
        let content = text.map_or(Content::Other, |text| Content::Text(text.to_string()));
        assert_eq!(found.content, content, "{file}");
    }
    assert_eq!(found[4].place, format!("{up}/up.env"));
    assert_eq!(found[7].place, "%t/x.env");
    let gone = (quadlet::FolderPath::default(), "gone.env".to_string());
    let expected = EnvFile {
        path: Some(path("gone.env")),
        place: format!("{q}/gone.env"),
        content: Content::Missing,
    };
    assert_eq!(t.files.env_files(&[gone]).await.unwrap(), [expected]);
    t.remove().await;
}

#[tokio::test]
#[ignore = "needs a machine"]
async fn checking_a_change() {
    let t = Folder::new().await;
    let good = "[Container]\nImage=quay.io/a/b:1\n";
    let known = "[Container]\nImage=quay.io/a/b:1\nNoSuchKey=1\n";
    for (file, text) in [
        ("a.container", good),
        ("known.container", known),
        ("other/b.container", good),
    ] {
        t.files.write(&path(file), text, None).await.unwrap();
    }
    let service = |n: &str| ServiceName::parse(n).unwrap();
    let check = async |file: &str, text: Option<&str>| {
        let change = (path(file), text.map(str::to_string));
        t.files.check(&[change]).await.unwrap()
    };

    // Fine. What was already wrong isn't mentioned.
    let ok = check("new/c.container", Some(good)).await;
    assert!(ok.errors.is_empty() && ok.lost.is_empty(), "{ok:?}");
    assert!(ok.generated[&service("c.service")].contains("quay.io/a/b:1"));

    let wrong = check("a.container", Some(known)).await;
    assert_eq!(wrong.errors.len(), 1, "{wrong:?}");
    assert!(wrong.errors[0].contains("a.container"));
    assert_eq!(wrong.lost, [service("a.service")]);

    // One unreadable line takes the folder's other quadlets with it.
    let broken = check("d.container", Some("[Container]\nnonsense\n")).await;
    assert!(!broken.errors.is_empty(), "{broken:?}");
    assert_eq!(broken.lost, [service("a.service")], "{broken:?}");
    assert!(broken.generated.contains_key(&service("b.service")));

    let removed = check("a.container", None).await;
    assert_eq!(removed.lost, [service("a.service")]);

    // Moving matters only to a file with paths that are relative to its folder.
    let moved = async |text: &str| {
        let changes = [
            (path("a.container"), None),
            (path("new/a.container"), Some(text.to_string())),
        ];
        t.files.check(&changes).await.unwrap()
    };
    let plain = moved(good).await;
    assert!(
        plain.lost.is_empty() && plain.changed.is_empty(),
        "{plain:?}"
    );
    let relative = format!("{good}EnvironmentFile=./a.env\n");
    let change = path("a.container");
    let old = Revision::of(good);
    t.files.write(&change, &relative, Some(&old)).await.unwrap();
    assert_eq!(moved(&relative).await.changed, [service("a.service")]);
    // Unless what they lead to moves too.
    let changes = [
        (path("a.container"), None),
        (path("new/a.container"), Some(relative.clone())),
    ];
    let along = [("a.env".to_string(), "new/a.env".to_string())];
    let together = t.files.check_moved(&changes, &along).await.unwrap();
    assert!(together.changed.is_empty(), "{together:?}");
    let old = Revision::of(&relative);
    t.files.write(&change, good, Some(&old)).await.unwrap();
    let before = t.files.stamp().await.unwrap();

    // A drop-in counts too.
    let drop_in = check(
        "a.container.d/x.conf",
        Some("[Container]\nImage=quay.io/a/c:2\n"),
    )
    .await;
    assert!(drop_in.generated[&service("a.service")].contains("quay.io/a/c:2"));
    assert_eq!(drop_in.errors, Vec::<String>::new());

    assert_eq!(t.files.stamp().await.unwrap(), before);
    let left = "ls -d \"$XDG_RUNTIME_DIR\"/sooth-check-* 2>/dev/null || true";
    assert_eq!(sh(&t.machine, left, &[]).await, "");
    t.remove().await;
}

#[tokio::test]
#[ignore = "needs a machine"]
async fn units() {
    // Ignores the stop signal, so that systemd has to kill it.
    let stubborn = "[Service]\nTimeoutStopSec=1\nExecStart=/bin/sh -c 'trap \"\" TERM; while :; do sleep 0.2; done'\n";
    let unit = TestUnit::new("stubborn", stubborn).await;
    let broken = TestUnit::new("broken", "[Service]\nExecStart=/bin/false\n").await;
    // Each seems to have started, as a container does.
    let ends = TestUnit::new("ends", "[Service]\nType=exec\nExecStart=/bin/true\n").await;
    let task = TestUnit::new("task", "[Service]\nType=oneshot\nExecStart=/bin/true\n").await;
    let again = "[Service]\nType=exec\nRestart=always\nRestartSec=200ms\nExecStart=/bin/false\n";
    let again = TestUnit::new("again", again).await;
    // Its start takes until it's stopped.
    let slow = TestUnit::new("slow", "[Service]\nType=oneshot\nExecStart=/bin/sleep 60\n").await;
    let systemd = Systemd::connect(&unit.machine).await.unwrap();
    let mut changes = systemd.changes().await.unwrap();
    systemd.reload().await.unwrap();

    let missing = ServiceName::parse("sooth-test-no-such.service").unwrap();
    let all = [
        unit.service.clone(),
        broken.service.clone(),
        missing.clone(),
    ];
    let states = systemd.states(&all).await.unwrap();
    assert_eq!(states.len(), 3, "{states:?}");
    assert!(states[&unit.service].loaded && !states[&missing].loaded);
    assert_eq!(states[&unit.service].active, Active::Inactive);

    let started = systemd.act(&unit.service, Action::Start).await.unwrap();
    assert_eq!(started.state.active, Active::Active);
    assert_eq!(started.state.sub, "running");
    assert_eq!(started.problem, None);
    let details = systemd.details(&unit.service).await.unwrap();
    // Not of the one that isn't up.
    let both = [unit.service.clone(), broken.service.clone()];
    let usage = systemd.usage(&both).await.unwrap();
    assert_eq!(usage.keys().collect::<Vec<_>>(), [&unit.service]);
    assert_eq!(usage[&unit.service].since, details.since);
    assert!(details.since.is_some() && !details.starts_at_boot);

    // Or it's stopped before the shell gets to ignoring the signal.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let stopped = systemd.act(&unit.service, Action::Stop).await.unwrap();
    assert_eq!(stopped.state.active, Active::Inactive, "{stopped:?}");
    assert_eq!(stopped.problem, None);

    // More often than systemd allows in so short a time.
    for _ in 0..7 {
        let outcome = systemd.act(&broken.service, Action::Restart).await.unwrap();
        assert_eq!(outcome.state.active, Active::Failed);
        let why = outcome.problem.as_deref();
        assert_eq!(why, Some("the service failed: exit-code"));
    }
    let start = |unit: &TestUnit| {
        let (systemd, service) = (&systemd, unit.service.clone());
        async move { systemd.act(&service, Action::Start).await.unwrap().problem }
    };
    assert_eq!(start(&task).await, None);
    let why = start(&ends).await;
    assert_eq!(why.as_deref(), Some("it ended right after the start"));
    assert!(start(&again).await.is_some());
    let stop = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        systemd.act(&slow.service, Action::Stop).await.unwrap()
    };
    let (started, stopped) = tokio::join!(start(&slow), stop);
    assert_eq!((started, stopped.problem), (None, None));
    assert_eq!(stopped.state.active, Active::Inactive);
    let details = systemd.details(&broken.service).await.unwrap();
    assert_eq!(details.result, "exit-code");
    assert!(systemd.act(&missing, Action::Start).await.is_err());

    let (mut reloaded, mut seen) = (false, Vec::new());
    let wait = Duration::from_millis(500);
    while let Ok(Some(change)) = tokio::time::timeout(wait, changes.next()).await {
        match change {
            Change::Reloaded => reloaded = true,
            Change::State {
                service, active, ..
            } if service == unit.service => seen.push(active),
            Change::State { .. } => {}
        }
    }
    assert!(reloaded);
    assert!(seen.contains(&Active::Active), "{seen:?}");
    assert!(seen.contains(&Active::Deactivating), "{seen:?}");
    assert_eq!(seen.last(), Some(&Active::Inactive), "{seen:?}");
    assert!(systemd.environment().await.unwrap().contains_key("PATH"));
    for unit in [unit, broken, ends, task, again, slow] {
        unit.remove().await;
    }
}

/// Waits until the snapshot is as expected.
async fn until(follower: &mut Follower, what: &str, is: impl Fn(&Follower) -> bool) {
    let wait = async {
        while !is(follower) {
            follower.next().await.expect("still followed");
        }
    };
    let done = tokio::time::timeout(Duration::from_secs(20), wait).await;
    assert!(done.is_ok(), "{what}: {:#?}", follower.snapshot());
}

#[tokio::test]
#[ignore = "needs a machine"]
async fn a_template_does_not_hide_the_others() {
    let systemd = Systemd::connect(&machine()).await.unwrap();
    let all = [
        "sooth-test-a@.service",
        "two words.service",
        "sooth-test-b.service",
    ];
    let all = all.map(|n| ServiceName::parse(n).unwrap());
    let states = systemd.states(&all).await.unwrap();
    assert_eq!(states.keys().collect::<Vec<_>>(), [&all[2]]);
    assert!(systemd.states(&all[..1]).await.unwrap().is_empty());
}

#[tokio::test]
#[ignore = "needs a machine"]
async fn following_a_machine() {
    let t = Folder::new().await;
    // The quadlet is in a folder systemd doesn't read. This has its service.
    let unit = TestUnit::new("live", "[Service]\nExecStart=/bin/sleep 60\n").await;
    let file = path(&format!("media/{}.container", unit.service.base()));
    let name = quadlet::FileName::parse(file.as_str().strip_prefix("media/").unwrap()).unwrap();
    let text = "[Container]\nImage=one\n";
    t.files.write(&file, text, None).await.unwrap();

    let machine = Machine::start(t.files.clone());
    assert!(matches!(machine.snapshot().link, LinkState::Connecting));
    assert!(matches!(machine.systemd(), Err(Error::Offline)));
    let mut follower = machine.follow();
    let online = |f: &Follower| f.snapshot().link.is_online();
    until(&mut follower, "online", online).await;
    assert!(follower.snapshot().facts.is_some());
    assert_eq!(follower.snapshot().units.len(), 1);

    let is = |loaded: bool, active: Active| {
        let name = name.clone();
        move |f: &Follower| {
            let state = f.snapshot().units.get(&name).and_then(|u| u.state.clone());
            state.is_some_and(|s| s.loaded == loaded && s.active == active)
        }
    };
    let systemd = machine.systemd().unwrap();
    systemd.reload().await.unwrap();
    until(&mut follower, "loaded", is(true, Active::Inactive)).await;
    systemd.act(&unit.service, Action::Start).await.unwrap();
    until(&mut follower, "started", is(true, Active::Active)).await;
    systemd.act(&unit.service, Action::Stop).await.unwrap();
    until(&mut follower, "stopped", is(true, Active::Inactive)).await;

    // Files changed by someone else, without telling systemd.
    let began = Instant::now();
    t.sh("echo '[Volume]' > new.volume").await;
    until(&mut follower, "a new file", |f| {
        f.snapshot().units.len() == 2
    })
    .await;
    println!("a new file was noticed after {:?}", began.elapsed());
    // One of ours is known as soon as it's saved.
    let new = path("new.volume");
    let old = Revision::of("[Volume]\n");
    let text = "[Volume]\nLabel=a=b\n";
    machine.save(&new, text, Some(&old)).await.unwrap();
    let snapshot = machine.snapshot();
    let mut units = snapshot.units.values();
    assert!(units.any(|u| u.unit.file.to_string() == text));
    let refused = machine.save(&new, "x", Some(&old)).await.unwrap_err();
    let current = Some(text.to_string());
    assert!(
        matches!(&refused, ChangeError::Write(WriteError::Conflict { current: c }) if *c == current),
        "{refused:?}"
    );

    let there = path("sub/new.volume");
    let old = Revision::of(text);
    machine.move_to(&new, &there, &old, &[]).await.unwrap();
    let units = machine.snapshot().units.clone();
    assert!(units.values().any(|u| FilePath::of(&u.unit) == there));

    // Drop-ins, env files and folders.
    let conf = path("sub/new.volume.d/own.conf");
    let label = "[Volume]\nVolumeName=own\n";
    machine.save(&conf, label, None).await.unwrap();
    let volume = |m: &Machine| {
        let units = &m.snapshot().units;
        units[&quadlet::FileName::parse("new.volume").unwrap()].clone()
    };
    assert_eq!(volume(&machine).whole.podman_name().as_deref(), Some("own"));
    assert_eq!(volume(&machine).drop_ins, std::slice::from_ref(&conf));
    let folder = |p: &str| quadlet::FolderPath::parse(p).unwrap();
    machine
        .rename_folder(&folder("sub"), &folder("sub2"))
        .await
        .unwrap();
    assert_eq!(volume(&machine).unit.folder, folder("sub2"));
    let conf = path("sub2/new.volume.d/own.conf");
    machine
        .remove_beside(&conf, &Revision::of(label))
        .await
        .unwrap();
    assert!(volume(&machine).drop_ins.is_empty());
    let env = path("sub2/new.env");
    machine.save(&env, "A=1\n", None).await.unwrap();
    machine
        .remove_beside(&env, &Revision::of("A=1\n"))
        .await
        .unwrap();
    t.sh("mkdir empty").await;
    until(&mut follower, "a new folder", |f| {
        f.snapshot().folder.folders.contains(&folder("empty"))
    })
    .await;
    machine.remove_folder(&folder("empty")).await.unwrap();
    assert!(!machine.snapshot().folder.folders.contains(&folder("empty")));

    // Removing stops the service first, unless the file has changed.
    systemd.act(&unit.service, Action::Start).await.unwrap();
    until(&mut follower, "started again", is(true, Active::Active)).await;
    let live = machine.snapshot().units[&name].clone();
    let refused = machine.remove(&live, &old, &[]).await.unwrap_err();
    assert!(matches!(
        refused,
        ChangeError::Write(WriteError::Conflict { .. })
    ));
    let state = async || systemd.state(&unit.service).await.unwrap().active;
    assert_eq!(state().await, Active::Active);
    let old = Revision::of("[Container]\nImage=one\n");
    machine.remove(&live, &old, &[]).await.unwrap();
    assert_eq!(state().await, Active::Inactive);
    assert!(!machine.snapshot().units.contains_key(&name));
    assert_eq!(t.files.read(&file).await.unwrap(), None);
    // So that there are two again.
    machine
        .save(&path("b.volume"), "[Volume]\n", None)
        .await
        .unwrap();
    follower = machine.follow();

    let began = Instant::now();
    t.sh("mkdir ../linked; ln -s ../linked linked; echo > linked/l.pod")
        .await;
    until(&mut follower, "a linked folder", |f| {
        f.snapshot().units.len() == 3
    })
    .await;
    t.sh("rm linked/l.pod").await;
    until(&mut follower, "a file in it", |f| {
        f.snapshot().units.len() == 2
    })
    .await;
    println!("a linked folder was noticed after {:?}", began.elapsed());

    drop(systemd);
    // Not `stop`, which ends the connection that the other tests share.
    unit.remove().await;
    t.remove().await;
}

#[tokio::test]
#[ignore = "needs a machine"]
async fn logs() {
    let text = "[Service]\nExecStart=/bin/sh -c 'echo one; echo two; sleep 2; echo three; exec sleep 60'\n";
    let unit = TestUnit::new("logs", text).await;
    let systemd = Systemd::connect(&unit.machine).await.unwrap();
    systemd.reload().await.unwrap();
    systemd.act(&unit.service, Action::Start).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;

    let own = |l: &host::journal::LogLine| ["one", "two", "three"].contains(&&*l.message);
    let old = unit.machine.logs(&unit.service, 50).await.unwrap();
    let run = old.iter().find(|l| own(l)).unwrap().run.clone();
    assert!(run.is_some());
    // systemd's own lines are told to be from the same run.
    let started = old.iter().find(|l| l.message.starts_with("Started"));
    assert_eq!(started.unwrap().run, run, "{old:#?}");

    let mut logs = unit.machine.follow_logs(&unit.service, 50).await.unwrap();
    let mut seen = Vec::new();
    while seen.len() < 3 {
        let next = tokio::time::timeout(Duration::from_secs(10), logs.next()).await;
        let line = next.expect("a line in time").unwrap().unwrap();
        if own(&line) {
            seen.push(line.message);
        }
    }
    assert_eq!(seen, ["one", "two", "three"]);

    unit.remove().await;
}

#[tokio::test]
#[ignore = "needs a machine"]
async fn what_happened_lately() {
    let up = TestUnit::new("up", "[Service]\nExecStart=/bin/sleep 60\n").await;
    let text = "[Service]\nExecStart=/bin/sh -c 'echo no room >&2; sleep 0.2; exit 3'\n\
                Restart=on-failure\nRestartSec=1\n";
    let broken = TestUnit::new("flaky", text).await;
    let machine = &up.machine;
    let systemd = Systemd::connect(machine).await.unwrap();
    systemd.reload().await.unwrap();
    let _ = systemd.act(&broken.service, Action::Start).await;
    for action in [Action::Start, Action::Restart] {
        systemd.act(&up.service, action).await.unwrap();
    }
    // Until it has failed a second time.
    tokio::time::sleep(Duration::from_secs(3)).await;
    let log = machine.logs(&broken.service, 50).await.unwrap();
    assert_eq!(last_words(&log), Some("no room"), "{log:#?}");
    systemd.act(&broken.service, Action::Stop).await.unwrap();
    systemd.act(&up.service, Action::Stop).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;

    let events = machine.activity(&[&up.service, &broken.service]).await;
    let events = events.unwrap();
    let about = |service: &ServiceName| {
        let mine = events.iter().filter(|e| e.service == *service);
        mine.map(|e| e.what).collect::<Vec<_>>()
    };
    assert_eq!(
        about(&up.service),
        [What::Started, What::Restarted, What::Stopped],
        "{events:#?}"
    );
    let failed = events.iter().find(|e| e.what == What::Failed).unwrap();
    assert_eq!(failed.service, broken.service);
    assert_eq!(failed.result.as_deref(), Some("exit-code"));
    assert!(failed.times > 1, "{failed:?}");
    assert!(machine.activity(&[]).await.unwrap().is_empty());

    up.remove().await;
    broken.remove().await;
}

#[tokio::test]
#[ignore = "needs a machine"]
async fn what_podman_made_of_it() {
    let t = Folder::new().await;
    // Systemd doesn't look into this folder, so it has none of these.
    let name = format!("sooth-test-{}-bad.container", std::process::id());
    let text = "[Container]\nImage=quay.io/x\nNoSuchKey=1\n";
    t.files.write(&path(&name), text, None).await.unwrap();
    let service = ServiceName::parse(&name.replace(".container", ".service")).unwrap();
    let loaded = t.files.loaded(&service).await.unwrap();
    let Loaded::Missing(said) = loaded else {
        panic!("{loaded:?}");
    };
    assert!(said.iter().any(|m| m.contains("NoSuchKey")), "{said:?}");

    let unit = TestUnit::new("made", "[Service]\nExecStart=/bin/true\n").await;
    let loaded = t.files.loaded(&unit.service).await.unwrap();
    let Loaded::Service(text) = loaded else {
        panic!("{loaded:?}");
    };
    assert!(text.starts_with("# /") && text.contains("ExecStart=/bin/true"));
    unit.remove().await;
    t.remove().await;
}

#[tokio::test]
#[ignore = "needs a machine"]
async fn nothing_runs_on_when_nobody_listens() {
    let machine = machine();
    // Says nothing, so it can't notice by itself that nobody is there.
    let length = format!("7{}.5", std::process::id());
    let quiet = Cmd::script("test", "echo ready; exec sleep \"$1\"").arg(&length);
    let mut lines = machine.stream(quiet).await.unwrap();
    assert_eq!(lines.next().await.unwrap().as_deref(), Some("ready"));
    tokio::time::sleep(Duration::from_millis(300)).await;
    let count = "pgrep -fxc \"sleep $1\" || true";
    assert_eq!(sh(&machine, count, &[&length]).await, "1");
    drop(lines);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(sh(&machine, count, &[&length]).await, "0");
}

#[tokio::test]
#[ignore = "needs a machine"]
async fn podman() {
    let machine = machine();
    println!("{:?}", machine.health().await.unwrap());
    let images = sh(&machine, "podman images -q | head -n 3", &[]).await;
    let mut images: Vec<&str> = images.lines().collect();
    let here = images.len();
    images.extend(["localhost/sooth-no-such:1", "--help"]);
    let ports = machine.exposed_ports(&images).await.unwrap();
    println!("{ports:?}");
    assert_eq!(ports.len(), here);
    let error = machine.pull("localhost/sooth-no-such:1").await.unwrap_err();
    println!("{error}");
    assert!(matches!(error, Error::Failed { .. }));
}

/// Nothing to do with the machine under test, but it needs `ssh`.
#[tokio::test]
#[ignore = "needs a machine"]
async fn who_answers_in_a_pod() {
    let t = Folder::new().await;
    let image = format!("localhost/sooth-test-{}:1", std::process::id());
    let pod = "[Pod]\nPublishPort=127.0.0.1:8080:80\n";
    t.files.write(&path("p.pod"), pod, None).await.unwrap();
    let web = format!("[Container]\nPod=p.pod\nImage={image}\n");
    let file = path("web.container");
    t.files.write(&file, &web, None).await.unwrap();

    let machine = Machine::start(t.files.clone());
    let mut follower = machine.follow();
    let has = |f: &Follower| f.snapshot().supplies.is_some();
    until(&mut follower, "the supplies", has).await;
    let ports = |s: &host::model::Snapshot| {
        let live = &s.units[&quadlet::FileName::parse("web.container").unwrap()];
        live.ports.len()
    };
    assert_eq!(ports(follower.snapshot()), 0);

    let import = "mkdir ../empty; tar -C ../empty -cf ../image.tar .\n\
                  podman import -q -c 'EXPOSE 80' ../image.tar";
    t.sh(&format!("{import} {image}")).await;
    until(&mut follower, "an image", |f| ports(f.snapshot()) == 1).await;

    let began = Instant::now();
    t.sh(&format!("podman rmi {image}")).await;
    until(&mut follower, "no image", |f| ports(f.snapshot()) == 0).await;
    println!("a missing image was noticed after {:?}", began.elapsed());
    // Not `stop`, which ends the connection that the other tests share.
    t.remove().await;
}

#[tokio::test]
#[ignore = "needs a machine"]
async fn alerts() {
    let t = Folder::new().await;
    let run = async |script: &str| {
        let conf = "c=${XDG_CONFIG_HOME:-$HOME/.config}\n";
        sh(&t.machine, &format!("{conf}{script}"), &[]).await
    };
    let there = "ls -d \"$c/sooth\" \"$c/systemd/user/sooth-alert@.service\" 2>/dev/null; true";
    if !run(there).await.is_empty() {
        println!("not tried, because this machine has alerts already");
        return t.remove().await;
    }
    let unit = "[Unit]\nOnFailure=sooth-alert@%n.service\n[Service]\nExecStart=/bin/sleep 300\n";
    let running = TestUnit::new("alert", unit).await;
    let service = running.service.as_str().to_string();
    run(&format!("systemctl --user start {service}")).await;

    let machine = Machine::start(t.files.clone());
    let mut follower = machine.follow();
    let online = |f: &Follower| f.snapshot().link.is_online();
    until(&mut follower, "the connection", online).await;
    assert_eq!(machine.alerts().await.unwrap().state, AlertState::Off);
    assert!(machine.set_alerts(None).await.is_err());

    // Nothing listens there.
    let to = Target::new(TargetKind::Ntfy, "http://127.0.0.1:1/geheim", Some("tk")).unwrap();
    machine.set_alerts(Some(&to)).await.unwrap();
    let now = machine.alerts().await.unwrap();
    assert_eq!((now.state, now.to), (AlertState::On, Some(to)));
    machine.set_alerts(None).await.unwrap();
    let mode = run("stat -c %a \"$c/sooth/alert.conf\"").await;
    assert_eq!(mode, "600");
    let why = machine.test_alert().await.unwrap_err().to_string();
    assert!(why.contains("curl") && !why.contains("geheim"), "{why}");

    // It has been running since before.
    run(&format!("systemctl --user kill -s KILL {service}")).await;
    let state = format!("sleep 1; systemctl --user is-active sooth-alert@{service}.service; true");
    assert_eq!(run(&state).await, "active");
    machine.remove_alerts().await.unwrap();
    assert_eq!(run(&state).await, "inactive");
    assert_eq!(run(there).await, "");
    assert_eq!(machine.alerts().await.unwrap().state, AlertState::Off);
    // Not `stop`, which ends the connection that the other tests share.
    running.remove().await;
    t.remove().await;
}

#[tokio::test]
#[ignore = "needs a machine"]
async fn timers() {
    let t = Folder::new().await;
    let folder = "$XDG_RUNTIME_DIR/systemd/user";
    let name = format!("sooth-test-{}-timer", std::process::id());
    let service = "[Service]\nType=oneshot\nExecStart=/bin/false\n";
    let failing = TestUnit::new("timer", service).await;
    let timer = "[Unit]\nDescription=For a test\n\
                 [Timer]\nOnCalendar=*-*-* 03:00\nOnActiveSec=0\nOnUnitActiveSec=1h\n";
    let write =
        format!("printf %s \"$1\" > \"{folder}/{name}.timer\"; systemctl --user daemon-reload");
    sh(&t.machine, &write, &[timer]).await;

    let machine = Machine::start(t.files.clone());
    let mut follower = machine.follow();
    let online = |f: &Follower| f.snapshot().link.is_online();
    until(&mut follower, "the connection", online).await;
    let mine = async || {
        let all = machine.timers().await.unwrap();
        all.into_iter()
            .find(|one| one.name == format!("{name}.timer"))
    };
    let off = mine().await.unwrap();
    assert_eq!(
        (off.active, off.next, off.last),
        (Active::Inactive, None, None)
    );
    assert_eq!(off.description, "For a test");

    sh(
        &t.machine,
        &format!("systemctl --user start {name}.timer; sleep 2"),
        &[],
    )
    .await;
    let on = mine().await.unwrap();
    assert_eq!((on.active, on.starts_at_boot), (Active::Active, false));
    assert_eq!(on.starts, format!("{name}.service"));
    assert!(
        on.waits_for
            .contains(&When::Calendar("*-*-* 03:00:00".to_string()))
    );
    let hour = Duration::from_secs(3600);
    assert!(on.waits_for.contains(&When::After(hour, Since::Began)));
    let (last, next) = (on.last.unwrap(), on.next.unwrap());
    // At three, or an hour after it ran, by the machine's own clock. Systemd may
    // be a minute late.
    assert!(next > last && next - last <= 3_660_000_000, "{last} {next}");
    assert_eq!(on.run.unwrap().result, "exit-code");

    let stop = format!("systemctl --user stop {name}.timer; rm \"{folder}/{name}.timer\"");
    sh(&t.machine, &stop, &[]).await;
    failing.remove().await;
    assert_eq!(mine().await, None);
    t.remove().await;
}

/// Only reads. Turning updates on, or running them, would restart containers that
/// have nothing to do with this test.
#[tokio::test]
#[ignore = "needs a machine"]
async fn updates() {
    let t = Folder::new().await;
    let machine = Machine::start(t.files.clone());
    let mut follower = machine.follow();
    let online = |f: &Follower| f.snapshot().link.is_online();
    until(&mut follower, "the connection", online).await;

    let there = "systemctl --user cat podman-auto-update.timer >/dev/null 2>&1 && echo yes || true";
    let there = sh(&t.machine, there, &[]).await == "yes";
    let timer = machine.update_timer().await.unwrap();
    assert_eq!(timer.is_some(), there);
    if let Some(timer) = timer {
        assert_eq!(timer.starts, "podman-auto-update.service");
    }

    t.machine.last_update_run().await.unwrap();
    // A registry may refuse, but what podman lists has to be understood.
    match t.machine.waiting_updates().await {
        Ok(found) => assert!(
            found
                .all
                .iter()
                .all(|one| one.service.ends_with(".service"))
        ),
        Err(Error::Failed { .. }) => {}
        Err(other) => panic!("{other:?}"),
    }

    let running = t.machine.running_images().await.unwrap();
    for (service, image) in &running {
        assert!(service.ends_with(".service"), "{service}");
        assert!(!image.name.is_empty() && image.id.len() == 64, "{image:?}");
    }

    let asked = ["quay.io/some/thing:1", "sooth-test-not-there:1"];
    let names = t.machine.full_names(&asked).await.unwrap();
    assert_eq!(names.len(), 1);
    assert_eq!(names[asked[0]].to_string(), asked[0]);
    t.remove().await;
}

#[tokio::test]
#[ignore = "needs a machine"]
async fn secrets_logins_and_variables() {
    let transport = machine();
    let conf = "f=${XDG_CONFIG_HOME:-$HOME/.config}/environment.d/50-sooth.conf\n";
    let run = async |script: &str| sh(&transport, &format!("{conf}{script}"), &[]).await;
    let before = run("cat \"$f\" 2>/dev/null; true").await;
    let machine = Machine::start(Files::new(transport.clone()));
    let mut follower = machine.follow();
    let has = |f: &Follower| f.snapshot().supplies.is_some();
    until(&mut follower, "the supplies", has).await;
    let now = || machine.snapshot().supplies.clone().unwrap();
    assert_eq!(now().problem, None);

    let name = format!("sooth-test-{}", std::process::id());
    let secret = || now().secrets.iter().find(|s| s.name == name).cloned();
    let value = "it's \"a\" \\n $HOME `x` {{.ID}}\n\n";
    machine.set_secret(&name, value, false).await.unwrap();
    assert_eq!(machine.secret_value(&name).await.unwrap(), value);
    let first = secret().unwrap();
    let again = machine.set_secret(&name, "2", false).await.unwrap_err();
    assert!(again.to_string().contains("in use"), "{again}");
    machine.set_secret(&name, "2", true).await.unwrap();
    assert_eq!(machine.secret_value(&name).await.unwrap(), "2");
    assert_ne!(secret().unwrap().changed, first.changed);
    machine.remove_secret(&name).await.unwrap();
    assert_eq!(secret(), None);

    let name = format!("SOOTH_TEST_{}", std::process::id());
    let variable = || now().variables.iter().find(|v| v.name == name).cloned();
    let value = r#" $HOME ${HOME} $$ "a" 'b' \n `c` # d ; é "#;
    for value in [value, "x"] {
        machine.set_variable(&name, Some(value)).await.unwrap();
        let variable = variable().unwrap();
        assert_eq!(variable.value.as_deref(), Some(value));
        assert!(variable.is_ours());
    }
    // As older versions of sooth do. It must not win over the file.
    let set = format!("systemctl --user set-environment {name}=old");
    run(&set).await;
    machine.set_variable(&name, Some("new")).await.unwrap();
    assert_eq!(variable().unwrap().value.as_deref(), Some("new"));
    run(&set).await;
    machine.set_variable(&name, None).await.unwrap();
    assert_eq!(variable(), None);
    if before.is_empty() {
        run("rm \"$f\"").await;
    } else {
        assert_eq!(run("cat \"$f\"").await, before);
    }

    // Nothing listens there.
    let logins = now().logins.clone();
    let refused = machine.log_in("localhost:1", "me", "geheim").await;
    let refused = refused.unwrap_err().to_string();
    assert!(
        refused.contains("localhost:1") && !refused.contains("geheim"),
        "{refused}"
    );
    assert_eq!(now().logins, logins);
    // Not `stop`, which ends the connection that the other tests share.
}

#[tokio::test]
#[ignore = "needs a machine"]
async fn nobody_answers() {
    let nobody = Transport::ssh(SshHost::parse("ssh://127.0.0.1:1").unwrap()).unwrap();
    let is_right =
        |e: &Error| matches!(e, Error::Ssh(SshProblem::Unreachable(m)) if m.contains("refused"));
    let error = nobody.run(Cmd::program(&["true"])).await.unwrap_err();
    assert!(is_right(&error), "{error:?}");
    let error = nobody.bus().await.unwrap_err();
    assert!(is_right(&error), "{error:?}");
}

/// Over SSH only. Nothing is written: a key that is known stays as it is.
#[tokio::test]
#[ignore = "needs a machine"]
async fn the_machines_key() {
    let host = std::env::var("SOOTH_TEST_HOST").unwrap_or_default();
    let Some(host) = SshHost::parse(&host) else {
        return println!("skipped: SOOTH_TEST_HOST isn't set");
    };
    let key = HostKey::of(&host).await.unwrap();
    println!("{key:?}");
    assert!(key.fingerprint.starts_with("SHA256:"));
    HostKey::trust(&host, &key.fingerprint).await.unwrap();
}

#[tokio::test]
#[ignore = "needs a real machine"]
async fn backups() {
    let on_machine = machine();
    let name = format!("sooth-test-{}", std::process::id());
    let folder = Folder::new().await;
    sh(&on_machine, "mkdir \"$1/q\"", &[&folder.dir]).await;
    let backups = format!("{}/b", folder.dir);
    let user = TestUnit::new("volume", "[Service]\nExecStart=sleep 600\n").await;
    sh(&on_machine, "podman volume create -- \"$1\"", &[&name]).await;
    let run = async |script: &str| {
        let script = format!(
            "at=$(podman volume inspect --format '{{{{.Mountpoint}}}}' -- \"$1\")\ncd \"$at\"\n{script}"
        );
        sh(&on_machine, &script, &[&name]).await
    };
    run("echo old > file; mkdir folder; echo x > folder/.hidden").await;
    folder
        .sh(&format!(
            "printf '[Unit]\\n[Container]\\nImage=x\\nServiceName={}\\nVolume={name}:/d\\n' > a.container",
            user.service.as_str().trim_end_matches(".service")
        ))
        .await;
    sh(
        &on_machine,
        "systemctl --user daemon-reload; systemctl --user start -- \"$1\"",
        &[user.service.as_str()],
    )
    .await;
    let one = Machine::start(folder.files.clone());
    let mut follower = one.follow();
    until(&mut follower, "up, with its volume", |f| {
        let s = f.snapshot();
        let is_up =
            |u: &Arc<LiveUnit>| u.state.as_ref().is_some_and(|s| s.active == Active::Active);
        let is_there = |s: &Arc<Supplies>| s.volumes.iter().any(|v| v.name == name);
        s.units.values().any(is_up) && s.supplies.as_ref().is_some_and(is_there)
    })
    .await;

    let steps = std::sync::Mutex::new(Vec::new());
    let say = |step| steps.lock().unwrap().push(step);
    let back_up = Job::BackUp {
        volumes: vec![name.clone()],
    };
    // Someone else's folder isn't made by itself.
    let gone = one.back_up(&backups, &back_up, say).await.unwrap_err();
    assert_eq!(gone.to_string(), format!("there is no folder {backups}"));
    assert!(matches!(gone, BackupError::Refused(_)));
    on_machine.prepare_backups(&backups).await.unwrap();

    steps.lock().unwrap().clear();
    let made = one.back_up(&backups, &back_up, say).await.unwrap();
    let copying = Step::Copying(name.clone());
    let all = [
        Step::Checking,
        Step::Stopping,
        copying.clone(),
        Step::Starting,
    ];
    assert_eq!(std::mem::take(&mut *steps.lock().unwrap()), all);
    let found = on_machine.backups(&backups).await.unwrap();
    assert_eq!((&found.folder, found.running), (&backups, false));
    assert!(found.free.unwrap() > 0 && found.problem.is_none());
    let [backup] = &*found.files else {
        panic!("{found:?}")
    };
    assert_eq!((&backup.file, &backup.volume), (&made[0], &name));
    let mode = format!("stat -c %a \"$1/{}\"", backup.file);
    assert_eq!(sh(&on_machine, &mode, &[&backups]).await, "600");

    run("echo new > file; echo later > later").await;
    let restore = Job::Restore {
        file: backup.file.clone(),
        first: true,
    };
    // Names have seconds in them, but nothing may be lost if two are the same.
    let made = one.back_up(&backups, &restore, say).await.unwrap();
    assert_ne!(made[0], backup.file);
    assert!(
        steps
            .lock()
            .unwrap()
            .contains(&Step::Restoring(name.clone()))
    );
    let now = run("cat file folder/.hidden; ls").await;
    assert_eq!(now, "old\nx\nfile\nfolder");
    let state = one.systemd().unwrap().state(&user.service).await.unwrap();
    assert_eq!(state.active, Active::Active);
    let size = on_machine.volume_size(&name).await.unwrap();
    assert!(size.is_some_and(|size| size > 5));

    // What isn't whole is noticed while the volume is still there.
    let cut = format!("{name}-2020-01-01-000000.tar");
    let script = format!("cd \"$1\" && head -c 1024 {} > {cut}", backup.file);
    sh(&on_machine, &script, &[&backups]).await;
    let restore = Job::Restore {
        file: cut.clone(),
        first: false,
    };
    let refused = one.back_up(&backups, &restore, say).await.unwrap_err();
    assert!(matches!(refused, BackupError::Refused(_)), "{refused:?}");
    assert_eq!(run("cat file").await, "old");
    on_machine.remove_backup(&backups, &cut).await.unwrap();
    let left = on_machine.backups(&backups).await.unwrap().files;
    assert_eq!(left.len(), 2);

    drop((follower, one));
    user.remove().await;
    sh(&on_machine, "podman volume rm -- \"$1\"", &[&name]).await;
    folder.remove().await;
}
