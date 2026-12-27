//! For unit tests.

use std::collections::BTreeMap;
use std::sync::Arc;

use host::files::FilePath;
use host::model::{Folder, Image, LinkState, LiveUnit, Snapshot, with_drop_ins};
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
        let applying: Vec<_> = applying.into_iter().filter_map(FilePath::parse).collect();
        let live = LiveUnit {
            service: unit.service(),
            whole: Arc::new(with_drop_ins(&unit, &applying, &drop_ins)),
            unit: Arc::new(unit),
            drop_ins: applying,
            state: None,
            ports: Vec::new(),
            on_host_network: false,
            image: None,
            volumes: Vec::new(),
        };
        (live.unit.name.clone(), Arc::new(live))
    });
    let mut live: BTreeMap<_, _> = live.collect();
    let all: Vec<Unit> = live
        .values()
        .map(|one: &Arc<LiveUnit>| Unit::clone(&one.whole))
        .collect();
    for (one, unit) in live.values_mut().zip(&all) {
        Arc::make_mut(one).image = Image::of(unit, &all);
    }
    let mut folders: Vec<_> = files
        .iter()
        .map(|(f, ..)| FolderPath::parse(f).unwrap())
        .filter(|f| !f.is_root())
        .collect();
    folders.dedup();
    let mut snapshot = Snapshot::new();
    snapshot.link = LinkState::Online;
    snapshot.units = live;
    snapshot.folder = Arc::new(Folder {
        folders,
        drop_ins: drop_ins.clone(),
        ..Folder::default()
    });
    snapshot
}
