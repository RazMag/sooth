//! What sooth 1 has left that nothing goes by any more: which ports containers answer
//! on, and which folders it brought up to date from git. None of it is changed here.
//! `docs/upgrading-to-v2.md` says what to do about it.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use figment::Figment;
use figment::providers::{Format, Toml};
use host::files::FilePath;
use host::model::Snapshot;
use quadlet::FileName;
use quadlet::ports::Port;
use serde::Deserialize;

use crate::App;
use crate::MachineId;
use crate::error::ApiError;
use crate::types::{ErrorCode, FromV1, OldPort, OldSync};

/// In the quadlet folder, by the name of the quadlet.
const NOTES: &str = ".sooth/port-notes.toml";

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Notes {
    /// Ports of its pod that this container answers on.
    serves: Vec<String>,
    /// Ports it listens on, sharing the machine's network.
    host: Vec<String>,
}

/// In sooth's own `config.toml`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Old {
    git_syncs: Vec<GitSync>,
}

#[derive(Debug, Deserialize)]
struct GitSync {
    group: String,
    remote: String,
    branch: Option<String>,
}

/// `GET /api/machines/{machine}/v1`: read from the machine each time, because it's
/// about files that sooth doesn't follow.
pub(crate) async fn read(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
) -> Result<Json<FromV1>, ApiError> {
    let machine = app.machines.find(&id)?;
    let unreadable = |file: &str, why: String| {
        ApiError::new(ErrorCode::Internal, format!("can't read {file}: {why}"))
    };
    let place = FilePath::parse(NOTES)
        .ok_or_else(|| ApiError::new(ErrorCode::Internal, "that isn't a path"))?;
    let notes = machine.files()?.read(&place).await?.unwrap_or_default();
    let notes = parse(&notes).map_err(|e| unreadable(NOTES, e))?;
    // Sooth 1 knew only the machine it ran on.
    let syncs = if id == MachineId::local().as_str() {
        let config = app.settings.config();
        let text = match tokio::fs::read_to_string(config).await {
            Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
            read => read.map_err(|e| unreadable(config, e.to_string()))?,
        };
        let old: Old = parse(&text).map_err(|e| unreadable(config, e))?;
        old.git_syncs
    } else {
        Vec::new()
    };
    let snapshot = machine.snapshot();
    Ok(Json(FromV1 {
        ports: ports(&snapshot, &notes),
        syncs: not_set_up(&snapshot, syncs),
    }))
}

fn parse<T: for<'a> Deserialize<'a>>(text: &str) -> Result<T, String> {
    let read = Figment::from(Toml::string(text)).extract();
    read.map_err(|e| e.to_string())
}

/// Those that sooth doesn't know from anywhere else.
fn ports(snapshot: &Snapshot, notes: &BTreeMap<String, Notes>) -> Vec<OldPort> {
    let mut left = Vec::new();
    for (name, notes) in notes {
        let file = FileName::parse(name).ok();
        let Some(live) = file.and_then(|file| snapshot.units.get(&file)) else {
            continue;
        };
        let known = |port: Port| {
            let mut ports = live.ports.iter();
            ports.any(|known| known.mapping.container.overlaps(port))
        };
        // Sooth 1 showed it only while the pod opened it.
        let pod = live
            .whole
            .get("Pod")
            .and_then(|pod| FileName::parse(pod).ok());
        let pod = pod.and_then(|pod| snapshot.units.get(&pod));
        let is_open = |port: Port| {
            pod.is_some_and(|pod| {
                let mut ports = pod.ports.iter();
                ports.any(|open| open.mapping.container.overlaps(port))
            })
        };
        let serves = notes.serves.iter().filter_map(|port| Port::parse(port));
        let host = notes.host.iter().filter_map(|port| Port::parse(port));
        let serves = serves.filter(|port| is_open(*port));
        let host = host.filter(|_| live.on_host_network);
        left.extend(
            serves
                .chain(host)
                .filter(|port| !known(*port))
                .map(|port| OldPort {
                    file: name.clone(),
                    port: port.to_string(),
                }),
        );
    }
    left
}

fn not_set_up(snapshot: &Snapshot, syncs: Vec<GitSync>) -> Vec<OldSync> {
    let is_there = |group: &str| {
        let mut folders = snapshot.syncs().map(|(_, folder)| folder);
        folders.any(|folder| folder.as_str() == group)
    };
    let left = syncs.into_iter().filter(|sync| !is_there(&sync.group));
    let left = left.map(|sync| OldSync {
        folder: sync.group,
        remote: sync.remote,
        branch: sync.branch,
    });
    left.collect()
}

#[cfg(test)]
mod tests {
    use host::model::LiveUnit;
    use quadlet::Unit;
    use quadlet::ports::{Known, by_unit};

    use super::*;
    use crate::testing::snapshot;

    /// [`snapshot`] doesn't work out ports.
    fn machine(files: &[(&str, &str, &str)]) -> Snapshot {
        let mut machine = snapshot(files);
        let live = machine.units.values();
        let all: Vec<_> = live.map(|live| Unit::clone(&live.whole)).collect();
        let none = BTreeMap::new();
        let exposed = BTreeMap::new();
        let known = Known {
            variables: &none,
            exposed: &exposed,
        };
        let mut ports = by_unit(&all, known);
        for (name, live) in &mut machine.units {
            let on_host_network = quadlet::ports::on_host_network(&live.whole, &all);
            *live = Arc::new(LiveUnit {
                ports: ports.remove(name).unwrap_or_default(),
                on_host_network,
                ..LiveUnit::clone(live)
            });
        }
        machine
    }

    const NOTED: &str = r#"
        # Managed by sooth: pod port assignments and host-network ports
        ["web.container"]
        serves = ["80/tcp", "9000/tcp"]
        ["dns.container"]
        host = ["53/udp", "8000-8010/tcp"]
        ["gone.container"]
        host = ["1/tcp"]
    "#;

    fn left(files: &[(&str, &str, &str)]) -> Vec<String> {
        let found = ports(&machine(files), &parse(NOTED).unwrap());
        let found = found.into_iter();
        found.map(|p| format!("{} {}", p.file, p.port)).collect()
    }

    #[test]
    fn ports_that_no_quadlet_names() {
        let pod = ("", "app.pod", "[Pod]\nPublishPort=8080:80\n");
        let web = ("", "web.container", "[Container]\nPod=app.pod\n");
        let dns = ("", "dns.container", "[Container]\nNetwork=host\n");
        // Nothing opens 9000 any more.
        let all = [
            "dns.container 53/udp",
            "dns.container 8000-8010/tcp",
            "web.container 80/tcp",
        ];
        assert_eq!(left(&[pod, web, dns]), all);

        let web = (
            "",
            "web.container",
            "[Container]\nPod=app.pod\nExposeHostPort=80\n",
        );
        let dns = (
            "",
            "dns.container",
            "[Container]\nNetwork=host\nExposeHostPort=53/udp\n",
        );
        assert_eq!(left(&[pod, web, dns]), ["dns.container 8000-8010/tcp"]);
        let dns = ("", "dns.container", "[Container]\nPublishPort=53:53/udp\n");
        assert!(left(&[pod, web, dns]).is_empty());
    }

    #[test]
    fn folders_that_no_sync_brings_up_to_date() {
        let old: Old = parse(
            "bind_addr = \"127.0.0.1:1\"\n\
             [[git_syncs]]\ngroup = \"media\"\nremote = \"git@a:b.git\"\nbranch = \"main\"\npoll_interval_secs = 60\n\
             [[git_syncs]]\ngroup = \"infra/db\"\nremote = \"https://a/b.git\"\n",
        )
        .unwrap();
        let sync = "[Container]\nEnvironment=SYNC_REMOTE=x\nEnvironment=SYNC_FOLDER=media\n";
        let machine = machine(&[("sooth", "media-sync.container", sync)]);
        let left = not_set_up(&machine, old.git_syncs);
        let left: Vec<_> = left.iter().map(|sync| &*sync.folder).collect();
        assert_eq!(left, ["infra/db"]);
    }

    #[test]
    fn a_config_without_any() {
        for text in ["", "bind_addr = \"127.0.0.1:1\"\n"] {
            assert!(parse::<Old>(text).unwrap().git_syncs.is_empty());
        }
        assert!(parse::<Old>("git_syncs = 1").is_err());
        assert!(parse::<BTreeMap<String, Notes>>("").unwrap().is_empty());
    }
}
