//! What happens when an SSH connection ends. Apart from `machine.rs` because
//! it cuts the connection all tests of a program share.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use host::files::Files;
use host::model::LinkState;
use host::systemd::Systemd;
use host::{Cmd, Error, Machine, SshHost, SshProblem, Transport};

#[tokio::test]
#[ignore = "needs a machine"]
async fn a_lost_connection_is_noticed() {
    let host = std::env::var("SOOTH_TEST_HOST").unwrap_or_default();
    let Some(host) = SshHost::parse(&host) else {
        return println!("skipped: SOOTH_TEST_HOST isn't set");
    };
    let machine = Transport::ssh(host).unwrap();
    machine.run(Cmd::program(&["true"])).await.unwrap();
    let systemd = Systemd::connect(&machine).await.unwrap();
    let mut changes = systemd.changes().await.unwrap();
    let mut logs = machine
        .stream(Cmd::script("test", "echo ready; exec sleep 60"))
        .await
        .unwrap();
    // Until then it could still be connecting, and would do so again.
    assert_eq!(logs.next().await.unwrap().as_deref(), Some("ready"));

    let soon = Duration::from_secs(5);
    machine.close().await;
    let error = tokio::time::timeout(soon, systemd.lost()).await.unwrap();
    println!("{error}");
    let end = tokio::time::timeout(soon, async { while changes.next().await.is_some() {} });
    end.await.unwrap();
    let error = tokio::time::timeout(soon, logs.next()).await.unwrap();
    println!("{}", error.unwrap_err());
    assert!(systemd.environment().await.is_err());

    // And the next call simply connects again.
    machine.run(Cmd::program(&["true"])).await.unwrap();

    // So does a machine that is followed, by itself. In the same test, because
    // this too cuts the connection for everyone.
    let live = Machine::start(Files::new(machine.clone()));
    let mut follower = live.follow();
    let wait = Duration::from_secs(60);
    let mut next = async || tokio::time::timeout(wait, follower.next()).await.unwrap();
    assert_eq!(next().await.unwrap().link, Some(LinkState::Online));
    let before = live.snapshot();
    machine.close().await;
    let link = loop {
        if let Some(link) = next().await.unwrap().link {
            break link;
        }
    };
    let LinkState::Offline { why, .. } = &link else {
        panic!("{link:?}");
    };
    println!("{why}");
    let unreachable = matches!(**why, Error::Ssh(SshProblem::Unreachable(_)));
    assert!(unreachable, "{why:?}");
    assert!(matches!(live.systemd(), Err(Error::Offline)));
    assert_eq!(live.snapshot().units.len(), before.units.len());
    while next().await.unwrap().link != Some(LinkState::Online) {}
    live.systemd().unwrap().environment().await.unwrap();
    live.stop().await;
    while next().await.is_some() {}

    more_than_it_can_hold(&machine).await;
}

/// A server allows about 10 sessions on one connection. Then `ssh` makes another
/// one, and says so, but that isn't what the program said. This comes last: a
/// slow server takes a while to end so many, and what starts meanwhile isn't on
/// the shared connection.
async fn more_than_it_can_hold(machine: &Transport) {
    machine.run(Cmd::program(&["true"])).await.unwrap();
    let mut busy = Vec::new();
    for _ in 0..11 {
        let cmd = Cmd::script("test", "echo ready; exec sleep 60");
        let mut one = machine.stream(cmd).await.unwrap();
        assert_eq!(one.next().await.unwrap().as_deref(), Some("ready"));
        busy.push(one);
    }
    let fail = Cmd::script("test", "echo no >&2; exit 7");
    let error = machine.run(fail).await.unwrap_err();
    assert!(
        matches!(&error, Error::Failed { code: 7, message, .. } if message == "no"),
        "{error:?}"
    );
    // The next tests get a new one.
    drop(busy);
    machine.close().await;
}
