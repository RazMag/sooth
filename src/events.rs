//! The event types pushed onto the app-wide broadcast channel that drives
//! live updates in the web UI (via Server-Sent Events). Kept independent of
//! both `systemd` and `web` so neither has to depend on the other just to
//! describe "something changed".

use crate::systemd::UnitStatus;

#[derive(Debug, Clone)]
pub enum DashboardEvent {
    /// A unit's live systemd status changed, keyed by systemd service name
    /// (e.g. `myapp.service`).
    Status { service: String, status: UnitStatus },
    /// The set of quadlet files on disk changed -- created, edited, or
    /// deleted, whether through the app or externally.
    UnitsChanged,
    /// A git-sync's status changed (cloning, checking, synced, errored) or
    /// the set of configured syncs changed (added/removed). Separate from
    /// `UnitsChanged`: a sync's own writes into the quadlet tree already
    /// drive that event through the ordinary fs-watch path (see
    /// `quadlet::gitsync`), this one is just for the Git Sync page's own
    /// status table.
    GitSyncChanged,
    /// Sooth's self-update status changed (checking, update available,
    /// applying, errored) or its settings changed -- see
    /// `crate::selfupdate`. Drives the Settings page's Updates card.
    SelfUpdateChanged,
    /// The pinned-image tag check (`crate::imagetags`) started or finished
    /// a pass, or its settings changed. Drives the list rows' "newer tag"
    /// badge and the Settings card.
    ImageTagsChanged,
    /// The Activity feed (`crate::activity`) gained an entry.
    ActivityChanged,
    /// A paired machine came online or dropped off, or the list of machines
    /// changed (`crate::fleet`). Drives the sidebar's machine dots.
    MachinesChanged,
    /// Something changed on the paired machine `id`, as its agent reported
    /// it (`crate::fleet::relay`).
    Machine { id: String, change: MachineChange },
}

/// What an agent reports on its event stream (`GET /api/v1/events`) -- the
/// two [`DashboardEvent`]s that are about its units -- plus the hub's own
/// note that the stream (re)opened.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum MachineChange {
    /// [`DashboardEvent::Status`] there.
    Status { service: String, status: UnitStatus },
    /// [`DashboardEvent::UnitsChanged`] there.
    UnitsChanged,
    /// This hub's stream from it opened, or reopened after a drop: what
    /// changed while it was closed is unknown. Never sent by an agent.
    #[serde(skip)]
    Connected,
}

impl MachineChange {
    /// The change, if `event` is one an agent reports.
    pub fn from_event(event: DashboardEvent) -> Option<Self> {
        match event {
            DashboardEvent::Status { service, status } => Some(Self::Status { service, status }),
            DashboardEvent::UnitsChanged => Some(Self::UnitsChanged),
            _ => None,
        }
    }
}

pub type EventSender = tokio::sync::broadcast::Sender<DashboardEvent>;
