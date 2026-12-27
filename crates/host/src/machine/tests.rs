//! The task against a machine that only exists here. Time is tokio's paused
//! clock, so minutes pass at once.

use std::sync::Mutex;

use quadlet::FileName;
use quadlet::ports::Port;
use tokio::sync::mpsc;

use super::*;
use crate::model::testing::{service, state, tree};
use crate::systemd::Active;

/// What the machine is like, and what was asked of it.
struct World {
    /// Why connecting fails, if it does.
    down: Option<fn() -> Error>,
    linger: bool,
    files: Vec<(&'static str, &'static str)>,
    states: BTreeMap<ServiceName, UnitState>,
    /// Each call and when it came, in seconds.
    calls: Vec<(&'static str, u64)>,
    events: Option<mpsc::UnboundedSender<Result<Event>>>,
    started: Instant,
    environment: BTreeMap<String, String>,
    /// How long podman takes, and whether it works.
    podman: (Duration, bool),
}

#[derive(Clone)]
struct Fake(Arc<Mutex<World>>);

struct FakeSession {
    world: Fake,
    events: mpsc::UnboundedReceiver<Result<Event>>,
}

fn unreachable() -> Error {
    Error::Ssh(SshProblem::Unreachable("no route".to_string()))
}

fn refused() -> Error {
    Error::Ssh(SshProblem::Refused("publickey".to_string()))
}

fn unknown_key() -> Error {
    Error::Ssh(SshProblem::UnknownKey("nas".to_string()))
}

fn missing() -> Error {
    Error::Missing("systemd-stdio-bridge".to_string())
}

impl Fake {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(World {
            down: None,
            linger: true,
            files: vec![("a.container", "1"), ("b.container", "1")],
            states: BTreeMap::from([
                (service("a.service"), state(Active::Active, "running")),
                (service("b.service"), state(Active::Inactive, "dead")),
            ]),
            calls: Vec::new(),
            events: None,
            started: Instant::now(),
            environment: BTreeMap::new(),
            // So long that most tests never hear of it.
            podman: (Duration::from_secs(1_000_000_000), true),
        })))
    }

    fn world(&self) -> std::sync::MutexGuard<'_, World> {
        self.0.lock().unwrap()
    }

    fn called(&self, what: &'static str) {
        let mut world = self.world();
        let when = world.started.elapsed().as_secs();
        world.calls.push((what, when));
    }

    /// What was asked since the last time.
    fn calls(&self) -> Vec<(&'static str, u64)> {
        std::mem::take(&mut self.world().calls)
    }

    fn send(&self, event: Result<Event>) {
        self.world().events.as_ref().unwrap().send(event).unwrap();
    }

    fn say(&self, name: &str, active: Active, sub: &str) {
        self.send(Ok(Event::Systemd(Change::State {
            service: service(name),
            active,
            sub: sub.to_string(),
        })));
    }

    /// Cuts the connection, and keeps it cut.
    fn cut(&self, why: fn() -> Error) {
        self.world().down = Some(why);
        self.send(Err(why()));
    }

    fn tree(&self) -> Tree {
        tree(&self.world().files)
    }

    fn facts(&self) -> Facts {
        Facts {
            hostname: "nas".to_string(),
            user: "me".to_string(),
            system: "Debian".to_string(),
            podman: None,
            systemd: None,
            generator: true,
            linger: self.world().linger,
            selinux: false,
        }
    }

    /// Starts the task on it. It ends with the test's runtime.
    fn start(&self) -> Arc<Shared> {
        let shared = Arc::new(Shared::new());
        tokio::spawn(run(self.clone(), shared.clone()));
        shared
    }
}

impl Connect for Fake {
    type Session = FakeSession;

    async fn connect(&self) -> Result<(FakeSession, Facts, Tree)> {
        self.called("connect");
        if let Some(why) = self.world().down {
            return Err(why());
        }
        let (send, events) = mpsc::unbounded_channel();
        self.world().events = Some(send);
        let world = self.clone();
        Ok((FakeSession { world, events }, self.facts(), self.tree()))
    }
}

impl Source for Fake {
    async fn supplies(
        &self,
        images: BTreeSet<String>,
        last: Option<&Reading>,
    ) -> Result<Option<Reading>> {
        let (environment, (pause, works)) = {
            let world = self.world();
            (world.environment.clone(), world.podman)
        };
        tokio::time::sleep(pause).await;
        if !works {
            return Err(unreachable());
        }
        let mut new = Reading::default();
        new.environment = environment;
        let port = |image| (image, vec![Port::parse("80").unwrap()]);
        new.exposed = images.into_iter().map(port).collect();
        Ok(Some(new).filter(|new| last != Some(new)))
    }
}

impl Session for FakeSession {
    type Source = Fake;

    fn source(&self) -> Fake {
        self.world.clone()
    }

    async fn next(&mut self) -> Result<Event> {
        self.events.recv().await.unwrap()
    }

    fn next_ready(&mut self) -> Option<Event> {
        // An error has to wait for `next`.
        self.events.try_recv().ok()?.ok()
    }

    async fn facts(&self) -> Result<Facts> {
        self.world.called("facts");
        Ok(self.world.facts())
    }

    async fn stamp(&self) -> Result<Stamp> {
        self.world.called("stamp");
        Ok(self.world.tree().stamp)
    }

    async fn read_tree(&mut self) -> Result<Tree> {
        self.world.called("tree");
        Ok(self.world.tree())
    }

    async fn states(&self, services: &[ServiceName]) -> Result<BTreeMap<ServiceName, UnitState>> {
        self.world.called("states");
        let mut states = self.world.world().states.clone();
        states.retain(|s, _| services.contains(s));
        Ok(states)
    }
}

fn changed(update: &Update) -> Vec<(&str, Option<Active>)> {
    let one = |u: &Arc<crate::model::LiveUnit>| u.state.as_ref().map(|s| s.active);
    update
        .units
        .iter()
        .map(|u| (u.unit.name.as_str(), one(u)))
        .collect()
}

async fn next(follower: &mut Follower) -> Update {
    let wait = Duration::from_secs(3600);
    let update = tokio::time::timeout(wait, follower.next()).await;
    update.expect("an update").expect("still followed")
}

/// Lets `secs` go by.
async fn pass(secs: u64) {
    tokio::time::sleep(Duration::from_secs(secs)).await;
}

#[tokio::test(start_paused = true)]
async fn first_everything_then_what_changes() {
    let fake = Fake::new();
    let shared = fake.start();
    let mut follower = shared.follow();
    assert_eq!(follower.snapshot().link, LinkState::Connecting);

    let all = next(&mut follower).await;
    assert_eq!((all.since, all.rev), (0, 1));
    assert_eq!(all.link, Some(LinkState::Online));
    assert_eq!(all.facts.as_ref().unwrap().hostname, "nas");
    let (on, off) = (Some(Active::Active), Some(Active::Inactive));
    assert_eq!(changed(&all), [("a.container", on), ("b.container", off)]);
    assert_eq!(fake.calls(), [("connect", 0), ("states", 0)]);

    // Of these, two change nothing here, and the rest arrive together.
    fake.say("dbus.service", Active::Failed, "failed");
    fake.say("a.service", Active::Active, "running");
    fake.say("b.service", Active::Activating, "start");
    fake.say("b.service", Active::Active, "running");
    let update = next(&mut follower).await;
    assert_eq!((update.since, update.rev), (1, 2));
    assert_eq!(changed(&update), [("b.container", on)]);
    assert!(update.link.is_none() && update.facts.is_none() && update.removed.is_empty());
    assert_eq!(fake.calls(), []);

    // One who comes later begins with all of it.
    let late = shared.follow();
    assert_eq!((late.snapshot().rev, late.snapshot().units.len()), (2, 2));
}

#[tokio::test(start_paused = true)]
async fn a_slow_follower_gets_one_update() {
    let fake = Fake::new();
    let shared = fake.start();
    let mut follower = shared.follow();
    next(&mut follower).await;
    for active in [Active::Deactivating, Active::Failed] {
        fake.say("a.service", active, "x");
        pass(1).await;
    }
    fake.say("b.service", Active::Active, "running");
    pass(1).await;
    let update = next(&mut follower).await;
    assert_eq!((update.since, update.rev), (1, 4));
    let expected = [
        ("a.container", Some(Active::Failed)),
        ("b.container", Some(Active::Active)),
    ];
    assert_eq!(changed(&update), expected);

    // There and back: nothing to tell, and the numbers still fit together.
    fake.say("b.service", Active::Failed, "failed");
    pass(1).await;
    fake.say("b.service", Active::Active, "running");
    pass(1).await;
    let nothing = tokio::time::timeout(Duration::from_secs(5), follower.next()).await;
    assert!(nothing.is_err());
    fake.say("a.service", Active::Active, "running");
    let update = next(&mut follower).await;
    assert_eq!((update.since, update.rev), (4, 7));
}

#[tokio::test(start_paused = true)]
async fn files_are_read_only_when_they_changed() {
    let fake = Fake::new();
    let shared = fake.start();
    let mut follower = shared.follow();
    next(&mut follower).await;
    fake.calls();

    // Systemd read its units again, for another reason.
    let failed = state(Active::Failed, "failed");
    fake.world().states.insert(service("a.service"), failed);
    fake.send(Ok(Event::Systemd(Change::Reloaded)));
    let update = next(&mut follower).await;
    assert_eq!(changed(&update), [("a.container", Some(Active::Failed))]);
    assert_eq!(fake.calls(), [("stamp", 0), ("states", 0)]);

    // And now because of a new file. The service of the old one is gone.
    fake.world().files = vec![("b.container", "2"), ("c.container", "1")];
    fake.send(Ok(Event::Systemd(Change::Reloaded)));
    let update = next(&mut follower).await;
    let expected = [
        ("b.container", Some(Active::Inactive)),
        ("c.container", None),
    ];
    assert_eq!(changed(&update), expected);
    assert_eq!(update.removed.len(), 1);
    assert_eq!(fake.calls(), [("stamp", 0), ("tree", 0), ("states", 0)]);

    fake.send(Ok(Event::Files));
    pass(1).await;
    assert_eq!(fake.calls(), [("stamp", 0)]);
}

#[tokio::test(start_paused = true)]
async fn files_are_looked_at_more_often_when_followed() {
    let fake = Fake::new();
    let shared = fake.start();
    pass(601).await;
    let expected = [
        ("connect", 0),
        ("states", 0),
        ("stamp", 300),
        ("stamp", 600),
    ];
    assert_eq!(fake.calls(), expected);

    // The last look is long enough ago to look at once.
    pass(100).await;
    let follower = shared.follow();
    pass(25).await;
    assert_eq!(
        fake.calls(),
        [("stamp", 701), ("stamp", 711), ("stamp", 721)]
    );

    // Each further one doesn't cause another look.
    let more = [shared.follow(), shared.follow()];
    pass(1).await;
    assert_eq!(fake.calls(), []);

    drop((follower, more));
    pass(100).await;
    // One was still due.
    assert_eq!(fake.calls(), [("stamp", 731)]);
}

#[tokio::test(start_paused = true)]
async fn a_lost_machine_stays_as_it_was_and_comes_back() {
    let fake = Fake::new();
    let shared = fake.start();
    let mut follower = shared.follow();
    next(&mut follower).await;
    fake.calls();

    fake.cut(unreachable);
    let update = next(&mut follower).await;
    let Some(LinkState::Offline { since, why }) = &update.link else {
        panic!("{update:?}");
    };
    assert!(why.to_string().contains("no route"));
    assert!(update.units.is_empty() && update.removed.is_empty());
    assert_eq!(follower.snapshot().units.len(), 2);

    // It keeps trying, and that is no news.
    pass(60).await;
    let tries: Vec<u64> = fake.calls().iter().map(|(_, when)| *when).collect();
    assert_eq!(tries, [2, 6, 14, 29, 44, 59]);
    assert_eq!(shared.snapshot.borrow().rev, 2);

    // Another reason is, but it has been away since the same moment.
    fake.world().down = Some(refused);
    let update = next(&mut follower).await;
    let Some(LinkState::Offline { since: still, why }) = &update.link else {
        panic!("{update:?}");
    };
    assert_eq!(still, since);
    assert!(why.to_string().contains("publickey"));

    // Whatever happened meanwhile was never reported.
    fake.world().down = None;
    fake.world().files.remove(1);
    let failed = state(Active::Failed, "failed");
    fake.world().states.insert(service("a.service"), failed);
    let update = next(&mut follower).await;
    assert_eq!(update.link, Some(LinkState::Online));
    assert_eq!(changed(&update), [("a.container", Some(Active::Failed))]);
    assert_eq!(update.removed.len(), 1);

    // The next loss starts from the short wait again.
    fake.calls();
    fake.cut(unreachable);
    let lost = Instant::now();
    fake.world().started = lost;
    pass(3).await;
    assert_eq!(fake.calls(), [("connect", 2)]);
}

#[tokio::test(start_paused = true)]
async fn a_refused_login_is_not_hammered() {
    let fake = Fake::new();
    fake.world().down = Some(refused);
    let shared = fake.start();
    let mut followers = Vec::new();
    // Someone keeps opening the page.
    for _ in 0..600 {
        followers.push(shared.follow());
        pass(1).await;
    }
    let tries: Vec<u64> = fake.calls().iter().map(|(_, when)| *when).collect();
    assert_eq!(tries, [0, 60, 180, 420]);

    // The user has solved it.
    fake.world().down = None;
    shared.retry().await;
    assert!(shared.snapshot.borrow().link.is_online());
}

#[tokio::test(start_paused = true)]
async fn what_only_a_person_can_solve_waits_for_one() {
    for (why, when_opened) in [(missing as fn() -> Error, 1), (unknown_key, 0)] {
        let fake = Fake::new();
        fake.world().down = Some(why);
        let shared = fake.start();
        pass(24 * 60 * 60).await;
        assert_eq!(fake.calls(), [("connect", 0)]);

        // Opening the page is one more reason to try, unless it's about a key.
        let _follower = shared.follow();
        pass(60 * 60).await;
        assert_eq!(fake.calls().len(), when_opened);

        // Not solved yet. It says so by returning, as nothing has changed.
        let rev = shared.snapshot.borrow().rev;
        shared.retry().await;
        assert_eq!(fake.calls().len(), 1);
        assert_eq!(shared.snapshot.borrow().rev, rev);

        fake.world().down = None;
        shared.retry().await;
        assert!(shared.snapshot.borrow().link.is_online());
    }
}

#[tokio::test(start_paused = true)]
async fn supplies_come_by_themselves() {
    let fake = Fake::new();
    fake.world().podman.0 = Duration::from_secs(30);
    let uses = "[Container]\nImage=x:${TAG}\n";
    fake.world().files = vec![("a.container", uses), ("b.container", "1")];
    fake.world().environment = BTreeMap::from([("TAG".to_string(), "1".to_string())]);
    let shared = fake.start();
    let mut follower = shared.follow();
    // A slow podman keeps nothing else waiting.
    let first = next(&mut follower).await;
    assert!(first.link.is_some() && first.supplies.is_none());
    fake.say("b.service", Active::Active, "running");
    assert_eq!(next(&mut follower).await.units.len(), 1);
    let value = |update: Update| {
        let supplies = update.supplies.unwrap();
        let value = |v: &crate::supplies::Variable| v.value.clone();
        (
            supplies.variables.first().and_then(value),
            supplies.problem.clone(),
        )
    };
    let one = Some("1".to_string());
    assert_eq!(value(next(&mut follower).await), (one.clone(), None));
    fake.world().podman.0 = Duration::ZERO;

    // Which ones count depends on the quadlets, too.
    fake.world().files = vec![("a.container", "2"), ("b.container", "1")];
    fake.send(Ok(Event::Files));
    assert_eq!(value(next(&mut follower).await), (None, None));
    fake.world().files = vec![("a.container", uses), ("b.container", "1")];
    fake.send(Ok(Event::Files));
    assert_eq!(value(next(&mut follower).await), (one.clone(), None));

    // What was known stays when podman fails, and so does the connection.
    fake.world().podman.1 = false;
    let (still, problem) = value(next(&mut follower).await);
    assert!(still == one && problem.unwrap().contains("no route"));
    assert!(follower.snapshot().link.is_online());
    fake.world().podman.1 = true;
    fake.world().environment.clear();
    assert_eq!(value(next(&mut follower).await), (None, None));
}

#[tokio::test(start_paused = true)]
async fn images_say_who_answers() {
    let fake = Fake::new();
    fake.world().podman.0 = Duration::ZERO;
    let pod = ("p.pod", "[Pod]\nPublishPort=${PORT}:80\n");
    fake.world().environment = BTreeMap::from([("PORT".to_string(), "8080".to_string())]);
    fake.world().files = vec![pod];
    let shared = fake.start();
    let mut follower = shared.follow();
    let ports = |s: &Snapshot, name| {
        let live = s.units.get(&FileName::parse(name).unwrap());
        live.map_or(0, |live| live.ports.len())
    };
    while ports(follower.snapshot(), "p.pod") == 0 {
        next(&mut follower).await;
    }
    let member = "[Container]\nPod=p.pod\nImage=x/web:1\n";
    fake.world().files = vec![pod, ("web.container", member)];
    fake.send(Ok(Event::Files));
    while ports(follower.snapshot(), "web.container") == 0 {
        next(&mut follower).await;
    }
}

#[tokio::test(start_paused = true)]
async fn following_ends_with_the_machine() {
    let fake = Fake::new();
    let shared = fake.start();
    let mut follower = shared.follow();
    next(&mut follower).await;
    // Someone else still has it.
    shared.stopped.send_replace(true);
    let end = tokio::time::timeout(Duration::from_secs(1), follower.next());
    assert!(end.await.unwrap().is_none());
}

#[tokio::test(start_paused = true)]
async fn a_connected_machine_can_be_looked_at_again() {
    let fake = Fake::new();
    let shared = fake.start();
    let mut follower = shared.follow();
    next(&mut follower).await;
    fake.calls();

    fake.world().linger = false;
    shared.retry().await;
    assert_eq!(fake.calls(), [("facts", 0)]);
    let update = next(&mut follower).await;
    assert!(!update.facts.unwrap().linger);
    assert!(update.units.is_empty() && update.link.is_none());

    // Nothing new is no news.
    let rev = shared.snapshot.borrow().rev;
    shared.retry().await;
    assert_eq!(shared.snapshot.borrow().rev, rev);
}

#[tokio::test(start_paused = true)]
async fn looking_at_an_unreachable_machine_tries_it_now() {
    let fake = Fake::new();
    fake.world().down = Some(unreachable);
    let shared = fake.start();
    pass(50).await;
    fake.world().down = None;
    assert!(!shared.snapshot.borrow().link.is_online());
    let mut follower = shared.follow();
    let asked = Instant::now();
    assert_eq!(next(&mut follower).await.link, Some(LinkState::Online));
    assert!(asked.elapsed() < Duration::from_secs(1));
}
