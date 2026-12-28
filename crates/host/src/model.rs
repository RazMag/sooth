//! What is known about a machine, and how it differs from what was known
//! before. No I/O: [`Machine`](crate::Machine) keeps it up to date.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::SystemTime;

use quadlet::image::{image_line, image_name};
use quadlet::ports::{self, Known, UnitPort};
use quadlet::{FileName, FolderPath, QuadletFile, ServiceName, Unit, UnitKind, dropins, refs};

use crate::Error;
use crate::facts::Facts;
use crate::files::{FilePath, Tree};
use crate::supplies::{Reading, Supplies};
use crate::systemd::{Active, UnitState};

#[derive(Debug, Clone)]
pub enum LinkState {
    /// Not reached yet, and not failed either.
    Connecting,
    Online,
    /// Everything else in the snapshot is as it was last seen.
    Offline {
        /// Since when, however often it was tried again.
        since: SystemTime,
        /// Why the last attempt failed.
        why: Arc<Error>,
    },
}

impl LinkState {
    pub fn is_online(&self) -> bool {
        matches!(self, Self::Online)
    }
}

impl PartialEq for LinkState {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Connecting, Self::Connecting) | (Self::Online, Self::Online) => true,
            (Self::Offline { since: a, why: x }, Self::Offline { since: b, why: y }) => {
                a == b && (Arc::ptr_eq(x, y) || x.to_string() == y.to_string())
            }
            _ => false,
        }
    }
}

/// A quadlet and what systemd says about its service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveUnit {
    /// The file, as it is.
    pub unit: Arc<Unit>,
    /// The same with its drop-ins, which can change anything about it. This is
    /// what podman goes by.
    pub whole: Arc<Unit>,
    /// In the order they are added.
    pub drop_ins: Vec<FilePath>,
    pub service: ServiceName,
    /// `None` if systemd can't say: a template, or a name it doesn't allow.
    pub state: Option<UnitState>,
    /// Where it can be reached. This can change with another quadlet, and with
    /// the images and variables of the machine.
    pub ports: Vec<UnitPort>,
    /// Whether it shares the machine's network, by itself or through its pod.
    pub on_host_network: bool,
    /// What a container runs. `None` for anything else.
    pub image: Option<Image>,
    /// The volumes it uses, as podman calls them. For a `.volume` the one it makes.
    pub volumes: Vec<String>,
}

/// The image a container runs, which another quadlet can decide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    /// As podman knows it.
    pub name: String,
    /// The quadlet to change for another tag: the container's own, or its `.image`.
    /// `None` if there is no such line, as for what is built on the machine.
    pub from: Option<FileName>,
}

impl Image {
    pub fn of(container: &Unit, all: &[Unit]) -> Option<Self> {
        if container.kind() != UnitKind::Container {
            return None;
        }
        Some(Self {
            name: image_name(container, all)?.to_string(),
            from: image_line(container, all)
                .ok()
                .map(|line| line.unit.name.clone()),
        })
    }
}

/// What is in the quadlet folder besides the quadlets.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folder {
    pub folders: Vec<FolderPath>,
    /// Those with nothing in them at all.
    pub empty: Vec<FolderPath>,
    pub drop_ins: BTreeMap<FilePath, String>,
    /// Quadlets and drop-ins that aren't text.
    pub not_text: Vec<FilePath>,
    /// Quadlets podman ignores because another folder has one of that name.
    pub ignored: Vec<FilePath>,
}

/// All that is known about a machine at one moment. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Snapshot {
    /// Higher for each change. Starts again when sooth does.
    pub rev: u64,
    pub link: LinkState,
    /// `None` until the machine was reached once.
    pub facts: Option<Arc<Facts>>,
    pub units: BTreeMap<FileName, Arc<LiveUnit>>,
    pub folder: Arc<Folder>,
    /// `None` until they were read once, which can take longer than the rest.
    pub supplies: Option<Arc<Supplies>>,
    /// What `supplies` come from.
    pub(crate) reading: Option<Arc<Reading>>,
}

/// The difference between two snapshots. What is `None` or missing is as it
/// was.
#[derive(Debug, Clone, PartialEq)]
pub struct Update {
    /// The [`Snapshot::rev`] this has to be added to.
    pub since: u64,
    /// The one that results.
    pub rev: u64,
    pub link: Option<LinkState>,
    pub facts: Option<Arc<Facts>>,
    /// New ones and changed ones.
    pub units: Vec<Arc<LiveUnit>>,
    pub removed: Vec<FileName>,
    pub folder: Option<Arc<Folder>>,
    pub supplies: Option<Arc<Supplies>>,
}

impl Update {
    pub fn is_empty(&self) -> bool {
        self.link.is_none()
            && self.facts.is_none()
            && self.units.is_empty()
            && self.removed.is_empty()
            && self.folder.is_none()
            && self.supplies.is_none()
    }
}

impl Default for Snapshot {
    fn default() -> Self {
        Self::new()
    }
}

impl Snapshot {
    /// Of a machine nothing is known about yet.
    pub fn new() -> Self {
        Self {
            rev: 0,
            link: LinkState::Connecting,
            facts: None,
            units: BTreeMap::new(),
            folder: Arc::default(),
            supplies: None,
            reading: None,
        }
    }

    pub fn changes_since(&self, old: &Self) -> Update {
        // Most of it is shared with the old one, which makes this quick.
        fn same<T: PartialEq>(a: &Arc<T>, b: &Arc<T>) -> bool {
            Arc::ptr_eq(a, b) || a == b
        }
        let changed = |(name, unit): &(&FileName, &Arc<LiveUnit>)| {
            old.units
                .get(*name)
                .is_none_or(|before| !same(before, unit))
        };
        fn new<T: PartialEq>(now: &Option<Arc<T>>, old: &Option<Arc<T>>) -> Option<Arc<T>> {
            let is_old = |now: &Arc<T>| old.as_ref().is_some_and(|old| same(now, old));
            now.clone().filter(|now| !is_old(now))
        }
        Update {
            since: old.rev,
            rev: self.rev,
            link: (self.link != old.link).then(|| self.link.clone()),
            facts: new(&self.facts, &old.facts),
            supplies: new(&self.supplies, &old.supplies),
            units: self
                .units
                .iter()
                .filter(changed)
                .map(|(_, unit)| unit.clone())
                .collect(),
            removed: old
                .units
                .keys()
                .filter(|name| !self.units.contains_key(*name))
                .cloned()
                .collect(),
            folder: (!same(&self.folder, &old.folder)).then(|| self.folder.clone()),
        }
    }

    /// The services of all quadlets, each once.
    pub(crate) fn services(&self) -> Vec<ServiceName> {
        let all: BTreeSet<_> = self.units.values().map(|u| &u.service).collect();
        all.into_iter().cloned().collect()
    }

    /// Takes over what was read from the disk. States stay with their service
    /// until [`set_states`](Self::set_states) brings the new ones.
    pub(crate) fn set_tree(&mut self, tree: Tree) {
        let states: BTreeMap<ServiceName, UnitState> = self
            .units
            .values()
            .filter_map(|u| Some((u.service.clone(), u.state.clone()?)))
            .collect();
        // They come in the order podman reads them, and the first counts.
        let (units, ignored) = first_of_each_name(tree.units);
        let applying: Vec<_> = units
            .iter()
            .map(|unit| applying(unit, &tree.drop_ins))
            .collect();
        let whole: Vec<_> = units
            .iter()
            .zip(&applying)
            .map(|(unit, drop_ins)| with_drop_ins(unit, drop_ins, &tree.drop_ins))
            .collect();
        self.units.clear();
        let all = units.into_iter().zip(whole).zip(applying);
        for ((unit, whole), drop_ins) in all {
            let service = whole.service();
            let live = LiveUnit {
                state: states.get(&service).cloned(),
                service,
                unit: Arc::new(unit),
                whole: Arc::new(whole),
                drop_ins,
                ports: Vec::new(),
                on_host_network: false,
                image: None,
                volumes: Vec::new(),
            };
            self.units.insert(live.unit.name.clone(), Arc::new(live));
        }
        self.relate();
        self.folder = Arc::new(Folder {
            folders: tree.folders,
            empty: tree.empty,
            drop_ins: tree.drop_ins,
            not_text: tree.not_text,
            ignored: ignored.iter().map(FilePath::of).collect(),
        });
    }

    /// Puts `next` in its place. It was made from this one a moment ago, and only
    /// the supplies can have changed meanwhile.
    pub(crate) fn take_over(&mut self, mut next: Self) {
        next.supply(self.reading.clone());
        next.rev = self.rev;
        *self = next;
    }

    /// Works out the supplies anew, from a new reading or new quadlets.
    pub(crate) fn supply(&mut self, reading: Option<Arc<Reading>>) {
        let units = self.units.values().map(|live| &*live.whole);
        let supplies = reading.as_ref().map(|reading| reading.supplies(units));
        self.supplies = supplies.map(Arc::new);
        self.reading = reading;
        self.relate();
    }

    /// Works out what a quadlet's others decide about it: who can be reached where,
    /// and which image it runs. Without a reading that is only what the files say.
    fn relate(&mut self) {
        let nothing = Reading::default();
        let reading = self.reading.as_deref().unwrap_or(&nothing);
        let known = Known {
            variables: &reading.environment,
            exposed: &reading.exposed,
        };
        let all = self.whole();
        let mut found = ports::by_unit(&all, known);
        for (live, unit) in self.units.values_mut().zip(&all) {
            let ports = found.remove(&unit.name).unwrap_or_default();
            let on_host_network = ports::on_host_network(unit, &all);
            let image = Image::of(unit, &all);
            let volumes = refs::volumes(unit, &all);
            if live.ports != ports
                || live.on_host_network != on_host_network
                || live.image != image
                || live.volumes != volumes
            {
                let live = Arc::make_mut(live);
                live.ports = ports;
                live.on_host_network = on_host_network;
                live.image = image;
                live.volumes = volumes;
            }
        }
    }

    /// The images to ask for their ports.
    pub(crate) fn images_to_ask(&self) -> BTreeSet<String> {
        let nothing = BTreeMap::new();
        let reading = self.reading.as_ref();
        ports::images_to_ask(&self.whole(), reading.map_or(&nothing, |r| &r.environment))
    }

    /// All quadlets with their drop-ins, in the order of `units`.
    fn whole(&self) -> Vec<Unit> {
        let all = self.units.values();
        all.map(|live| Unit::clone(&live.whole)).collect()
    }

    /// Takes over the states of all services.
    pub(crate) fn set_states(&mut self, states: &BTreeMap<ServiceName, UnitState>) {
        for live in self.units.values_mut() {
            let state = states.get(&live.service);
            if live.state.as_ref() != state {
                Arc::make_mut(live).state = state.cloned();
            }
        }
    }

    /// Takes over a change of one service. Most services on a machine have no
    /// quadlet and change nothing here.
    pub(crate) fn set_state(&mut self, service: &ServiceName, active: Active, sub: &str) {
        for live in self.units.values_mut() {
            if live.service != *service {
                continue;
            }
            Arc::make_mut(live).state = Some(UnitState {
                // Only a loaded unit can change its state.
                loaded: true,
                active,
                sub: sub.to_string(),
            });
        }
    }
}

fn first_of_each_name(units: Vec<Unit>) -> (Vec<Unit>, Vec<Unit>) {
    let mut names = BTreeSet::new();
    units
        .into_iter()
        .partition(|unit| names.insert(unit.name.clone()))
}

/// The quadlets podman goes by, with their drop-ins.
pub fn whole(tree: &Tree) -> Vec<Unit> {
    let (units, _) = first_of_each_name(tree.units.clone());
    units
        .iter()
        .map(|unit| with_drop_ins(unit, &applying(unit, &tree.drop_ins), &tree.drop_ins))
        .collect()
}

fn applying(unit: &Unit, all: &BTreeMap<FilePath, String>) -> Vec<FilePath> {
    let paths = dropins::applying(&unit.name, all.keys().map(FilePath::as_str));
    paths.into_iter().filter_map(FilePath::parse).collect()
}

/// The quadlet as podman reads it, with these drop-ins.
pub fn with_drop_ins(unit: &Unit, paths: &[FilePath], texts: &BTreeMap<FilePath, String>) -> Unit {
    let texts = paths.iter().filter_map(|path| texts.get(path));
    let files: Vec<_> = texts.map(|text| QuadletFile::parse(text)).collect();
    Unit {
        file: unit.file.with_drop_ins(&files),
        ..unit.clone()
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use crate::files::Stamp;
    use quadlet::QuadletFile;

    /// A tree with these files, in this order. The stamp is made from them.
    pub(crate) fn tree(files: &[(&str, &str)]) -> Tree {
        let units = files.iter().map(|(path, text)| {
            let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
            Unit {
                name: FileName::parse(name).unwrap(),
                folder: FolderPath::parse(folder).unwrap(),
                file: QuadletFile::parse(text),
            }
        });
        Tree {
            units: units.collect(),
            drop_ins: BTreeMap::new(),
            folders: Vec::new(),
            empty: Vec::new(),
            not_text: Vec::new(),
            stamp: Stamp(format!("{files:?}").into_bytes()),
        }
    }

    pub(crate) fn service(name: &str) -> ServiceName {
        ServiceName::parse(name).unwrap()
    }

    pub(crate) fn state(active: Active, sub: &str) -> UnitState {
        UnitState {
            loaded: true,
            active,
            sub: sub.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{service, state, tree};
    use super::*;

    fn names(update: &Update) -> Vec<&str> {
        update.units.iter().map(|u| u.unit.name.as_str()).collect()
    }

    #[test]
    fn an_update_has_only_what_changed() {
        let mut old = Snapshot::new();
        old.set_tree(tree(&[
            ("a.container", "x"),
            ("b.pod", ""),
            ("c.volume", ""),
        ]));
        assert!(old.changes_since(&old.clone()).is_empty());

        let mut new = old.clone();
        // Read again from the disk: equal, though not the same in memory.
        new.set_tree(tree(&[
            ("a.container", "x"),
            ("b.pod", ""),
            ("c.volume", ""),
        ]));
        assert!(new.changes_since(&old).is_empty());

        new.set_tree(tree(&[
            ("a.container", "y"),
            ("b.pod", ""),
            ("d.volume", ""),
        ]));
        let update = new.changes_since(&old);
        assert_eq!(names(&update), ["a.container", "d.volume"]);
        assert_eq!(update.removed, [FileName::parse("c.volume").unwrap()]);
        assert!(update.link.is_none() && update.folder.is_none());

        new.link = LinkState::Online;
        assert_eq!(new.changes_since(&old).link, Some(LinkState::Online));
    }

    #[test]
    fn a_change_of_a_pod_reaches_its_members() {
        let member = ("a.container", "[Container]\nPod=p.pod\nExposeHostPort=80\n");
        let mut old = Snapshot::new();
        old.set_tree(tree(&[member, ("p.pod", "[Pod]\n")]));
        let mut new = old.clone();
        new.set_tree(tree(&[member, ("p.pod", "[Pod]\nPublishPort=8080:80\n")]));
        assert_eq!(names(&new.changes_since(&old)), ["a.container", "p.pod"]);
    }

    #[test]
    fn drop_ins_change_what_a_unit_is() {
        let files = [("m/a.container", "[Container]\nImage=x\n"), ("b.pod", "")];
        let mut old = Snapshot::new();
        old.set_tree(tree(&files));
        let mut new = old.clone();
        let mut with = tree(&files);
        let path = FilePath::parse("m/a.container.d/x.conf").unwrap();
        let text = "[Container]\nServiceName=own\nPublishPort=80:80\n";
        with.drop_ins.insert(path.clone(), text.to_string());
        new.set_tree(with);
        // Who shows it has to hear of it.
        assert_eq!(names(&new.changes_since(&old)), ["a.container"]);
        let live = new.units.values().next().unwrap();
        assert_eq!(live.service, service("own.service"));
        assert_eq!(live.ports.len(), 1);
        assert_eq!(live.drop_ins, [path]);
        assert_eq!(live.unit.file.to_string(), files[0].1);
    }

    #[test]
    fn states_belong_to_services() {
        let mut s = Snapshot::new();
        s.set_tree(tree(&[
            ("a.container", "[Container]\nServiceName=own\n"),
            ("b.pod", ""),
        ]));
        assert_eq!(
            s.services(),
            [service("b-pod.service"), service("own.service")]
        );
        let running = state(Active::Active, "running");
        s.set_states(&BTreeMap::from([(service("own.service"), running.clone())]));
        let of = |s: &Snapshot, n: &str| s.units[&FileName::parse(n).unwrap()].state.clone();
        assert_eq!(of(&s, "a.container"), Some(running.clone()));
        assert_eq!(of(&s, "b.pod"), None);

        let before = s.clone();
        s.set_state(&service("dbus.service"), Active::Failed, "failed");
        assert!(s.changes_since(&before).is_empty());
        s.set_state(&service("own.service"), Active::Failed, "failed");
        assert_eq!(names(&s.changes_since(&before)), ["a.container"]);
        assert_eq!(of(&before, "a.container"), Some(running));

        // Another text, the same service.
        s.set_tree(tree(&[(
            "moved/c.container",
            "[Container]\nServiceName=own\n",
        )]));
        assert_eq!(of(&s, "c.container"), Some(state(Active::Failed, "failed")));
    }

    #[test]
    fn the_first_of_two_with_one_name_counts() {
        let mut s = Snapshot::new();
        s.set_tree(tree(&[("a/x.container", "1"), ("b/x.container", "2")]));
        assert_eq!(s.units.len(), 1);
        assert_eq!(s.units.values().next().unwrap().unit.folder.as_str(), "a");
        assert_eq!(
            s.folder.ignored,
            [FilePath::parse("b/x.container").unwrap()]
        );
    }
}
