//! The Services page: every machine's containers and pods in one table, a
//! header row per machine, narrowed to one with `?m=` (see [`Scope`]).
//! Another machine's units are drawn from what its agent answers now, or
//! what it last answered when it doesn't (see `fleet::Listing`).

use std::collections::HashMap;

use axum::extract::{Query, State};
use axum::response::IntoResponse;
use futures_util::future::join_all;
use maud::{Markup, html};
use tower_sessions::Session;

use crate::config::AppState;
use crate::containerhealth::ContainerHealth;
use crate::error::{AppError, FragmentError, PageError};
use crate::fleet::{Linked, Listing};
use crate::link::trust::Permission;
use crate::quadlet::ports::SplitPorts;
use crate::quadlet::refs::MissingRefs;
use crate::quadlet::{QuadletUnit, UnitKind, discovery};
use crate::systemd::UnitStatus;
use crate::web::core::{self, NewerTags};
use crate::web::handlers::compare::Drift;
use crate::web::handlers::list::resolve_list_view;
use crate::web::scope::{LOCAL, Scope};
use crate::web::templates::list::{
    LOCAL_REFRESH, ListContext, ListView, OnMachine, TableBody, list_rows,
};
use crate::web::templates::overview::MachineInfo;
use crate::web::templates::services::{
    HeaderState, MachineHeader, ServicesPage, Stats, machine_row,
};
use crate::web::templates::{self};

const KINDS: &[UnitKind] = templates::services::SPEC.kinds;

pub fn compute_stats(units: &[(QuadletUnit, UnitStatus)]) -> Stats {
    let running = units.iter().filter(|(_, s)| s.is_active()).count();
    let failed = units.iter().filter(|(_, s)| s.is_failed()).count();
    Stats {
        total: units.len(),
        running,
        failed,
    }
}

/// Every listed pod's published ports, split onto the members serving them.
async fn split_ports(
    units: &[(QuadletUnit, UnitStatus)],
    all: &[QuadletUnit],
) -> HashMap<String, SplitPorts> {
    let pods: Vec<&QuadletUnit> = units
        .iter()
        .map(|(u, _)| u)
        .filter(|u| u.kind == UnitKind::Pod)
        .collect();
    core::split_pod_ports(&pods, all).await
}

/// `?view=` (the layout switch) and `?m=` (which machine, see
/// [`Scope`]).
#[derive(serde::Deserialize)]
pub struct ServicesQuery {
    pub view: Option<String>,
    pub m: Option<String>,
}

/// One machine's share of the table.
enum Block {
    /// This hub's own units, with everything it knows about them locally.
    Local {
        units: Vec<(QuadletUnit, UnitStatus)>,
        all: Vec<QuadletUnit>,
        known: Vec<String>,
        synced: Vec<String>,
        missing: HashMap<String, MissingRefs>,
        tags: HashMap<String, NewerTags>,
        ports: HashMap<String, SplitPorts>,
        health: HashMap<String, ContainerHealth>,
    },
    Remote {
        linked: Linked,
        listing: Listing,
        /// See `Fleet::version_gap`.
        gap: Option<String>,
    },
}

/// The units in scope, a block per machine, fetched side by side.
async fn load_blocks(state: &AppState, scope: &Scope) -> Result<Vec<Block>, AppError> {
    let remotes = scope.remotes(&state.fleet);
    let remote = join_all(remotes.into_iter().map(|linked| async move {
        let listing = state.fleet.listing(&linked, KINDS).await;
        let gap = state.fleet.version_gap(&linked.entry.id);
        Block::Remote {
            linked,
            listing,
            gap,
        }
    }));
    let local = async {
        if !scope.includes_local() {
            return Ok::<_, AppError>(None);
        }
        let (units, all) = core::load_units_and_siblings(state, KINDS).await?;
        let missing = core::missing_refs(state, &units).await;
        let tags = core::newer_tags(state, &units, &all);
        let ports = split_ports(&units, &all).await;
        let health = crate::containerhealth::health_of(units.iter().map(|(u, _)| u)).await;
        Ok(Some(Block::Local {
            known: discovery::list_groups(&state.quadlet_dir),
            synced: state.git_sync.synced_groups(),
            units,
            all,
            missing,
            tags,
            ports,
            health,
        }))
    };
    let (local, remote) = tokio::join!(local, remote);
    Ok(local?.into_iter().chain(remote).collect())
}

/// The table's rows: a header row per machine when there's more than this
/// hub's own (or the one in scope is another machine), then its units.
fn render_rows(
    blocks: &[Block],
    csrf: &str,
    view: ListView,
    scope: &Scope,
    drift: &HashMap<String, Drift>,
) -> Markup {
    let headed = blocks.len() > 1 || blocks.iter().any(|b| matches!(b, Block::Remote { .. }));
    let spec = &templates::services::SPEC;
    let none_missing = HashMap::new();
    let none_tags = HashMap::new();
    let hub_name = MachineInfo::detect().hostname;
    let retry = scope.link("/services/rows");
    html! {
        @for block in blocks {
            @match block {
                Block::Local { units, all, known, synced, missing, tags, ports, health } => {
                    @if headed {
                        (machine_row(&MachineHeader {
                            id: LOCAL,
                            name: &hub_name,
                            local: true,
                            state: HeaderState::Live { count: listed(units) },
                            gap: None,
                        }, spec.width(), &retry))
                    }
                    (list_rows(spec, units, csrf, all, &ListContext {
                        known,
                        synced,
                        missing,
                        tags,
                        ports: Some(ports),
                        health: Some(health),
                        drift: Some(drift),
                        view,
                        on: None,
                    }))
                }
                Block::Remote { linked, listing, gap } => {
                    @let entry = &linked.entry;
                    @let state = match listing {
                        Listing::Live((units, _)) => HeaderState::Live { count: listed(units) },
                        Listing::Stale { listing: (units, _), as_of, reason } => HeaderState::Stale {
                            count: listed(units),
                            ago: ago_secs(*as_of),
                            reason,
                        },
                        Listing::Unreachable { reason } => HeaderState::Unreachable { reason },
                    };
                    (machine_row(&MachineHeader { id: &entry.id, name: &entry.name, local: false, state, gap: gap.as_deref() }, spec.width(), &retry))
                    @if let Some((units, all)) = listing.units() {
                        @let on = OnMachine {
                            id: &entry.id,
                            actions: listing.is_live() && entry.permission == Permission::Full && gap.is_none(),
                        };
                        (list_rows(spec, units, csrf, all, &ListContext {
                            known: &[],
                            synced: &[],
                            missing: &none_missing,
                            tags: &none_tags,
                            ports: None,
                            health: None,
                            drift: Some(drift),
                            view,
                            on: Some(&on),
                        }))
                    }
                }
            }
        }
    }
}

/// How many rows the Services table lists of `units` (pods loaded only to
/// head their members don't count -- here every pod is listed anyway).
fn listed(units: &[(QuadletUnit, UnitStatus)]) -> usize {
    units
        .iter()
        .filter(|(u, _)| KINDS.contains(&u.kind))
        .count()
}

fn ago_secs(at: u64) -> String {
    templates::selfupdate::ago(std::time::UNIX_EPOCH + std::time::Duration::from_secs(at))
}

/// Image drift across every machine, from this hub's units when they're
/// loaded and every machine's last listing (refreshed by `load_blocks`).
fn drift_of(state: &AppState, blocks: &[Block]) -> HashMap<String, Drift> {
    let local = blocks.iter().find_map(|b| match b {
        Block::Local { all, .. } => Some(all.as_slice()),
        Block::Remote { .. } => None,
    });
    crate::web::handlers::compare::fleet_drift(state, local)
}

fn stats_of(blocks: &[Block]) -> Stats {
    let units: Vec<(QuadletUnit, UnitStatus)> = blocks
        .iter()
        .flat_map(|b| match b {
            Block::Local { units, .. } => units.clone(),
            Block::Remote { listing, .. } => {
                listing.units().map(|(u, _)| u.clone()).unwrap_or_default()
            }
        })
        .collect();
    compute_stats(&units)
}

pub async fn page(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<ServicesQuery>,
) -> Result<impl IntoResponse, PageError> {
    let scope = Scope::resolve(&state.fleet, query.m.as_deref())?;
    let csrf = crate::auth::csrf::current(&session)
        .await
        .unwrap_or_default();
    let blocks = load_blocks(&state, &scope).await?;
    let view = resolve_list_view(&session, query.view.as_deref()).await;
    let (known, synced) = match blocks.first() {
        Some(Block::Local { known, synced, .. }) => (known.clone(), synced.clone()),
        _ => (Vec::new(), Vec::new()),
    };
    let none_missing = HashMap::new();
    let none_tags = HashMap::new();
    let rows_route = scope.link("/services/rows");
    let counts_route = scope.link("/services/counts");
    Ok(templates::services::services_page(&ServicesPage {
        stats: &stats_of(&blocks),
        csrf: &csrf,
        context: &ListContext {
            known: &known,
            synced: &synced,
            missing: &none_missing,
            tags: &none_tags,
            ports: None,
            health: None,
            drift: None,
            view,
            on: None,
        },
        body: &TableBody {
            rows: render_rows(&blocks, &csrf, view, &scope, &drift_of(&state, &blocks)),
            route: &rows_route,
            refresh: &scope.refresh_on(&state.fleet, LOCAL_REFRESH),
        },
        counts_route: &counts_route,
        scopes: scope.choices(&state.fleet, "/services"),
        creates: scope.includes_local(),
        copies: !state.fleet.machines().is_empty(),
        health: state.health.get(),
    }))
}

pub async fn rows(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<ServicesQuery>,
) -> Result<impl IntoResponse, FragmentError> {
    let scope = Scope::resolve(&state.fleet, query.m.as_deref())?;
    let csrf = crate::auth::csrf::current(&session)
        .await
        .unwrap_or_default();
    let blocks = load_blocks(&state, &scope).await?;
    let view = resolve_list_view(&session, None).await;
    Ok(render_rows(
        &blocks,
        &csrf,
        view,
        &scope,
        &drift_of(&state, &blocks),
    ))
}

/// The stats bar. Other machines' units count as they were last listed, so
/// a status change here doesn't make the hub ask every machine again.
pub async fn counts(
    State(state): State<AppState>,
    Query(query): Query<ServicesQuery>,
) -> Result<impl IntoResponse, FragmentError> {
    let scope = Scope::resolve(&state.fleet, query.m.as_deref())?;
    let mut units = if scope.includes_local() {
        core::load_units_for_kinds(&state, KINDS).await?
    } else {
        Vec::new()
    };
    for m in scope.remotes(&state.fleet) {
        if let Some((remote, _)) = state.fleet.cached(&m.entry.id, KINDS) {
            units.extend(remote);
        }
    }
    Ok(templates::services::counts_fragment(&compute_stats(&units)))
}
