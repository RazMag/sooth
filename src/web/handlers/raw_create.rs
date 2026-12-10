//! The one create implementation for every section. Nobody hand-builds a
//! quadlet field-by-field -- they write the INI -- so every "New" page is a
//! file-name stem plus a live-validated code editor (see `handlers::validate`
//! and `static/app.js`), pre-filled with a starter skeleton for whichever
//! section it was reached from. The section fixes the unit's *kind*: its
//! extension is applied server-side (`naming::compose_file_name`), so the
//! stem field never needs `.container` typed into it. `/units/new` offers a
//! `<select>` of every kind instead.
//!
//! For `.container` / `.build` the form also carries a Name/Value environment
//! editor; on submit sooth writes `<quadlet_dir>/env/<stem>.env` and wires a
//! managed `EnvironmentFile=` line into the unit's primary section.
//!
//! Once this hub has paired machines, the form also asks where to create
//! the unit ("Create on", this hub ticked by default). Each chosen machine
//! gets the same file and env variables through its agent and checks them
//! itself; `/units/preflight` says beforehand whether the name is free on
//! each. When some machines refuse, the form comes back saying where it was
//! created and why not elsewhere, with only the failed machines ticked.

use axum::Form;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use tower_sessions::Session;

use std::collections::HashMap;

use futures_util::future::join_all;

use crate::config::AppState;
use crate::error::{AppError, PageError};
use crate::fleet::Listing;
use crate::link::trust::Permission;
use crate::quadlet::{QuadletUnit, UnitKind, discovery, envfile, naming};
use crate::web::handlers::remote_unit::writable;
use crate::web::templates::NavItem;
use crate::web::templates::generic::{KindChoice, LOCAL_PLACE, NewUnitPage, Place};
use crate::web::templates::list::remote_unit_url;
use crate::web::templates::overview::MachineInfo;
use crate::web::{core, templates};

async fn new_form(
    state: &AppState,
    session: Session,
    active: Option<NavItem>,
    action: &str,
    kind: KindChoice,
    skeleton: &str,
    template: Option<&str>,
) -> maud::Markup {
    let starter = template.and_then(|id| templates::starters::find(kind_of(&kind), id));
    let skeleton = starter.map_or(skeleton, |s| s.body);
    let csrf = crate::auth::csrf::current(&session)
        .await
        .unwrap_or_default();
    let host_vars = crate::hostenv::load().unwrap_or_default();
    let known_groups = discovery::list_groups(&state.quadlet_dir);
    let places = places(state, &[LOCAL_PLACE.to_string()]);
    templates::generic::new_unit_page(NewUnitPage {
        csrf: &csrf,
        active,
        action,
        kind,
        editor_body: skeleton,
        stem_prefill: "",
        group_prefill: "",
        known_groups: &known_groups,
        env_vars_body: "",
        host_vars: &host_vars,
        error: None,
        health: state.health.get(),
        starter: starter.map(|s| s.id),
        places: &places,
    })
}

fn kind_of(kind: &KindChoice) -> UnitKind {
    match kind {
        KindChoice::Fixed(k) | KindChoice::Choose { selected: k } => *k,
    }
}

/// `?template=` on a section's New page -- see `templates::starters`.
#[derive(Deserialize)]
pub struct TemplateQuery {
    template: Option<String>,
}

pub async fn containers_new_form(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<PodQuery>,
) -> impl IntoResponse {
    let skeleton = match query.pod {
        Some(pod) => format!("[Container]\nImage=\nPod={pod}\n"),
        None => "[Container]\nImage=\n".to_string(),
    };
    new_form(
        &state,
        session,
        Some(NavItem::Services),
        "/containers",
        KindChoice::Fixed(UnitKind::Container),
        &skeleton,
        query.template.as_deref(),
    )
    .await
}

#[derive(Deserialize)]
pub struct PodQuery {
    pod: Option<String>,
    template: Option<String>,
}

pub async fn volumes_new_form(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<TemplateQuery>,
) -> impl IntoResponse {
    new_form(
        &state,
        session,
        Some(NavItem::Volumes),
        "/volumes",
        KindChoice::Fixed(UnitKind::Volume),
        "[Volume]\n",
        query.template.as_deref(),
    )
    .await
}
pub async fn networks_new_form(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<TemplateQuery>,
) -> impl IntoResponse {
    new_form(
        &state,
        session,
        Some(NavItem::Networks),
        "/networks",
        KindChoice::Fixed(UnitKind::Network),
        "[Network]\n",
        query.template.as_deref(),
    )
    .await
}
pub async fn images_new_form(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<TemplateQuery>,
) -> impl IntoResponse {
    new_form(
        &state,
        session,
        Some(NavItem::Images),
        "/images",
        KindChoice::Fixed(UnitKind::Image),
        "[Image]\nImage=\n",
        query.template.as_deref(),
    )
    .await
}
pub async fn units_new_form(State(state): State<AppState>, session: Session) -> impl IntoResponse {
    new_form(
        &state,
        session,
        None,
        "/units",
        KindChoice::Choose {
            selected: UnitKind::Container,
        },
        "",
        None,
    )
    .await
}

/// Which sidebar item, POST target, and file-name-field shape to redisplay a
/// rejected "New" form with. `origin` (a hidden field on the form) says which
/// entry point it came from -- a `<select>`-driven `/units/new` form must not
/// collapse to a fixed suffix, and vice versa.
fn redisplay_target(
    origin: Option<&str>,
    kind: UnitKind,
) -> (Option<NavItem>, &'static str, KindChoice) {
    match origin {
        Some("units") => (None, "/units", KindChoice::Choose { selected: kind }),
        _ => (
            NavItem::for_kind(kind),
            core::section_path(kind),
            KindChoice::Fixed(kind),
        ),
    }
}

#[derive(Deserialize)]
pub struct CreateForm {
    csrf_token: String,
    /// The file-name *stem* only -- the extension comes from `kind`.
    file_name: String,
    /// The unit kind's extension (`container` .. `image`), from the hidden
    /// input or the `<select>`.
    kind: String,
    /// Optional group (subdirectory) to file the new unit under; blank = root.
    #[serde(default)]
    group: Option<String>,
    /// `section` | `units` -- which "New" form shape to redisplay on a 422.
    #[serde(default)]
    origin: Option<String>,
    contents: String,
    /// `KEY=VALUE` lines from the env editor; only used for Container/Build.
    #[serde(default)]
    env_vars: Option<String>,
    /// Set when the form offered "Create on" (see `generic::place_on`).
    #[serde(default)]
    places_shown: Option<String>,
    /// Everything else: the ticked `place-<key>` boxes.
    #[serde(flatten)]
    rest: HashMap<String, String>,
}

/// The places ticked in a submitted form: this hub alone when the form
/// didn't offer a choice.
pub(crate) fn chosen_places(places_shown: bool, rest: &HashMap<String, String>) -> Vec<String> {
    if !places_shown {
        return vec![LOCAL_PLACE.to_string()];
    }
    let mut keys: Vec<String> = rest
        .keys()
        .filter_map(|k| k.strip_prefix("place-"))
        .map(str::to_string)
        .collect();
    // This hub first, then the machines by id, so results read the same
    // way every time.
    keys.sort_by_key(|k| (k != LOCAL_PLACE, k.clone()));
    keys
}

/// The "Create on" choices: none while this hub has no paired machines.
/// `checked` are the keys to tick.
pub(crate) fn places(state: &AppState, checked: &[String]) -> Vec<Place> {
    let machines = state.fleet.machines();
    if machines.is_empty() {
        return Vec::new();
    }
    let ticked = |key: &str| checked.iter().any(|c| c == key);
    let mut out = vec![Place {
        key: LOCAL_PLACE.to_string(),
        name: format!("{} (this hub)", MachineInfo::detect().hostname),
        checked: ticked(LOCAL_PLACE),
        blocked: None,
    }];
    out.extend(machines.into_iter().map(|m| {
        let id = &m.entry.id;
        let blocked = if m.entry.permission == Permission::ReadOnly {
            Some("read-only access".to_string())
        } else if !state.fleet.seen(id).is_some_and(|s| s.reach.is_online()) {
            Some("isn't answering".to_string())
        } else {
            state.fleet.version_gap(id)
        };
        Place {
            checked: ticked(id),
            key: id.clone(),
            name: m.entry.name,
            blocked,
        }
    }));
    out
}

pub async fn create(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<CreateForm>,
) -> Result<Response, PageError> {
    // Verified here as well as in `core::create_unit`: we now touch the disk
    // (the env sidecar) before that call, so the CSRF gate has to come first.
    if !crate::auth::csrf::verify(&session, &form.csrf_token).await {
        return Err(AppError::Csrf.into());
    }

    let stem = form.file_name.trim().to_string();
    let group = form.group.as_deref().unwrap_or("").trim().to_string();
    let origin = form.origin.as_deref();
    let env_text = form.env_vars.as_deref().unwrap_or("");
    let targets = chosen_places(form.places_shown.is_some(), &form.rest);
    let reject = |kind: UnitKind, places: Vec<String>, message: String| {
        let state = &state;
        let session = &session;
        let stem = &stem;
        let group = &group;
        let contents = &form.contents;
        async move {
            reject_new(
                state,
                session,
                origin,
                RejectCtx {
                    kind,
                    stem,
                    group,
                    places: &places,
                },
                contents,
                env_text,
                &message,
            )
            .await
        }
    };

    let Some(kind) = UnitKind::from_extension(form.kind.trim()) else {
        return Ok(reject(UnitKind::Container, targets, "Pick a unit type.".into()).await);
    };
    if targets.is_empty() {
        return Ok(reject(
            kind,
            targets,
            "Pick at least one machine to create it on.".into(),
        )
        .await);
    }
    let file_name = match naming::compose_file_name(&stem, kind) {
        Ok(f) => f,
        Err(e) => return Ok(reject(kind, targets, e.to_string()).await),
    };
    if !naming::valid_group(&group) {
        return Ok(reject(kind, targets, format!("invalid group '{group}'")).await);
    }
    let wants_env = matches!(kind, UnitKind::Container | UnitKind::Build);
    let pairs = if wants_env {
        match envfile::parse_editor_lines(env_text) {
            Ok(p) => p,
            Err(msg) => return Ok(reject(kind, targets, msg).await),
        }
    } else {
        Vec::new()
    };

    let new = NewFile {
        kind,
        stem: &stem,
        file_name: &file_name,
        group: &group,
        contents: &form.contents,
        env: &pairs,
    };
    let local = async {
        if targets.iter().any(|t| t == LOCAL_PLACE) {
            Some(create_here(&state, &session, &form.csrf_token, &new).await)
        } else {
            None
        }
    };
    let remotes = join_all(
        targets
            .iter()
            .filter(|t| *t != LOCAL_PLACE)
            .map(|id| create_there(&state, id, &new)),
    );
    let (local, remotes) = tokio::join!(local, remotes);

    // Only this hub, as before machines existed: its own errors as they were.
    if targets.len() == 1
        && let Some(result) = local
    {
        return match result {
            Ok(unit) => Ok(Redirect::to(&core::unit_url(&unit)).into_response()),
            Err(AppError::Quadlet(e)) if e.is_client_error() => {
                Ok(reject(kind, targets, e.to_string()).await)
            }
            Err(e) => Err(e.into()),
        };
    }

    let hub_name = MachineInfo::detect().hostname;
    let outcomes: Vec<Outcome> = local
        .map(|r| Outcome {
            key: LOCAL_PLACE.to_string(),
            name: hub_name,
            result: r.map(|u| core::unit_url(&u)).map_err(|e| e.user_message()),
        })
        .into_iter()
        .chain(remotes)
        .collect();
    let failed: Vec<&Outcome> = outcomes.iter().filter(|o| o.result.is_err()).collect();
    if failed.is_empty() {
        let first = outcomes.iter().find_map(|o| o.result.as_ref().ok());
        return Ok(Redirect::to(first.map_or("/services", String::as_str)).into_response());
    }
    let created: Vec<&str> = outcomes
        .iter()
        .filter(|o| o.result.is_ok())
        .map(|o| o.name.as_str())
        .collect();
    let mut message = String::new();
    if !created.is_empty() {
        message.push_str(&format!("Created {file_name} on {}. ", created.join(", ")));
    }
    for o in &failed {
        if let Err(why) = &o.result {
            message.push_str(&format!("Couldn't create it on {}: {why}\n", o.name));
        }
    }
    if !created.is_empty() {
        message.push_str("Only the machines it failed on are still ticked.");
    }
    let retry = failed.iter().map(|o| o.key.clone()).collect();
    Ok(reject(kind, retry, message.trim_end().to_string()).await)
}

/// What every target gets.
pub(crate) struct NewFile<'a> {
    pub kind: UnitKind,
    pub stem: &'a str,
    pub file_name: &'a str,
    pub group: &'a str,
    pub contents: &'a str,
    pub env: &'a [(String, String)],
}

/// How creating went on one machine: its unit page, or why not.
struct Outcome {
    key: String,
    name: String,
    result: Result<String, String>,
}

/// Creates the unit on this hub, with its environment file (taken away
/// again if the unit is refused).
pub(crate) async fn create_here(
    state: &AppState,
    session: &Session,
    csrf_token: &str,
    new: &NewFile<'_>,
) -> Result<QuadletUnit, AppError> {
    let wants_env = matches!(new.kind, UnitKind::Container | UnitKind::Build);
    let contents = if wants_env {
        let refval = envfile::reference_value(&state.quadlet_dir, new.stem);
        envfile::patch_environment_file(
            new.contents,
            new.kind.primary_section(),
            &refval,
            !new.env.is_empty(),
        )
    } else {
        new.contents.to_string()
    };

    // Sidecar first: `writer::validate` runs the podman generator dry-run,
    // which could flag a unit whose `EnvironmentFile=` target doesn't exist.
    let sidecar_existed = envfile::path_for(&state.quadlet_dir, new.stem).exists();
    if wants_env {
        envfile::save(&state.quadlet_dir, new.stem, new.env)
            .map_err(|e| AppError::Internal(e.into()))?;
    }
    let result = core::create_unit(
        state,
        session,
        csrf_token,
        new.file_name,
        new.group,
        &contents,
    )
    .await;
    if let Err(e) = &result {
        tracing::warn!(file = new.file_name, error = %e, "rejected new quadlet file");
        if wants_env && !sidecar_existed {
            let _ = envfile::delete(&state.quadlet_dir, new.stem);
        }
    }
    result
}

/// Creates the unit on the paired machine `id`, which checks it itself.
async fn create_there(state: &AppState, id: &str, new: &NewFile<'_>) -> Outcome {
    let name = state
        .fleet
        .get(id)
        .map_or_else(|| id.to_string(), |m| m.entry.name);
    let result = async {
        let linked = writable(state, id)?;
        linked
            .machine()
            .create_unit(new.file_name, new.group, new.contents, new.env)
            .await?;
        tracing::info!(machine = %linked.entry.name, file = new.file_name, "quadlet created on another machine");
        Ok::<_, AppError>(remote_unit_url(id, new.file_name))
    }
    .await
    .map_err(|e| match e {
        AppError::Quadlet(q) if q.is_client_error() => q.to_string(),
        e => e.user_message(),
    });
    Outcome {
        key: id.to_string(),
        name,
        result,
    }
}

#[derive(Deserialize)]
pub struct PreflightForm {
    #[serde(default)]
    file_name: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    places_shown: Option<String>,
    #[serde(flatten)]
    rest: HashMap<String, String>,
}

/// Whether the file can go on each ticked machine, re-asked as the New
/// form changes: the name taken there, the machine not answering, a Git
/// Sync folder here. Changes nothing, so it needs no CSRF token. Each
/// machine checks the file's contents itself on Create.
pub async fn preflight(
    State(state): State<AppState>,
    Form(form): Form<PreflightForm>,
) -> maud::Markup {
    let targets = chosen_places(form.places_shown.is_some(), &form.rest);
    let stem = form.file_name.trim();
    let group = form.group.as_deref().unwrap_or("").trim();
    let file_name = UnitKind::from_extension(form.kind.trim())
        .and_then(|k| naming::compose_file_name(stem, k).ok());
    let lines: Vec<(String, Result<String, String>)> = match (&file_name, targets.is_empty()) {
        _ if stem.is_empty() => Vec::new(),
        (_, true) => vec![(String::new(), Err("Pick at least one machine.".into()))],
        (None, _) => Vec::new(),
        (Some(file_name), _) => {
            join_all(
                targets
                    .iter()
                    .map(|key| preflight_one(&state, key, file_name, group)),
            )
            .await
        }
    };
    templates::generic::place_preflight(&lines)
}

async fn preflight_one(
    state: &AppState,
    key: &str,
    file_name: &str,
    group: &str,
) -> (String, Result<String, String>) {
    if key == LOCAL_PLACE {
        let name = format!("{} (this hub)", MachineInfo::detect().hostname);
        let outcome = if discovery::find_in_tree(&state.quadlet_dir, file_name).is_some() {
            Err(format!("already has {file_name}."))
        } else if let Some(synced) = core::synced_destination(state, group) {
            Err(format!(
                "'{synced}' is a Git Sync folder; pick another group."
            ))
        } else {
            Ok("is ready.".to_string())
        };
        return (name, outcome);
    }
    let linked = match writable(state, key) {
        Ok(l) => l,
        Err(e) => return (key.to_string(), Err(e.user_message())),
    };
    let name = linked.entry.name.clone();
    let listing = state.fleet.listing(&linked, ALL_KINDS).await;
    let outcome = match &listing {
        Listing::Live((_, all)) if all.iter().any(|u| u.file_name == file_name) => {
            Err(format!("already has {file_name}."))
        }
        Listing::Live(_) => Ok("is ready.".to_string()),
        Listing::Stale { reason, .. } | Listing::Unreachable { reason } => {
            Err(format!("isn't answering ({reason})."))
        }
    };
    (name, outcome)
}

/// Every kind, to find a name already taken on a machine.
const ALL_KINDS: &[UnitKind] = &[
    UnitKind::Container,
    UnitKind::Pod,
    UnitKind::Volume,
    UnitKind::Network,
    UnitKind::Image,
    UnitKind::Build,
    UnitKind::Kube,
];

/// The originating "New" form's identity, carried through a 422 redisplay so
/// the stem, group, kind picker and ticked machines come back as submitted.
struct RejectCtx<'a> {
    kind: UnitKind,
    stem: &'a str,
    group: &'a str,
    places: &'a [String],
}

/// Renders the "New" form again with a 422, preserving the stem, group, the
/// editor body as typed, the env-var text and the ticked machines.
async fn reject_new(
    state: &AppState,
    session: &Session,
    origin: Option<&str>,
    ctx: RejectCtx<'_>,
    editor_body: &str,
    env_vars_body: &str,
    error: &str,
) -> Response {
    let csrf = crate::auth::csrf::current(session)
        .await
        .unwrap_or_default();
    let (active, action, choice) = redisplay_target(origin, ctx.kind);
    let host_vars = crate::hostenv::load().unwrap_or_default();
    let known_groups = discovery::list_groups(&state.quadlet_dir);
    let places = places(state, ctx.places);
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        templates::generic::new_unit_page(NewUnitPage {
            csrf: &csrf,
            active,
            action,
            kind: choice,
            editor_body,
            stem_prefill: ctx.stem,
            group_prefill: ctx.group,
            known_groups: &known_groups,
            env_vars_body,
            host_vars: &host_vars,
            error: Some(error),
            health: state.health.get(),
            starter: None,
            places: &places,
        }),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ticked_places_come_hub_first_and_default_to_the_hub() {
        let rest: HashMap<String, String> = [
            ("place-pi", "1"),
            ("place-local", "1"),
            ("place-nas", "1"),
            ("contents", "[Container]"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        assert_eq!(chosen_places(true, &rest), vec!["local", "nas", "pi"]);
        assert_eq!(chosen_places(false, &rest), vec!["local"]);
        assert!(chosen_places(true, &HashMap::new()).is_empty());
    }

    #[test]
    fn a_new_unit_form_with_other_fields_still_parses() {
        let form: CreateForm = serde_urlencoded_like(
            "csrf_token=t&file_name=web&kind=container&group=&origin=section&contents=%5BContainer%5D&places_shown=1&place-pi=1",
        );
        assert_eq!(form.file_name, "web");
        assert_eq!(form.group.as_deref(), Some(""));
        assert_eq!(
            chosen_places(form.places_shown.is_some(), &form.rest),
            vec!["pi"]
        );
    }

    /// Parses a form body the way axum's `Form` does.
    fn serde_urlencoded_like<T: serde::de::DeserializeOwned>(body: &str) -> T {
        use axum::extract::FromRequest;
        let req = axum::http::Request::builder()
            .method("POST")
            .header("content-type", "application/x-www-form-urlencoded")
            .body(axum::body::Body::from(body.to_string()))
            .unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        rt.block_on(async { Form::<T>::from_request(req, &()).await.unwrap().0 })
    }
}
