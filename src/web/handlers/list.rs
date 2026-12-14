//! Per-section list pages (Volumes, Networks, Images, and the generic
//! all-kinds fallback). Each is a thin pair (full page + `/rows` refresh
//! fragment) over `core::load_units_for_kinds` and the generic
//! `templates::list` renderer -- only the `ListSpec` (title, columns, kinds)
//! differs per section. Pods are loaded into every list (`with_pods`) so
//! each can head the units it owns in the Pods layout. The layout itself
//! (`ListView`) is per browser: `?view=` on a page load sets it in the
//! session, and every page and `/rows` refresh reads it back
//! ([`resolve_list_view`]). Containers/Pods
//! live on the combined Services home page instead (`handlers::services`),
//! not as their own list here.

use axum::extract::{Query, State};
use axum::response::IntoResponse;
use serde::Deserialize;
use tower_sessions::Session;

use crate::config::AppState;
use crate::error::{FragmentError, PageError};
use crate::quadlet::{UnitKind, discovery};
use crate::web::core;
use crate::web::templates::list::{Column, ListContext, ListSpec, ListView, with_pods};
use crate::web::templates::{self, NavItem};

/// Every kind mixes here; each row's kind dot says which it is.
const ALL_UNITS_COLUMNS: &[Column] = &[];

const VIEW_KEY: &str = "list_view";

/// `?view=pods|dirs` -- the toolbar's layout switch.
#[derive(Deserialize)]
pub struct ViewQuery {
    pub view: Option<String>,
}

/// The list layout for this browser: a valid `requested` one (a page load's
/// `?view=`) is stored in the session and used; otherwise whatever the
/// session last stored, else the default. Shared by every list page and
/// `/rows` fragment, so a `units-changed` refresh keeps the layout the page
/// was drawn with.
pub async fn resolve_list_view(session: &Session, requested: Option<&str>) -> ListView {
    if let Some(view) = requested.and_then(ListView::parse) {
        if let Err(e) = session.insert(VIEW_KEY, view.as_str()).await {
            tracing::warn!(error = %e, "could not store list layout in session");
        }
        return view;
    }
    session
        .get::<String>(VIEW_KEY)
        .await
        .ok()
        .flatten()
        .and_then(|v| ListView::parse(&v))
        .unwrap_or_default()
}

const VOLUMES_SPEC: ListSpec = ListSpec {
    title: "Volumes",
    active_nav: Some(NavItem::Volumes),
    kinds: VOLUMES_KINDS,
    columns: templates::volumes::COLUMNS,
    new_href: "/volumes/new",
    empty_hint: "No volumes yet.",
    state_filter: false,
    service_columns: false,
};
const VOLUMES_KINDS: &[UnitKind] = &[UnitKind::Volume];

const NETWORKS_SPEC: ListSpec = ListSpec {
    title: "Networks",
    active_nav: Some(NavItem::Networks),
    kinds: NETWORKS_KINDS,
    columns: templates::networks::COLUMNS,
    new_href: "/networks/new",
    empty_hint: "No networks yet.",
    state_filter: false,
    service_columns: false,
};
const NETWORKS_KINDS: &[UnitKind] = &[UnitKind::Network];

const IMAGES_SPEC: ListSpec = ListSpec {
    title: "Images",
    active_nav: Some(NavItem::Images),
    kinds: IMAGES_KINDS,
    columns: templates::images::COLUMNS,
    new_href: "/images/new",
    empty_hint: "No images or builds yet.",
    state_filter: false,
    service_columns: false,
};
const IMAGES_KINDS: &[UnitKind] = &[UnitKind::Image, UnitKind::Build];

const ALL_UNITS_SPEC: ListSpec = ListSpec {
    title: "All units",
    active_nav: None,
    kinds: ALL_UNITS_KINDS,
    columns: ALL_UNITS_COLUMNS,
    new_href: "/units/new",
    empty_hint: "No quadlet files found yet.",
    state_filter: false,
    service_columns: false,
};
const ALL_UNITS_KINDS: &[UnitKind] = &[
    UnitKind::Container,
    UnitKind::Pod,
    UnitKind::Volume,
    UnitKind::Network,
    UnitKind::Image,
    UnitKind::Build,
    UnitKind::Kube,
];

macro_rules! list_handlers {
    ($page_fn:ident, $rows_fn:ident, $spec:expr) => {
        pub async fn $page_fn(
            State(state): State<AppState>,
            session: Session,
            Query(query): Query<ViewQuery>,
        ) -> Result<impl IntoResponse, PageError> {
            let csrf = crate::auth::csrf::current(&session)
                .await
                .unwrap_or_default();
            let kinds = with_pods($spec.kinds);
            let (units, all) = core::load_units_and_siblings(&state, &kinds).await?;
            let known = discovery::list_groups(&state.quadlet_dir);
            let synced = state.git_sync.synced_groups();
            let missing = core::missing_refs(&state, &units).await;
            let tags = core::newer_tags(&state, &units, &all);
            let view = resolve_list_view(&session, query.view.as_deref()).await;
            Ok(templates::list::list_page(
                $spec,
                &units,
                &csrf,
                &all,
                &ListContext {
                    drift: None,
                    known: &known,
                    synced: &synced,
                    missing: &missing,
                    tags: &tags,
                    ports: None,
                    health: None,
                    view,
                    on: None,
                },
                state.health.get(),
            ))
        }

        pub async fn $rows_fn(
            State(state): State<AppState>,
            session: Session,
        ) -> Result<impl IntoResponse, FragmentError> {
            let csrf = crate::auth::csrf::current(&session)
                .await
                .unwrap_or_default();
            let kinds = with_pods($spec.kinds);
            let (units, all) = core::load_units_and_siblings(&state, &kinds).await?;
            let known = discovery::list_groups(&state.quadlet_dir);
            let synced = state.git_sync.synced_groups();
            let missing = core::missing_refs(&state, &units).await;
            let tags = core::newer_tags(&state, &units, &all);
            let view = resolve_list_view(&session, None).await;
            Ok(templates::list::list_rows(
                $spec,
                &units,
                &csrf,
                &all,
                &ListContext {
                    drift: None,
                    known: &known,
                    synced: &synced,
                    missing: &missing,
                    tags: &tags,
                    ports: None,
                    health: None,
                    view,
                    on: None,
                },
            ))
        }
    };
}

list_handlers!(volumes_page, volumes_rows, &VOLUMES_SPEC);
list_handlers!(networks_page, networks_rows, &NETWORKS_SPEC);
list_handlers!(images_page, images_rows, &IMAGES_SPEC);
list_handlers!(all_units_page, all_units_rows, &ALL_UNITS_SPEC);
