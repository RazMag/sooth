use axum::Router;
use axum::http::StatusCode;
use axum::middleware;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use tower_http::trace::TraceLayer;

use crate::auth;
use crate::config::AppState;

use super::handlers::{
    bulk, compare, detail, edit_delete, environment, gitsync, groups, imagetags, list, logs,
    machine, machines, overview, pods, ports, raw_create, registries, remote_unit, secrets,
    selfupdate, services, settings, tags, unit_ops, validate,
};

/// Registers the routes every section shares -- detail, status fragment,
/// actions, config fragment, delete, move, logs -- at one URL prefix. Called
/// once per section (`/containers`, `/pods`, `/volumes`, `/networks`, `/images`,
/// and `/units` for the generic Kube/fallback section), always pointing at
/// the exact same handler functions: none of this logic differs by kind, so
/// there's exactly one implementation, just reachable at six prefixes.
///
/// `edit` is the one exception: every other prefix gets the shared
/// kind-agnostic raw-INI editor (`edit_delete`), but `/pods` gets its own
/// (`pods::edit_form`/`edit_submit`, registered separately below) so editing
/// a pod can also offer attaching already-defined containers -- the same
/// reason pod *creation* already bypasses `raw_create`.
fn mount_unit_routes(
    router: Router<AppState>,
    prefix: &str,
    generic_edit: bool,
) -> Router<AppState> {
    let router = router
        .route(&format!("{prefix}/{{file_name}}"), get(detail::show))
        .route(
            &format!("{prefix}/{{file_name}}/actions"),
            get(unit_ops::actions),
        )
        .route(
            &format!("{prefix}/{{file_name}}/config"),
            get(unit_ops::config),
        )
        .route(
            &format!("{prefix}/{{file_name}}/ports"),
            get(unit_ops::ports_cell),
        )
        .route(
            &format!("{prefix}/{{file_name}}/start"),
            post(unit_ops::start),
        )
        .route(
            &format!("{prefix}/{{file_name}}/stop"),
            post(unit_ops::stop),
        )
        .route(
            &format!("{prefix}/{{file_name}}/restart"),
            post(unit_ops::restart),
        )
        .route(
            &format!("{prefix}/{{file_name}}/enable"),
            post(unit_ops::enable),
        )
        .route(
            &format!("{prefix}/{{file_name}}/disable"),
            post(unit_ops::disable),
        )
        .route(
            &format!("{prefix}/{{file_name}}/autoupdate"),
            post(unit_ops::autoupdate),
        )
        .route(
            &format!("{prefix}/{{file_name}}/image-update"),
            get(unit_ops::image_update_check).post(unit_ops::image_update),
        )
        .route(
            &format!("{prefix}/{{file_name}}/image-tag"),
            post(unit_ops::image_tag),
        )
        .route(
            &format!("{prefix}/{{file_name}}/delete"),
            post(edit_delete::delete),
        )
        .route(
            &format!("{prefix}/{{file_name}}/move"),
            post(edit_delete::move_group),
        )
        .route(
            &format!("{prefix}/{{file_name}}/logs"),
            get(logs::logs_page),
        )
        .route(
            &format!("{prefix}/{{file_name}}/logs/panel"),
            get(logs::logs_panel),
        )
        .route(
            &format!("{prefix}/{{file_name}}/logs/stream"),
            get(logs::logs_stream),
        );
    if generic_edit {
        router.route(
            &format!("{prefix}/{{file_name}}/edit"),
            get(edit_delete::edit_form).post(edit_delete::edit_submit),
        )
    } else {
        router
    }
}

pub fn build_router(state: AppState) -> Router {
    let mut protected = Router::new()
        // Services: the home page, combining Containers + Pods.
        .route("/", get(overview::page))
        .route("/overview/body", get(overview::body))
        .route("/overview/activity", get(overview::activity))
        .route("/services", get(services::page))
        .route("/machine", get(machine::page))
        .route("/machines", get(machines::index))
        .route("/machines/add", post(machines::add))
        .route("/machines/pair", post(machines::pair))
        .route("/machines/rename", post(machines::rename))
        .route("/machines/remove", post(machines::remove))
        .route("/machines/rotate", post(machines::rotate))
        .route("/machines/update", post(machines::update))
        .route("/machines/update-all", post(machines::update_all))
        .route("/machines/update-policy", post(machines::update_policy))
        .route("/machines/rotate-hub", post(machines::rotate_hub))
        .route("/machines/nav", get(machines::nav))
        .route("/machines/status", get(machines::status))
        .route("/machines/{id}/units/{file_name}", get(remote_unit::show))
        .route(
            "/machines/{id}/units/{file_name}/live",
            get(remote_unit::live),
        )
        .route(
            "/machines/{id}/units/{file_name}/edit",
            get(remote_unit::edit_form).post(remote_unit::edit_submit),
        )
        .route(
            "/machines/{id}/units/{file_name}/move",
            post(remote_unit::move_group),
        )
        .route(
            "/machines/{id}/units/{file_name}/delete",
            post(remote_unit::delete),
        )
        .route(
            "/machines/{id}/units/{file_name}/{action}",
            post(remote_unit::act),
        )
        .route("/tags", get(tags::page))
        .route("/tags/rows", get(tags::rows_fragment))
        .route("/services/rows", get(services::rows))
        .route("/services/counts", get(services::counts))
        .route("/services/bulk", post(bulk::run))
        .route("/services/bulk/plan", post(bulk::plan_panel))
        .route("/services/bulk/tags", post(bulk::check_tags))
        .route("/compare/{file}", get(compare::page))
        // Containers/Pods: no standalone list page (that's Services above),
        // but they still need a create entry point and POST target.
        .route("/containers", post(raw_create::create))
        .route("/containers/new", get(raw_create::containers_new_form))
        .route("/pods", post(pods::create))
        .route("/pods/new", get(pods::new_form))
        // Volumes/Networks/Images: their own list page + shared raw-textarea create.
        .route("/volumes", get(list::volumes_page).post(raw_create::create))
        .route("/volumes/rows", get(list::volumes_rows))
        .route("/volumes/new", get(raw_create::volumes_new_form))
        .route(
            "/networks",
            get(list::networks_page).post(raw_create::create),
        )
        .route("/networks/rows", get(list::networks_rows))
        .route("/networks/new", get(raw_create::networks_new_form))
        .route("/images", get(list::images_page).post(raw_create::create))
        .route("/images/rows", get(list::images_rows))
        .route("/images/new", get(raw_create::images_new_form))
        // Generic fallback: all kinds, unlinked from the sidebar, Kube's only home.
        .route("/units", get(list::all_units_page).post(raw_create::create))
        .route("/units/rows", get(list::all_units_rows))
        .route("/units/new", get(raw_create::units_new_form))
        .route("/units/preflight", post(raw_create::preflight))
        .route("/groups", post(groups::create))
        .route("/groups/move", post(groups::move_group))
        .route("/groups/rename", post(groups::rename))
        .route("/groups/delete", post(groups::delete))
        .route("/ports", get(ports::index))
        .route("/ports/rows", get(ports::rows))
        .route("/ports/conflicts", get(ports::conflicts))
        .route("/ports/machines", get(ports::machines))
        .route("/ports/pull", post(ports::pull))
        .route("/ports/assign", post(ports::assign))
        .route("/ports/host", post(ports::host_port))
        .route(
            "/environment",
            get(environment::index).post(environment::add),
        )
        .route("/environment/delete", post(environment::remove))
        .route("/secrets", get(secrets::index).post(secrets::set))
        .route("/secrets/delete", post(secrets::remove))
        .route("/secrets/chips", get(secrets::chips))
        .route("/secrets/restart", post(secrets::restart))
        .route("/secrets/reveal", post(secrets::reveal))
        .route(
            "/registries",
            get(registries::index).post(registries::login),
        )
        .route("/registries/logout", post(registries::logout))
        .route("/registries/permanent", post(registries::make_permanent))
        .route("/git-sync", get(gitsync::page).post(gitsync::add))
        .route("/git-sync/rows", get(gitsync::rows))
        .route("/git-sync/edit", post(gitsync::edit))
        .route("/git-sync/branches", post(gitsync::branches))
        .route("/git-sync/sync", post(gitsync::sync_now))
        .route("/git-sync/force", post(gitsync::force_resync))
        .route("/git-sync/delete", post(gitsync::delete))
        .route("/settings", get(settings::page).post(settings::save))
        .route("/settings/password", post(settings::change_password))
        .route("/settings/github-token", post(settings::save_github_token))
        .route("/settings/restart", post(settings::restart))
        .route("/settings/health/refresh", post(settings::refresh_health))
        .route("/settings/image-tags", get(imagetags::card))
        .route("/settings/image-tags/check", post(imagetags::check_now))
        .route("/settings/self-update", get(selfupdate::card))
        .route("/settings/self-update/check", post(selfupdate::check_now))
        .route(
            "/settings/self-update/download",
            post(selfupdate::download_now),
        )
        .route("/validate", post(validate::check))
        .route("/events", get(super::sse::events_stream))
        .route("/logout", post(auth::session::logout));

    for prefix in [
        "/containers",
        "/pods",
        "/volumes",
        "/networks",
        "/images",
        "/units",
    ] {
        protected = mount_unit_routes(protected, prefix, prefix != "/pods");
    }
    protected = protected.route(
        "/pods/{file_name}/edit",
        get(pods::edit_form).post(pods::edit_submit),
    );
    protected = protected.route_layer(middleware::from_fn(auth::middleware::require_auth));

    let public = Router::new()
        .route(
            "/login",
            get(auth::session::login_page).post(auth::session::login_submit),
        )
        .route("/healthz", get(healthz))
        .route("/static/{*path}", get(super::assets::handler));

    Router::new()
        .merge(protected)
        .merge(public)
        .fallback(not_found)
        .layer(TraceLayer::new_for_http())
        .layer(auth::session::layer(
            state.config.cookie_secure,
            state.config.session_idle_timeout_secs,
        ))
        .with_state(state)
}

async fn healthz() -> impl IntoResponse {
    StatusCode::OK
}

async fn not_found(uri: axum::http::Uri) -> crate::error::PageError {
    crate::error::PageError(crate::error::AppError::NotFound(uri.path().to_string()))
}
