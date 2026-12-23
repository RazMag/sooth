//! What happens when an SSH connection ends. Apart from `machine.rs` because
//! it cuts the connection all tests of a program share.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use host::systemd::Systemd;
use host::{Cmd, SshHost, Transport};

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
    machine.close().await;
}
