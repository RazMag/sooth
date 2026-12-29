//! What is asked of the machine when someone looks at one unit: what systemd has of it,
//! and whether it starts by itself.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::header;
use axum::response::IntoResponse;
use host::check::Loaded;
use host::journal::last_words;
use host::model::{LiveUnit, Snapshot, with_drop_ins};
use quadlet::{FileName, Unit, UnitKind};

use crate::App;
use crate::api;
use crate::beside::{bad, not_edited};
use crate::error::ApiError;
use crate::types::{AtBoot, FileText, Generated, SetAtBoot, Suggestion, UnitLook};
use crate::units::{Address, find};

/// The last words are among so many lines, even if systemd says a lot after them.
const LINES: u32 = 50;

/// `GET …/units/{file}/look`: whether it starts at boot, and why it failed.
pub(crate) async fn look(
    State(app): State<Arc<App>>,
    address: Address,
) -> Result<impl IntoResponse, ApiError> {
    let (machine, live) = find(&app, &address)?;
    let details = machine.systemd()?.details(&live.service).await?;
    let snapshot = machine.snapshot();
    let pod = pod(&snapshot, &live);
    let with_pod =
        pod.is_some_and(|pod| details.wanted_by.iter().any(|w| w == pod.service.as_str()));
    let failed = details.result != "success";
    let said = if failed {
        // Without the log there is still the result.
        let log = machine.transport()?.logs(&live.service, LINES).await;
        log.ok()
            .and_then(|log| last_words(&log).map(str::to_string))
    } else {
        None
    };
    let look = UnitLook {
        at_boot: match (details.starts_at_boot, with_pod) {
            (true, _) => AtBoot::Yes,
            (_, true) => AtBoot::WithPod,
            _ => AtBoot::No,
        },
        since: details.since.map(|since| since / 1000),
        result: failed.then_some(details.result),
        said,
    };
    // A log can have anything in it.
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(look)))
}

fn pod<'a>(snapshot: &'a Snapshot, live: &LiveUnit) -> Option<&'a LiveUnit> {
    let pod = FileName::parse(live.whole.get("Pod")?).ok()?;
    snapshot.units.get(&pod).map(|pod| &**pod)
}

/// `GET …/units/{file}/generated`: the service that podman made of it.
pub(crate) async fn generated(
    State(app): State<Arc<App>>,
    address: Address,
) -> Result<impl IntoResponse, ApiError> {
    let (machine, live) = find(&app, &address)?;
    let generated = match machine.files()?.loaded(&live.service).await? {
        Loaded::Service(text) => Generated {
            text: Some(text),
            said: Vec::new(),
        },
        Loaded::Missing(said) => Generated {
            text: None,
            said: about(live.unit.name.as_str(), said),
        },
    };
    // It has what the quadlet has, and that can be passwords.
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(generated)))
}

/// What podman says about this file. If it names none, all of it: it may have stopped at
/// another one.
fn about(file: &str, said: Vec<String>) -> Vec<String> {
    let (mine, others): (Vec<_>, Vec<_>) = said.into_iter().partition(|said| said.contains(file));
    if mine.is_empty() { others } else { mine }
}

/// `POST …/units/{file}/boot`: the quadlet that starts at boot, or doesn't. It's for the
/// editor: nothing is written before someone has seen it.
pub(crate) async fn at_boot(
    State(app): State<Arc<App>>,
    address: Address,
    api::Json(SetAtBoot { on }): api::Json<SetAtBoot>,
) -> Result<impl IntoResponse, ApiError> {
    let (machine, live) = find(&app, &address)?;
    let suggested = suggest(&machine.snapshot(), &live, on)?;
    let headers = [(header::CACHE_CONTROL, "no-store")];
    Ok((headers, Json(suggested)))
}

fn suggest(snapshot: &Snapshot, live: &LiveUnit, on: bool) -> Result<Suggestion, ApiError> {
    let file = &live.unit.name;
    if !matches!(
        file.kind(),
        UnitKind::Container | UnitKind::Pod | UnitKind::Kube
    ) {
        return Err(bad(format!("{file} is made when something needs it")));
    }
    if file.stem().ends_with('@') {
        return Err(bad(format!(
            "{file} is a template, which doesn't run itself"
        )));
    }
    let mut unit = Unit::clone(&live.unit);
    unit.file.set_starts_at_boot(on).map_err(not_edited)?;
    let FileText { text, hash, .. } = FileText::from(&live.unit.file);
    let suggested = unit.file.to_string();
    let whole = with_drop_ins(&unit, &live.drop_ins, &snapshot.folder.drop_ins);
    if whole.file.starts_at_boot() != on {
        return Err(bad(format!(
            "a drop-in of {file} decides that, so change it there"
        )));
    }
    if suggested == text {
        return Err(bad(format!("{file} says so already")));
    }
    Ok(Suggestion {
        text,
        hash,
        suggested,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::snapshot;

    #[test]
    fn starting_at_boot_is_only_suggested() {
        let app = "[Container]\nImage=quay.io/x\n";
        let install = "\n[Install]\nWantedBy=default.target\n";
        let booted = format!("{app}{install}");
        let s = snapshot(&[
            ("", "app.container", app),
            ("", "on.container", &booted),
            ("", "always.container", app),
            ("", "always.container.d/a.conf", install),
            ("", "a@.container", app),
            ("", "data.volume", "[Volume]\n"),
        ]);
        let ask = |file: &str, on| {
            let live = &s.units[&FileName::parse(file).unwrap()];
            suggest(&s, live, on).map(|s| s.suggested)
        };
        assert_eq!(ask("app.container", true).unwrap(), booted);
        assert_eq!(ask("on.container", false).unwrap(), app);
        for (file, on) in [
            ("app.container", false),
            ("on.container", true),
            ("always.container", false),
            ("always.container", true),
            ("a@.container", true),
            ("data.volume", true),
        ] {
            // The drop-in has it already, so a line of its own is harmless.
            let fine = file == "always.container" && on;
            assert_eq!(ask(file, on).is_ok(), fine, "{file} {on}");
        }
    }

    #[test]
    fn complaints_about_this_file_come_first() {
        let said = |all: &[&str]| all.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        let all = said(&["a.container: bad", "b.container: worse"]);
        assert_eq!(about("b.container", all.clone()), ["b.container: worse"]);
        assert_eq!(about("c.container", all).len(), 2);
    }
}
