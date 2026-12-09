//! The Services bulk bar, across every machine in view. A change (Restart,
//! Start, Stop, Move to folder, Copy to machine) is shown as a plan first:
//! what will happen to each picked unit, grouped by machine, with the ones
//! that will be skipped and why (the machine isn't answering, this hub may
//! only look there, the unit is already in that state). Run carries out the
//! plan as it stands then, worked out again on the server rather than taken
//! from the page. "Check for newer tags" changes nothing, so it runs at once.
//!
//! A picked unit arrives as its row key (`ListContext::key`): the bare file
//! name on this hub, `machine/file` on another machine.

use std::collections::{BTreeSet, HashMap};

use axum::Form;
use axum::extract::{Query, State};
use axum::response::{IntoResponse, Response};
use futures_util::future::join_all;
use maud::Markup;
use serde::Deserialize;
use tower_sessions::Session;

use crate::config::AppState;
use crate::error::AppError;
use crate::events::DashboardEvent;
use crate::fleet::Listing;
use crate::link::trust::Permission;
use crate::machine::Action;
use crate::machine::api::UnitEnv;
use crate::quadlet::{QuadletUnit, UnitKind, envfile, naming, refs, versiontag};
use crate::systemd::UnitStatus;
use crate::web::core;
use crate::web::handlers::raw_create::{NewFile, create_here};
use crate::web::handlers::remote_unit::writable;
use crate::web::templates::bulk::{self as view, PlanView, Target};
use crate::web::templates::generic::LOCAL_PLACE;
use crate::web::templates::overview::MachineInfo;

/// What the bar was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    Act(Action),
    /// File the units under `folder` (blank for the top level).
    Move {
        folder: String,
    },
    /// Write a copy of each unit on the machine `target`, in the same folder.
    /// Blank until one is picked.
    Copy {
        target: String,
    },
}

impl Op {
    pub fn parse(action: &str, folder: &str, target: &str) -> Option<Self> {
        match action {
            "move" => Some(Self::Move {
                folder: folder.trim().trim_matches('/').to_string(),
            }),
            "copy" => Some(Self::Copy {
                target: target.trim().to_string(),
            }),
            other => Action::parse(other).map(Self::Act),
        }
    }

    pub fn action(&self) -> &'static str {
        match self {
            Self::Act(a) => a.as_str(),
            Self::Move { .. } => "move",
            Self::Copy { .. } => "copy",
        }
    }

    /// The past tense for the result line.
    pub fn done(&self) -> &'static str {
        match self {
            Self::Act(Action::Start) => "Started",
            Self::Act(Action::Stop) => "Stopped",
            Self::Act(Action::Restart) => "Restarted",
            Self::Move { .. } => "Moved",
            Self::Copy { .. } => "Copied",
        }
    }
}

/// A picked unit: which machine (`LOCAL_PLACE` for this hub) and its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    pub machine: String,
    pub file: String,
}

/// The bar's `units` field: row keys, comma-separated, each once.
pub fn picks(units: &str) -> Vec<Pick> {
    let mut out: Vec<Pick> = Vec::new();
    for key in units.split(',').map(str::trim).filter(|k| !k.is_empty()) {
        // A file name never holds a `/`, so one means another machine.
        let pick = match key.split_once('/') {
            Some((machine, file)) => Pick {
                machine: machine.to_string(),
                file: file.to_string(),
            },
            None => Pick {
                machine: LOCAL_PLACE.to_string(),
                file: key.to_string(),
            },
        };
        if !out.contains(&pick) {
            out.push(pick);
        }
    }
    out
}

/// One machine as a plan sees it.
pub struct Side {
    pub name: String,
    /// Every quadlet there with its status where it has one, or why they
    /// couldn't be read just now.
    pub units: Result<Vec<(QuadletUnit, Option<UnitStatus>)>, String>,
    /// Why this hub can't change anything there (read-only access, another
    /// sooth version).
    pub locked: Option<String>,
    /// Whether a unit's environment file can be read there, for a copy.
    pub env_readable: bool,
    /// The folders Git Sync owns there (only this hub has any).
    pub synced: Vec<String>,
}

impl Side {
    fn unit(&self, file: &str) -> Option<&(QuadletUnit, Option<UnitStatus>)> {
        self.units
            .as_ref()
            .ok()?
            .iter()
            .find(|(u, _)| u.file_name == file)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// What will be done, in a few words.
    Run(String),
    /// Why it won't be.
    Skip(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub machine: String,
    pub file: String,
    pub verdict: Verdict,
}

/// A machine's name with its picked files and what happens to each.
pub type MachineSteps = (String, Vec<(String, Verdict)>);

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// In the order the units were picked.
    pub steps: Vec<Step>,
    /// Things worth knowing before Run that skip nothing.
    pub warnings: Vec<String>,
}

impl Plan {
    pub fn runnable(&self) -> usize {
        self.steps
            .iter()
            .filter(|s| matches!(s.verdict, Verdict::Run(_)))
            .count()
    }
}

/// How a folder reads in a plan.
fn folder_label(folder: &str) -> String {
    if folder.is_empty() {
        "the top level".to_string()
    } else {
        format!("{folder}/")
    }
}

/// The quadlet files a unit names (`Pod=media.pod`, `Network=lan.network`,
/// `Volume=data.volume:/data`, `Image=app.build`), which a copy needs to find
/// on the other side.
fn named_units(unit: &QuadletUnit) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for section in &unit.sections {
        for (_, value) in &section.entries {
            let first = value.split(':').next().unwrap_or("").trim();
            if first.contains('/') || first == unit.file_name {
                continue;
            }
            if naming::kind_of(first).is_some() && !out.iter().any(|o| o == first) {
                out.push(first.to_string());
            }
        }
    }
    out
}

/// Works out what `op` would do to each pick, from what each machine said
/// just now. Changes nothing.
pub fn plan(op: &Op, picks: &[Pick], sides: &HashMap<String, Side>) -> Plan {
    let mut plan = Plan::default();
    for pick in picks {
        let verdict = match sides.get(&pick.machine) {
            None => Verdict::Skip("that machine isn't paired with this hub any more".into()),
            Some(side) => verdict(op, pick, side, sides),
        };
        plan.steps.push(Step {
            machine: pick.machine.clone(),
            file: pick.file.clone(),
            verdict,
        });
    }
    if let Op::Copy { target } = op
        && let Some(to) = sides.get(target)
        && let Ok(there) = &to.units
    {
        let copied: Vec<&str> = plan
            .steps
            .iter()
            .filter(|s| matches!(s.verdict, Verdict::Run(_)))
            .map(|s| s.file.as_str())
            .collect();
        for step in plan
            .steps
            .iter()
            .filter(|s| matches!(s.verdict, Verdict::Run(_)))
        {
            let Some(from) = sides.get(&step.machine) else {
                continue;
            };
            let Some((unit, _)) = from.unit(&step.file) else {
                continue;
            };
            for named in named_units(unit) {
                let present = there.iter().any(|(u, _)| u.file_name == named);
                if !present && !copied.contains(&named.as_str()) {
                    plan.warnings.push(format!(
                        "{} uses {named}, which {} doesn't have. Pick it too, or add it there first.",
                        unit.file_name, to.name
                    ));
                }
            }
            if matches!(unit.kind, UnitKind::Container | UnitKind::Build) && !from.env_readable {
                plan.warnings.push(format!(
                    "{}'s environment variables stay behind: this hub can't read them on {}.",
                    unit.file_name, from.name
                ));
            }
        }
    }
    plan
}

fn verdict(op: &Op, pick: &Pick, side: &Side, sides: &HashMap<String, Side>) -> Verdict {
    let unit = match &side.units {
        Err(reason) => return Verdict::Skip(format!("{} isn't answering ({reason})", side.name)),
        Ok(_) => match side.unit(&pick.file) {
            Some(u) => u,
            None => return Verdict::Skip(format!("{} doesn't have it any more", side.name)),
        },
    };
    let (unit, status) = (&unit.0, unit.1.as_ref());
    match op {
        Op::Act(action) => {
            if let Some(why) = &side.locked {
                return Verdict::Skip(why.clone());
            }
            let active = status.is_some_and(UnitStatus::is_active);
            match action {
                Action::Start if active => Verdict::Skip("already running".into()),
                Action::Stop if !active => Verdict::Skip("already stopped".into()),
                _ => Verdict::Run(action.as_str().to_string()),
            }
        }
        Op::Move { folder } => {
            if let Some(why) = &side.locked {
                return Verdict::Skip(why.clone());
            }
            if !naming::valid_group(folder) {
                return Verdict::Skip(format!(
                    "'{folder}' isn't a folder name: use letters, digits, '_', '-', '.'"
                ));
            }
            if &unit.group == folder {
                return Verdict::Skip(format!("already in {}", folder_label(folder)));
            }
            if let Some(synced) = core::destination_overlap(&side.synced, folder) {
                return Verdict::Skip(format!("'{synced}' is a Git Sync folder"));
            }
            Verdict::Run(format!(
                "move from {} to {}",
                folder_label(&unit.group),
                folder_label(folder)
            ))
        }
        Op::Copy { target } => {
            if target.is_empty() {
                return Verdict::Skip("pick a machine to copy to".into());
            }
            let Some(to) = sides.get(target) else {
                return Verdict::Skip("that machine isn't paired with this hub any more".into());
            };
            if &pick.machine == target {
                return Verdict::Skip(format!("already on {}", to.name));
            }
            if let Err(reason) = &to.units {
                return Verdict::Skip(format!("{} isn't answering ({reason})", to.name));
            }
            if let Some(why) = &to.locked {
                return Verdict::Skip(why.clone());
            }
            if to.unit(&unit.file_name).is_some() {
                return Verdict::Skip(format!("{} already has one", to.name));
            }
            if let Some(synced) = core::destination_overlap(&to.synced, &unit.group) {
                return Verdict::Skip(format!("'{synced}' is a Git Sync folder on {}", to.name));
            }
            if unit.group.is_empty() {
                Verdict::Run(format!("copy to {}", to.name))
            } else {
                Verdict::Run(format!("copy to {}, into {}/", to.name, unit.group))
            }
        }
    }
}

/// The order copies are written in, so a pod or network exists before the
/// container that names it.
fn copy_rank(kind: UnitKind) -> u8 {
    match kind {
        UnitKind::Network => 0,
        UnitKind::Volume => 1,
        UnitKind::Image => 2,
        UnitKind::Build => 3,
        UnitKind::Pod => 4,
        UnitKind::Container => 5,
        UnitKind::Kube => 6,
    }
}

fn hub_name() -> String {
    format!("{} (this hub)", MachineInfo::detect().hostname)
}

/// What each machine in `keys` says now. A machine that isn't paired is
/// left out.
async fn sides(state: &AppState, keys: &BTreeSet<String>) -> HashMap<String, Side> {
    let looks = keys.iter().map(|key| async move {
        if key == LOCAL_PLACE {
            let units = state
                .machine
                .units(service_kinds())
                .await
                .map(|(with_status, all)| with_statuses(with_status, all))
                .map_err(|e| e.user_message());
            return Some((
                key.clone(),
                Side {
                    name: hub_name(),
                    units,
                    locked: None,
                    env_readable: true,
                    synced: state.git_sync.synced_groups(),
                },
            ));
        }
        let linked = state.fleet.get(key)?;
        let units = match state.fleet.listing(&linked, service_kinds()).await {
            Listing::Live((with_status, all)) => Ok(with_statuses(with_status, all)),
            Listing::Stale { reason, .. } | Listing::Unreachable { reason } => Err(reason),
        };
        let locked = writable(state, key).err().map(|e| e.user_message());
        let env_readable = linked.entry.permission == Permission::Full && locked.is_none();
        Some((
            key.clone(),
            Side {
                name: linked.entry.name.clone(),
                units,
                locked,
                env_readable,
                synced: Vec::new(),
            },
        ))
    });
    join_all(looks).await.into_iter().flatten().collect()
}

/// The kinds whose status a plan needs: the rows the Services page lists.
fn service_kinds() -> &'static [UnitKind] {
    crate::web::templates::services::SPEC.kinds
}

fn with_statuses(
    with_status: Vec<(QuadletUnit, UnitStatus)>,
    all: Vec<QuadletUnit>,
) -> Vec<(QuadletUnit, Option<UnitStatus>)> {
    let mut statuses: HashMap<String, UnitStatus> = with_status
        .into_iter()
        .map(|(u, s)| (u.file_name, s))
        .collect();
    all.into_iter()
        .map(|u| {
            let status = statuses.remove(&u.file_name);
            (u, status)
        })
        .collect()
}

/// The machines a plan has to ask: those of the picks, and a copy's target.
fn keys_for(op: &Op, picks: &[Pick]) -> BTreeSet<String> {
    let mut keys: BTreeSet<String> = picks.iter().map(|p| p.machine.clone()).collect();
    if let Op::Copy { target } = op
        && !target.is_empty()
    {
        keys.insert(target.clone());
    }
    keys
}

/// Where a copy can go: this hub and every paired machine, with why one
/// can't take it now.
fn targets(state: &AppState, chosen: &str) -> Vec<Target> {
    let mut out = vec![Target {
        key: LOCAL_PLACE.to_string(),
        name: hub_name(),
        chosen: chosen == LOCAL_PLACE,
    }];
    out.extend(state.fleet.machines().into_iter().map(|m| Target {
        chosen: chosen == m.entry.id,
        key: m.entry.id,
        name: m.entry.name,
    }));
    out
}

/// Every folder on the machines involved, for the Move picker.
fn folders(sides: &HashMap<String, Side>) -> Vec<String> {
    let mut out: BTreeSet<String> = BTreeSet::new();
    for side in sides.values() {
        if let Ok(units) = &side.units {
            for (u, _) in units {
                let mut path = u.group.as_str();
                while !path.is_empty() {
                    out.insert(path.to_string());
                    path = path.rsplit_once('/').map_or("", |(parent, _)| parent);
                }
            }
        }
    }
    out.into_iter().collect()
}

#[derive(Deserialize)]
pub struct BulkForm {
    #[serde(default)]
    csrf_token: String,
    /// Blank from Check for newer tags, which isn't a submit button.
    #[serde(default)]
    action: String,
    /// The picked rows' keys, comma-separated (filled in by
    /// `frontend/bulk.js`).
    #[serde(default)]
    units: String,
    #[serde(default)]
    folder: String,
    #[serde(default)]
    target: String,
}

#[derive(Deserialize)]
pub struct PlanQuery {
    /// Answer with the steps alone: the picker changed, and the panel
    /// around it (with the field being typed in) stays.
    #[serde(default)]
    steps: Option<String>,
}

/// `POST /services/bulk/plan`: the plan for the bar's action, or for a
/// picker change inside it. Changes nothing, so it needs no CSRF token.
pub async fn plan_panel(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<PlanQuery>,
    Form(form): Form<BulkForm>,
) -> Markup {
    let Some(op) = Op::parse(&form.action, &form.folder, &form.target) else {
        return view::message("That isn't something the bar can do.");
    };
    let picks = picks(&form.units);
    if picks.is_empty() {
        return view::message("Pick at least one unit first.");
    }
    let sides = sides(&state, &keys_for(&op, &picks)).await;
    let plan = plan(&op, &picks, &sides);
    let csrf = crate::auth::csrf::current(&session)
        .await
        .unwrap_or_default();
    let groups = grouped(&plan, &sides);
    let view = PlanView {
        op: &op,
        units: &form.units,
        csrf: &csrf,
        groups: &groups,
        warnings: &plan.warnings,
        runnable: plan.runnable(),
        folders: &folders(&sides),
        targets: &match &op {
            Op::Copy { target } => targets(&state, target),
            _ => Vec::new(),
        },
    };
    if query.steps.is_some() {
        view::plan_steps(&view)
    } else {
        view::plan_panel(&view)
    }
}

/// The plan's steps under their machine's name, machines in the order
/// their first unit was picked.
fn grouped(plan: &Plan, sides: &HashMap<String, Side>) -> Vec<MachineSteps> {
    let mut out: Vec<(String, MachineSteps)> = Vec::new();
    for step in &plan.steps {
        let at = match out.iter().position(|(key, _)| key == &step.machine) {
            Some(at) => at,
            None => {
                let name = sides
                    .get(&step.machine)
                    .map_or_else(|| step.machine.clone(), |s| s.name.clone());
                out.push((step.machine.clone(), (name, Vec::new())));
                out.len() - 1
            }
        };
        out[at].1.1.push((step.file.clone(), step.verdict.clone()));
    }
    out.into_iter().map(|(_, steps)| steps).collect()
}

/// `POST /services/bulk`: carries out the plan as it stands now. Answers
/// with a one-line result for the bar (always 200 -- htmx drops other
/// bodies); the rows update themselves.
pub async fn run(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<BulkForm>,
) -> Response {
    if !crate::auth::csrf::verify(&session, &form.csrf_token).await {
        return view::result(0, 0, &[(String::new(), AppError::Csrf.user_message())], "")
            .into_response();
    }
    let Some(op) = Op::parse(&form.action, &form.folder, &form.target) else {
        return view::result(0, 0, &[(String::new(), "unknown action".into())], "").into_response();
    };
    if let Op::Move { folder } = &op
        && !naming::valid_group(folder)
    {
        let why = format!("'{folder}' isn't a folder name: use letters, digits, '_', '-', '.'");
        return view::result(0, 0, &[(String::new(), why)], "").into_response();
    }
    let picks = picks(&form.units);
    let sides = sides(&state, &keys_for(&op, &picks)).await;
    let plan = plan(&op, &picks, &sides);
    let skipped = plan.steps.len() - plan.runnable();
    let mut steps: Vec<&Step> = plan
        .steps
        .iter()
        .filter(|s| matches!(s.verdict, Verdict::Run(_)))
        .collect();
    if matches!(op, Op::Copy { .. }) {
        steps.sort_by_key(|s| {
            sides
                .get(&s.machine)
                .and_then(|side| side.unit(&s.file))
                .map_or(u8::MAX, |(u, _)| copy_rank(u.kind))
        });
    }
    let mut ok = 0;
    let mut failed: Vec<(String, String)> = Vec::new();
    let mut remote = false;
    for step in steps {
        remote |= step.machine != LOCAL_PLACE;
        match run_step(&state, &session, &form.csrf_token, &op, step, &sides).await {
            Ok(()) => ok += 1,
            Err(e) => {
                let on = sides
                    .get(&step.machine)
                    .map_or_else(|| step.machine.clone(), |s| s.name.clone());
                failed.push((format!("{} on {on}", step.file), e));
            }
        }
    }
    if let Op::Copy { target } = &op {
        remote |= target != LOCAL_PLACE;
    }
    let result = view::result(ok, skipped, &failed, op.done());
    if remote {
        ([("HX-Trigger", "machine-units-changed")], result).into_response()
    } else {
        result.into_response()
    }
}

async fn run_step(
    state: &AppState,
    session: &Session,
    csrf: &str,
    op: &Op,
    step: &Step,
    sides: &HashMap<String, Side>,
) -> Result<(), String> {
    let here = step.machine == LOCAL_PLACE;
    let message = |e: AppError| match e {
        AppError::Quadlet(q) if q.is_client_error() => q.to_string(),
        e => e.user_message(),
    };
    match op {
        Op::Act(action) if here => core::execute_action(state, session, &step.file, csrf, action.as_str())
            .await
            .map(|_| ())
            .map_err(|e| message(e.0)),
        Op::Act(action) => async {
            writable(state, &step.machine)?
                .machine()
                .act(&step.file, *action)
                .await
                .map(|_| ())
        }
        .await
        .map_err(message),
        Op::Move { folder } if here => core::move_unit(state, session, csrf, &step.file, folder)
            .await
            .map(|_| ())
            .map_err(message),
        Op::Move { folder } => async {
            let linked = writable(state, &step.machine)?;
            linked.machine().move_unit(&step.file, folder).await?;
            tracing::info!(machine = %linked.entry.name, file = %step.file, folder, "quadlet moved on another machine");
            Ok(())
        }
        .await
        .map_err(message),
        Op::Copy { target } => {
            let unit = sides
                .get(&step.machine)
                .and_then(|s| s.unit(&step.file))
                .map(|(u, _)| u)
                .ok_or_else(|| "it's gone".to_string())?;
            copy(state, session, csrf, step, unit, target, sides)
                .await
                .map_err(message)
        }
    }
}

/// Writes `unit` on `target`, with its environment variables when its
/// machine lets this hub read them.
async fn copy(
    state: &AppState,
    session: &Session,
    csrf: &str,
    step: &Step,
    unit: &QuadletUnit,
    target: &str,
    sides: &HashMap<String, Side>,
) -> Result<(), AppError> {
    let wants_env = matches!(unit.kind, UnitKind::Container | UnitKind::Build);
    let readable = sides.get(&step.machine).is_some_and(|s| s.env_readable);
    let env = if !wants_env || !readable {
        UnitEnv::default()
    } else if step.machine == LOCAL_PLACE {
        state.machine.unit_env(&unit.file_name).await?
    } else {
        writable(state, &step.machine)?
            .machine()
            .unit_env(&unit.file_name)
            .await?
    };
    let contents = copy_contents(unit, &env);
    if target == LOCAL_PLACE {
        let new = NewFile {
            kind: unit.kind,
            stem: naming::stem(&unit.file_name),
            file_name: &unit.file_name,
            group: &unit.group,
            contents: &contents,
            env: &env.vars,
        };
        create_here(state, session, csrf, &new).await?;
        tracing::info!(file = %unit.file_name, from = %step.machine, "quadlet copied to this hub");
        return Ok(());
    }
    let linked = writable(state, target)?;
    linked
        .machine()
        .create_unit(&unit.file_name, &unit.group, &contents, &env.vars)
        .await?;
    tracing::info!(machine = %linked.entry.name, file = %unit.file_name, "quadlet copied to another machine");
    Ok(())
}

/// The unit's text for its copy: without the line naming the environment
/// file where it came from, since the copy gets its own.
fn copy_contents(unit: &QuadletUnit, env: &UnitEnv) -> String {
    match &env.reference {
        Some(reference) => envfile::patch_environment_file(
            &unit.raw,
            unit.kind.primary_section(),
            reference,
            false,
        ),
        None => unit.raw.clone(),
    }
}

/// `POST /services/bulk/tags`: lists the registry tags of each picked
/// container's pinned image now. Reads only, but asks registries, so it
/// still wants the session's token.
pub async fn check_tags(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<BulkForm>,
) -> Markup {
    if !crate::auth::csrf::verify(&session, &form.csrf_token).await {
        return view::tags_failed(&[(String::new(), AppError::Csrf.user_message())]);
    }
    let picks = picks(&form.units);
    let keys: BTreeSet<String> = picks.iter().map(|p| p.machine.clone()).collect();
    let sides = sides(&state, &keys).await;
    let images = pinned_images(&picks, &sides);
    let tags = &state.image_tags;
    let checks = join_all(
        images
            .iter()
            .map(|image| async move { (image, tags.check_image(image).await) }),
    )
    .await;
    let mut newer: Vec<(String, String)> = Vec::new();
    let mut failed: Vec<(String, String)> = Vec::new();
    for (image, result) in checks {
        match result {
            Ok(candidates) => {
                if let Some(best) = candidates.last() {
                    newer.push((image.clone(), best.tag.clone()));
                }
            }
            Err(e) => failed.push((image.clone(), e)),
        }
    }
    let _ = state.events.send(DashboardEvent::ImageTagsChanged);
    if images.is_empty() {
        return view::message(
            "None of these run an image pinned to a version tag, so there's nothing to check.",
        );
    }
    view::tags_checked(images.len(), &newer, &failed)
}

/// Each picked container's image when it's pinned to a registry version
/// tag (the same test `imagetags::manager::pinned_images` uses), once each.
fn pinned_images(picks: &[Pick], sides: &HashMap<String, Side>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for pick in picks {
        let Some(side) = sides.get(&pick.machine) else {
            continue;
        };
        let Ok(all) = &side.units else { continue };
        let Some((unit, _)) = all.iter().find(|(u, _)| u.file_name == pick.file) else {
            continue;
        };
        if unit.kind != UnitKind::Container {
            continue;
        }
        let units: Vec<QuadletUnit> = all.iter().map(|(u, _)| u.clone()).collect();
        let builds = unit
            .section("Container")
            .and_then(|s| s.get("Image"))
            .is_some_and(|i| i.trim().ends_with(".build"));
        let Some(image) = refs::container_image(unit, &units).filter(|_| !builds) else {
            continue;
        };
        if versiontag::is_pinned(&image)
            && !image.starts_with("localhost/")
            && !out.contains(&image)
        {
            out.push(image);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn unit(group: &str, file: &str, raw: &str) -> QuadletUnit {
        crate::machine::UnitRecord {
            file_name: file.into(),
            group: group.into(),
            raw: raw.into(),
            status: None,
        }
        .into_unit(Path::new("/q"))
        .unwrap()
        .0
    }

    fn running(active: bool) -> Option<UnitStatus> {
        let mut s = UnitStatus::not_found();
        s.active_state = if active { "active" } else { "inactive" }.into();
        Some(s)
    }

    fn side(name: &str, units: Vec<(QuadletUnit, Option<UnitStatus>)>) -> Side {
        Side {
            name: name.into(),
            units: Ok(units),
            locked: None,
            env_readable: true,
            synced: Vec::new(),
        }
    }

    fn fleet() -> HashMap<String, Side> {
        let mut sides = HashMap::new();
        sides.insert(
            LOCAL_PLACE.to_string(),
            side(
                "hub (this hub)",
                vec![
                    (
                        unit(
                            "",
                            "web.container",
                            "[Container]\nImage=nginx:1.25\nPod=media.pod\n",
                        ),
                        running(true),
                    ),
                    (unit("media", "media.pod", "[Pod]\n"), running(true)),
                    (
                        unit(
                            "",
                            "db.container",
                            "[Container]\nImage=postgres\nVolume=data.volume:/var/lib/postgresql\n",
                        ),
                        running(false),
                    ),
                    (unit("", "data.volume", "[Volume]\n"), None),
                ],
            ),
        );
        sides.insert(
            "pi".to_string(),
            side(
                "pi",
                vec![(
                    unit("apps", "web.container", "[Container]\nImage=nginx\n"),
                    running(false),
                )],
            ),
        );
        let mut nas = side("nas", Vec::new());
        nas.units = Err("timed out".into());
        sides.insert("nas".to_string(), nas);
        let mut vps = side("vps", vec![(unit("", "data.volume", "[Volume]\n"), None)]);
        vps.locked = Some("This hub has read-only access to vps.".into());
        vps.env_readable = false;
        sides.insert("vps".to_string(), vps);
        sides
    }

    fn verdicts(plan: &Plan) -> Vec<(&str, &str, &Verdict)> {
        plan.steps
            .iter()
            .map(|s| (s.machine.as_str(), s.file.as_str(), &s.verdict))
            .collect()
    }

    fn run(s: &str) -> Verdict {
        Verdict::Run(s.into())
    }

    fn skip(s: &str) -> Verdict {
        Verdict::Skip(s.into())
    }

    #[test]
    fn row_keys_become_picks_once_each() {
        assert_eq!(
            picks("web.container, pi/web.container,,web.container"),
            vec![
                Pick {
                    machine: "local".into(),
                    file: "web.container".into()
                },
                Pick {
                    machine: "pi".into(),
                    file: "web.container".into()
                },
            ]
        );
    }

    #[test]
    fn the_bar_names_parse_into_ops() {
        assert_eq!(Op::parse("restart", "", ""), Some(Op::Act(Action::Restart)));
        assert_eq!(
            Op::parse("move", " /media/arr/ ", ""),
            Some(Op::Move {
                folder: "media/arr".into()
            })
        );
        assert_eq!(
            Op::parse("copy", "", "pi"),
            Some(Op::Copy {
                target: "pi".into()
            })
        );
        assert_eq!(Op::parse("delete", "", ""), None);
    }

    #[test]
    fn a_plan_skips_what_is_already_so_and_machines_that_cant_act() {
        let sides = fleet();
        let picked = picks(
            "web.container,db.container,pi/web.container,nas/app.container,vps/data.volume,gone/x.container",
        );
        let start = plan(&Op::Act(Action::Start), &picked, &sides);
        assert_eq!(
            verdicts(&start),
            vec![
                ("local", "web.container", &skip("already running")),
                ("local", "db.container", &run("start")),
                ("pi", "web.container", &run("start")),
                (
                    "nas",
                    "app.container",
                    &skip("nas isn't answering (timed out)")
                ),
                (
                    "vps",
                    "data.volume",
                    &skip("This hub has read-only access to vps.")
                ),
                (
                    "gone",
                    "x.container",
                    &skip("that machine isn't paired with this hub any more")
                ),
            ]
        );
        assert_eq!(start.runnable(), 2);
        let stop = plan(&Op::Act(Action::Stop), &picked[..3], &sides);
        assert_eq!(
            verdicts(&stop)
                .iter()
                .map(|v| v.2.clone())
                .collect::<Vec<_>>(),
            vec![
                run("stop"),
                skip("already stopped"),
                skip("already stopped")
            ]
        );
        let missing = plan(&Op::Act(Action::Restart), &picks("pi/db.container"), &sides);
        assert_eq!(
            missing.steps[0].verdict,
            skip("pi doesn't have it any more")
        );
    }

    #[test]
    fn a_move_plan_names_both_folders_and_keeps_out_of_git_sync() {
        let mut sides = fleet();
        sides.get_mut(LOCAL_PLACE).unwrap().synced = vec!["infra".into()];
        let picked = picks("web.container,media.pod,pi/web.container");
        let to_media = plan(
            &Op::Move {
                folder: "media".into(),
            },
            &picked,
            &sides,
        );
        assert_eq!(
            verdicts(&to_media)
                .iter()
                .map(|v| v.2.clone())
                .collect::<Vec<_>>(),
            vec![
                run("move from the top level to media/"),
                skip("already in media/"),
                run("move from apps/ to media/"),
            ]
        );
        let into_sync = plan(
            &Op::Move {
                folder: "infra/web".into(),
            },
            &picked[..1],
            &sides,
        );
        assert_eq!(
            into_sync.steps[0].verdict,
            skip("'infra' is a Git Sync folder")
        );
        let bad = plan(
            &Op::Move {
                folder: "../etc".into(),
            },
            &picked[..1],
            &sides,
        );
        assert!(
            matches!(&bad.steps[0].verdict, Verdict::Skip(w) if w.contains("isn't a folder name"))
        );
    }

    #[test]
    fn a_copy_plan_checks_the_target_and_warns_about_what_it_lacks() {
        let sides = fleet();
        let picked = picks("web.container,db.container,data.volume,pi/web.container");
        let to_pi = plan(
            &Op::Copy {
                target: "pi".into(),
            },
            &picked,
            &sides,
        );
        assert_eq!(
            verdicts(&to_pi)
                .iter()
                .map(|v| v.2.clone())
                .collect::<Vec<_>>(),
            vec![
                skip("pi already has one"),
                run("copy to pi"),
                run("copy to pi"),
                skip("already on pi"),
            ]
        );
        // db names data.volume, but it's being copied along.
        assert!(to_pi.warnings.is_empty(), "{:?}", to_pi.warnings);

        let db_alone = plan(
            &Op::Copy {
                target: "pi".into(),
            },
            &picks("db.container"),
            &sides,
        );
        assert_eq!(
            db_alone.warnings,
            vec![
                "db.container uses data.volume, which pi doesn't have. Pick it too, or add it there first."
            ]
        );

        let to_hub = plan(
            &Op::Copy {
                target: LOCAL_PLACE.into(),
            },
            &picks("pi/web.container"),
            &sides,
        );
        assert_eq!(
            to_hub.steps[0].verdict,
            skip("hub (this hub) already has one")
        );

        let read_only = plan(
            &Op::Copy {
                target: "vps".into(),
            },
            &picks("db.container"),
            &sides,
        );
        assert_eq!(
            read_only.steps[0].verdict,
            skip("This hub has read-only access to vps.")
        );
        let offline = plan(
            &Op::Copy {
                target: "nas".into(),
            },
            &picks("db.container"),
            &sides,
        );
        assert_eq!(
            offline.steps[0].verdict,
            skip("nas isn't answering (timed out)")
        );
        let unpicked = plan(
            &Op::Copy {
                target: String::new(),
            },
            &picks("db.container"),
            &sides,
        );
        assert_eq!(unpicked.steps[0].verdict, skip("pick a machine to copy to"));
    }

    #[test]
    fn a_copy_from_a_machine_whose_env_cant_be_read_says_so() {
        let mut sides = fleet();
        sides.get_mut("pi").unwrap().env_readable = false;
        sides.get_mut("pi").unwrap().units = Ok(vec![(
            unit("apps", "api.container", "[Container]\nImage=api\n"),
            running(true),
        )]);
        let plan = plan(
            &Op::Copy {
                target: LOCAL_PLACE.into(),
            },
            &picks("pi/api.container"),
            &sides,
        );
        assert_eq!(
            plan.steps[0].verdict,
            run("copy to hub (this hub), into apps/")
        );
        assert_eq!(
            plan.warnings,
            vec![
                "api.container's environment variables stay behind: this hub can't read them on pi."
            ]
        );
    }

    #[test]
    fn a_unit_names_the_quadlets_it_needs() {
        let u = unit(
            "",
            "app.container",
            "[Container]\nImage=app.build\nPod=media.pod\nNetwork=lan.network\nNetwork=host\nVolume=data.volume:/data\nVolume=/srv:/srv\n",
        );
        assert_eq!(
            named_units(&u),
            vec!["app.build", "media.pod", "lan.network", "data.volume"]
        );
    }

    #[test]
    fn a_copy_drops_the_old_environment_file_line() {
        let u = unit(
            "",
            "web.container",
            "[Container]\nImage=nginx\nEnvironmentFile=%h/q/env/web.env\nEnvironmentFile=/etc/extra.env\n",
        );
        let env = UnitEnv {
            vars: vec![("A".into(), "1".into())],
            reference: Some("%h/q/env/web.env".into()),
        };
        assert_eq!(
            copy_contents(&u, &env),
            "[Container]\nImage=nginx\nEnvironmentFile=/etc/extra.env\n"
        );
        assert_eq!(copy_contents(&u, &UnitEnv::default()), u.raw);
    }

    #[test]
    fn copies_are_written_dependencies_first() {
        let mut kinds = [
            UnitKind::Container,
            UnitKind::Pod,
            UnitKind::Volume,
            UnitKind::Network,
        ];
        kinds.sort_by_key(|k| copy_rank(*k));
        assert_eq!(
            kinds,
            [
                UnitKind::Network,
                UnitKind::Volume,
                UnitKind::Pod,
                UnitKind::Container
            ]
        );
    }

    #[test]
    fn the_move_picker_offers_every_folder_and_its_parents() {
        let sides = fleet();
        assert_eq!(folders(&sides), vec!["apps", "media"]);
    }

    #[test]
    fn only_pinned_registry_images_are_checked() {
        let mut sides = HashMap::new();
        sides.insert(
            LOCAL_PLACE.to_string(),
            side(
                "hub",
                vec![
                    (
                        unit("", "a.container", "[Container]\nImage=nginx:1.25\n"),
                        None,
                    ),
                    (
                        unit("", "b.container", "[Container]\nImage=nginx:latest\n"),
                        None,
                    ),
                    (
                        unit("", "c.container", "[Container]\nImage=localhost/me:1.0\n"),
                        None,
                    ),
                    (
                        unit("", "d.container", "[Container]\nImage=nginx:1.25\n"),
                        None,
                    ),
                ],
            ),
        );
        let picked = picks("a.container,b.container,c.container,d.container");
        assert_eq!(pinned_images(&picked, &sides), vec!["nginx:1.25"]);
    }
}
