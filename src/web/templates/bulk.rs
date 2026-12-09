//! The Services bulk bar's plan panel and result lines
//! (`handlers::bulk`, `frontend/bulk.js`).

use maud::{Markup, html};

use super::{Icon, icon};
use crate::machine::Action;
use crate::web::handlers::bulk::{MachineSteps, Op, Verdict};

/// A machine a copy can go to.
pub struct Target {
    pub key: String,
    pub name: String,
    pub chosen: bool,
}

pub struct PlanView<'a> {
    pub op: &'a Op,
    /// The picked rows' keys, as the bar sent them.
    pub units: &'a str,
    pub csrf: &'a str,
    /// Each machine's name with its picked units and what happens to them.
    pub groups: &'a [MachineSteps],
    pub warnings: &'a [String],
    pub runnable: usize,
    /// The folders on the machines involved, for Move's suggestions.
    pub folders: &'a [String],
    /// Copy's choices.
    pub targets: &'a [Target],
}

fn units(n: usize) -> String {
    if n == 1 {
        "1 unit".to_string()
    } else {
        format!("{n} units")
    }
}

fn heading(op: &Op, picked: usize) -> String {
    let n = units(picked);
    match op {
        Op::Act(Action::Start) => format!("Start {n}"),
        Op::Act(Action::Stop) => format!("Stop {n}"),
        Op::Act(Action::Restart) => format!("Restart {n}"),
        Op::Move { .. } => format!("Move {n} to a folder"),
        Op::Copy { .. } => format!("Copy {n} to another machine"),
    }
}

/// The run button's words.
fn verb(op: &Op) -> &'static str {
    match op {
        Op::Act(Action::Start) => "Start",
        Op::Act(Action::Stop) => "Stop",
        Op::Act(Action::Restart) => "Restart",
        Op::Move { .. } => "Move",
        Op::Copy { .. } => "Copy",
    }
}

/// The whole panel: heading, the picker Move or Copy needs, and the steps.
/// A picker change re-asks for the steps alone (`?steps=1`), so the field
/// being typed in stays put.
pub fn plan_panel(v: &PlanView) -> Markup {
    let picked: usize = v.groups.iter().map(|(_, steps)| steps.len()).sum();
    let refresh = "/services/bulk/plan?steps=1";
    html! {
        form #bulk-plan-form .bulk-plan-card hx-post="/services/bulk" hx-target="#bulk-result" hx-swap="innerHTML" {
            (super::csrf_input(v.csrf))
            input type="hidden" name="action" value=(v.op.action());
            input type="hidden" name="units" value=(v.units);
            div.bulk-plan-head {
                strong { (heading(v.op, picked)) }
                button.btn.btn-sm.btn-ghost.btn-icon type="button" data-bulk-cancel aria-label="Close the plan" { (icon(Icon::X)) }
            }
            @match v.op {
                Op::Move { folder } => {
                    label.bulk-plan-pick {
                        span { "Folder" }
                        input.input.input-sm type="text" name="folder" value=(folder)
                            list="bulk-folders" placeholder="blank for the top level" autocomplete="off"
                            hx-post=(refresh) hx-trigger="input changed delay:300ms, change"
                            hx-target="#bulk-plan-steps" hx-swap="outerHTML";
                        datalist #bulk-folders {
                            @for f in v.folders { option value=(f) {} }
                        }
                    }
                }
                Op::Copy { .. } => {
                    label.bulk-plan-pick {
                        span { "Copy to" }
                        select.input.input-sm name="target"
                            hx-post=(refresh) hx-trigger="change"
                            hx-target="#bulk-plan-steps" hx-swap="outerHTML" {
                            option value="" selected[!v.targets.iter().any(|t| t.chosen)] { "Pick a machine" }
                            @for t in v.targets {
                                option value=(t.key) selected[t.chosen] { (t.name) }
                            }
                        }
                    }
                }
                Op::Act(_) => {}
            }
            (plan_steps(v))
        }
    }
}

/// The steps under their machines, any warnings, and Run.
pub fn plan_steps(v: &PlanView) -> Markup {
    let skipped: usize = v
        .groups
        .iter()
        .flat_map(|(_, steps)| steps)
        .filter(|(_, verdict)| matches!(verdict, Verdict::Skip(_)))
        .count();
    html! {
        div #bulk-plan-steps .bulk-plan-steps {
            @for (machine, steps) in v.groups {
                div.bulk-plan-machine {
                    div.bulk-plan-machine-name { (machine) }
                    ul {
                        @for (file, verdict) in steps {
                            @match verdict {
                                Verdict::Run(what) => li.plan-run {
                                    (icon(Icon::Check)) code { (file) } span { (what) }
                                },
                                Verdict::Skip(why) => li.plan-skip {
                                    (icon(Icon::X)) code { (file) } span { "skipped: " (why) }
                                },
                            }
                        }
                    }
                }
            }
            @if !v.warnings.is_empty() {
                ul.bulk-plan-warnings {
                    @for w in v.warnings { li { (icon(Icon::Info)) span { (w) } } }
                }
            }
            @if matches!(v.op, Op::Copy { .. }) && v.runnable > 0 {
                p.muted.bulk-plan-note { "Copies are written but not started." }
            }
            div.bulk-plan-actions {
                button.btn.btn-sm.btn-primary type="submit" disabled[v.runnable == 0] {
                    (verb(v.op)) " " (units(v.runnable))
                }
                button.btn.btn-sm.btn-ghost type="button" data-bulk-cancel { "Cancel" }
                @if skipped > 0 {
                    span.muted { (skipped) " skipped" }
                }
            }
        }
    }
}

/// A one-line answer in place of a plan.
pub fn message(text: &str) -> Markup {
    html! { span { (text) } }
}

/// The bar's one-line answer after Run: "Restarted 2 units." plus how many
/// the plan skipped and any that failed.
pub fn result(ok: usize, skipped: usize, failed: &[(String, String)], done: &str) -> Markup {
    html! {
        @if ok > 0 {
            span { (done) " " (units(ok)) "." }
        }
        @if skipped > 0 {
            span.muted { " " (skipped) " skipped." }
        }
        @if ok == 0 && skipped == 0 && failed.is_empty() {
            span { "Nothing to do." }
        }
        @for (name, err) in failed {
            span.bulk-error { " " @if !name.is_empty() { strong { (name) } ": " } (err) }
        }
    }
}

/// "Check for newer tags" done: how many images were listed, which have a
/// newer tag, and which couldn't be listed.
pub fn tags_checked(
    checked: usize,
    newer: &[(String, String)],
    failed: &[(String, String)],
) -> Markup {
    let images = if checked == 1 {
        "1 image".to_string()
    } else {
        format!("{checked} images")
    };
    html! {
        span {
            "Checked " (images) ". "
            @if newer.is_empty() {
                "Nothing newer."
            } @else {
                @for (i, (image, tag)) in newer.iter().enumerate() {
                    @if i > 0 { ", " }
                    code { (image) } " → " strong { (tag) }
                }
                "."
            }
        }
        (tags_failed(failed))
    }
}

/// The failures of a tag check.
pub fn tags_failed(failed: &[(String, String)]) -> Markup {
    html! {
        @for (image, err) in failed {
            span.bulk-error { " " @if !image.is_empty() { "Couldn't list " strong { (image) } ": " } (err) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view<'a>(
        op: &'a Op,
        groups: &'a [MachineSteps],
        targets: &'a [Target],
        runnable: usize,
    ) -> PlanView<'a> {
        PlanView {
            op,
            units: "web.container,pi/web.container",
            csrf: "tok",
            groups,
            warnings: &[],
            runnable,
            folders: &[],
            targets,
        }
    }

    #[test]
    fn a_plan_lists_each_machines_steps_and_runs_only_what_it_can() {
        let op = Op::Act(Action::Restart);
        let groups = vec![
            (
                "hub (this hub)".to_string(),
                vec![("web.container".to_string(), Verdict::Run("restart".into()))],
            ),
            (
                "pi".to_string(),
                vec![(
                    "web.container".to_string(),
                    Verdict::Skip("pi isn't answering (timed out)".into()),
                )],
            ),
        ];
        let html = plan_panel(&view(&op, &groups, &[], 1)).into_string();
        assert!(html.contains("Restart 2 units"));
        assert!(html.contains(r#"name="units" value="web.container,pi/web.container""#));
        assert!(html.contains("hub (this hub)"));
        assert!(
            html.contains("skipped: pi isn&#39;t answering (timed out)")
                || html.contains("skipped: pi isn't answering (timed out)")
        );
        assert!(html.contains("Restart 1 unit<"));
        assert!(html.contains("1 skipped"));

        let none = plan_steps(&view(&op, &groups, &[], 0)).into_string();
        assert!(none.contains("disabled"), "{none}");
    }

    #[test]
    fn copy_offers_the_machines_and_says_copies_dont_start() {
        let op = Op::Copy {
            target: "pi".into(),
        };
        let targets = vec![
            Target {
                key: "local".into(),
                name: "hub (this hub)".into(),
                chosen: false,
            },
            Target {
                key: "pi".into(),
                name: "pi".into(),
                chosen: true,
            },
        ];
        let groups = vec![(
            "hub (this hub)".to_string(),
            vec![(
                "db.container".to_string(),
                Verdict::Run("copy to pi".into()),
            )],
        )];
        let html = plan_panel(&view(&op, &groups, &targets, 1)).into_string();
        assert!(
            html.contains(r#"<option value="pi" selected>pi</option>"#),
            "{html}"
        );
        assert!(html.contains("Copies are written but not started."));
        assert!(html.contains(r#"hx-post="/services/bulk/plan?steps=1""#));
    }

    #[test]
    fn the_result_line_counts_done_skipped_and_failed() {
        let html = result(
            2,
            1,
            &[("db.container on pi".into(), "timed out".into())],
            "Restarted",
        )
        .into_string();
        assert!(html.contains("Restarted 2 units."));
        assert!(html.contains("1 skipped."));
        assert!(html.contains("<strong>db.container on pi</strong>: timed out"));
        assert!(
            result(0, 0, &[], "Moved")
                .into_string()
                .contains("Nothing to do.")
        );
    }

    #[test]
    fn a_tag_check_names_the_newer_tags() {
        let html = tags_checked(
            2,
            &[("nginx:1.25".into(), "1.27".into())],
            &[("ghcr.io/me/app:1.0".into(), "unauthorized".into())],
        )
        .into_string();
        assert!(html.contains("Checked 2 images."));
        assert!(html.contains("<code>nginx:1.25</code> → <strong>1.27</strong>"));
        assert!(html.contains("Couldn&#39;t list") || html.contains("Couldn't list"));
    }
}
