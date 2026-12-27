//! For unit tests.

use std::collections::BTreeMap;
use std::sync::Arc;

use host::files::FilePath;
use host::model::{Folder, LinkState, LiveUnit, Snapshot};
use quadlet::{FileName, FolderPath, QuadletFile, Unit, dropins};

/// A machine with these files, each with its folder and text. Drop-ins have
/// theirs in the name: `web.container.d/a.conf`.
pub(crate) fn snapshot(files: &[(&str, &str, &str)]) -> Snapshot {
    let is_drop_in = |name: &str| name.ends_with(".conf");
    let drop_ins: BTreeMap<_, _> = files
        .iter()
        .filter(|(_, name, _)| is_drop_in(name))
        .map(|(folder, name, text)| {
            let path = format!("{folder}/{name}");
            let path = FilePath::parse(path.trim_start_matches('/')).unwrap();
            (path, text.to_string())
        })
        .collect();
    let units = files.iter().filter(|(_, name, _)| !is_drop_in(name));
    let live = units.map(|(folder, name, text)| {
        let unit = Unit {
            name: FileName::parse(name).unwrap(),
            folder: FolderPath::parse(folder).unwrap(),
            file: QuadletFile::parse(text),
        };
        let applying = dropins::applying(&unit.name, drop_ins.keys().map(FilePath::as_str));
        let applying = applying.into_iter().filter_map(FilePath::parse).collect();
        let live = LiveUnit {
            service: unit.service(),
            whole: Arc::new(unit.clone()),
            unit: Arc::new(unit),
            drop_ins: applying,
            state: None,
            ports: Vec::new(),
            on_host_network: false,
        };
        (live.unit.name.clone(), Arc::new(live))
    });
    let mut folders: Vec<_> = files
        .iter()
        .map(|(f, ..)| FolderPath::parse(f).unwrap())
        .filter(|f| !f.is_root())
        .collect();
    folders.dedup();
    let mut snapshot = Snapshot::new();
    snapshot.link = LinkState::Online;
    snapshot.units = live.collect();
    snapshot.folder = Arc::new(Folder {
        folders,
        drop_ins: drop_ins.clone(),
        ..Folder::default()
    });
    snapshot
}
