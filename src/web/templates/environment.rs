use std::collections::BTreeMap;

use maud::{Markup, html};

use super::generic::LOCAL_PLACE;
use super::{BannerKind, Icon, NavItem, banner, csrf_input, icon, page_header, shell};
use crate::health::Health;
use crate::hostenv::EnvVar;
use crate::web::handlers::hostenv_fleet::{Agreement, Cell, Column, Report, Row};
use crate::web::handlers::secrets_fleet::Choice;

/// The page's machines part, once the hub has other machines.
pub struct FleetView<'a> {
    pub columns: &'a [Column],
    pub rows: &'a [Row],
    /// What the add form's "Set on" can pick.
    pub choices: &'a [Choice],
    /// The keys ticked there.
    pub ticked: &'a [String],
}

/// Parameters for [`page`]. Grouped into a struct once `health` pushed the
/// plain argument list past clippy's `too_many_arguments` threshold.
pub struct EnvironmentPage<'a> {
    pub csrf: &'a str,
    pub configured: &'a [EnvVar],
    pub live: &'a [(String, String)],
    pub managed_file: &'a str,
    pub prefill: Option<(&'a str, &'a str)>,
    pub notice: Option<&'a str>,
    /// What a change on other machines did, one line per machine.
    pub report: Option<Markup>,
    pub error: Option<&'a str>,
    pub fleet: Option<FleetView<'a>>,
    pub health: Health,
}

/// The Environment page: an "add variable" form, the variables sooth manages
/// (editable), and any others configured under `~/.config/environment.d/`
/// (read-only). The inherited base environment is intentionally not shown.
pub fn page(p: EnvironmentPage<'_>) -> Markup {
    let EnvironmentPage {
        csrf,
        configured,
        live,
        managed_file,
        prefill,
        notice,
        report,
        error,
        fleet,
        health,
    } = p;
    let (pf_name, pf_value) = prefill.unwrap_or(("", ""));
    let managed: Vec<&EnvVar> = configured.iter().filter(|v| v.managed).collect();
    let external: Vec<&EnvVar> = configured.iter().filter(|v| !v.managed).collect();

    let body = html! {
        (page_header("Environment", html! {}))
        (super::config_tabs(NavItem::Environment))
        p.page-meta {
            "Host variables the systemd user manager passes to the quadlet generator. "
            "Reference any of them in a quadlet file as " code { "${NAME}" }
            " — it is expanded when the unit is (re)loaded."
        }

        @if let Some(msg) = notice { (banner(BannerKind::Success, msg)) }
        @if let Some(msg) = report { div.banner.banner-success { (msg) } }
        @if let Some(msg) = error { (banner(BannerKind::Error, msg)) }

        form.card #env-add method="post" action="/environment" {
            (csrf_input(csrf))
            div.field {
                label for="env-name" { "Name" }
                input.input #env-name type="text" name="name" value=(pf_name)
                    autocomplete="off" autocapitalize="off" spellcheck="false"
                    placeholder="app_path" required;
            }
            div.field {
                label for="env-value" { "Value" }
                input.input #env-value type="text" name="value" value=(pf_value)
                    autocomplete="off" spellcheck="false" placeholder="/srv/app";
            }
            @if let Some(f) = &fleet { (place_choices(f)) }
            button.btn.btn-primary type="submit" {
                @if fleet.is_some() { "Set variable" } @else { "Add variable" }
            }
        }

        @if let Some(f) = &fleet { (matrix(csrf, f)) }

        h2 { @if fleet.is_some() { "Managed by Sooth on this hub" } @else { "Managed by Sooth" } }
        @if managed.is_empty() {
            p.empty { "No variables set yet — add one above." }
        } @else {
            div.table-wrap {
                table.data-table {
                    thead { tr { th { "Reference" } th { "Value" } th {} } }
                    tbody {
                        @for v in &managed {
                            tr {
                                td { code { "${" (v.name) "}" } }
                                td { (value_cell(v, live)) }
                                td {
                                    form.inline-form method="post" action="/environment/delete"
                                        onsubmit="return confirm('Remove this variable?')" {
                                        (csrf_input(csrf))
                                        input type="hidden" name="name" value=(v.name);
                                        button.btn.btn-danger.btn-sm type="submit" { "Remove" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        @if !external.is_empty() {
            h2 { "Set elsewhere" }
            p.page-meta {
                "Defined in another file under " code { "~/.config/environment.d/" }
                " — edit that file directly."
            }
            div.table-wrap {
                table.data-table {
                    thead { tr { th { "Reference" } th { "Value" } th { "File" } } }
                    tbody {
                        @for v in &external {
                            tr {
                                td { code { "${" (v.name) "}" } }
                                td { (value_cell(v, live)) }
                                td { (v.source) }
                            }
                        }
                    }
                }
            }
        }

        p.field-hint {
            "Stored in " code { (managed_file) } ". Changes are applied to the running user "
            "manager immediately and re-read on your next login."
        }
    };
    shell(
        "Environment",
        Some(NavItem::Environment),
        Some(health),
        body,
    )
}

/// The "N host variables missing" row for a git-sync card (see
/// `gitsync::rows`) -- the `${NAME}` analogue of `secrets::missing_row`.
/// Each name links to the Environment page with the add form prefilled.
pub fn missing_row(missing: &BTreeMap<String, Vec<String>>) -> Markup {
    html! {
        @if !missing.is_empty() {
            tr {
                td { "Host variables" }
                td {
                    span.badge.badge-warn { (missing.len()) " missing" }
                    " "
                    @for (i, (name, users)) in missing.iter().enumerate() {
                        @if i > 0 { ", " }
                        a href={"/environment?name=" (name)} title={"Used by " (users.join(", "))} {
                            code { "${" (name) "}" }
                        }
                    }
                }
            }
        }
    }
}

/// "Set on" checkboxes (`place-<key>`, as on the New unit form): this hub
/// and each machine, those that can't be changed now disabled.
fn place_choices(f: &FleetView) -> Markup {
    html! {
        fieldset.field.place-on {
            legend { "Set on" }
            input type="hidden" name="places_shown" value="1";
            div.place-choices {
                @for c in f.choices {
                    label.place-choice title=[c.blocked.as_deref()] {
                        input type="checkbox" name={"place-" (c.key)} value="1"
                            id={"env-place-" (c.key)}
                            checked[c.blocked.is_none() && f.ticked.contains(&c.key)]
                            disabled[c.blocked.is_some()];
                        span { (c.name) }
                        @if let Some(why) = &c.blocked { span.muted { " (" (why) ")" } }
                    }
                }
            }
        }
    }
}

/// Each variable across machines: a row per `${NAME}` configured or used
/// on any machine, how the values compare, and its value on each machine.
fn matrix(csrf: &str, f: &FleetView) -> Markup {
    html! {
        h2 { "On each machine" }
        p.page-meta {
            "Each variable's value on every machine, and where a unit needs one that isn't set. "
            "Only variables set or used somewhere are shown."
        }
        @if f.rows.is_empty() {
            p.empty { "No host variables set or used on any machine." }
        } @else {
            div.table-wrap {
                table.data-table.env-table.presence-table {
                    thead {
                        tr {
                            th { "Reference" }
                            th { "Across machines" }
                            @for c in f.columns { th { (c.name) } }
                            th {}
                        }
                    }
                    tbody {
                        @for row in f.rows {
                            tr id={"env-row-" (row.name)} {
                                td { code { "${" (row.name) "}" } }
                                td { (agreement(row, f.columns)) }
                                @for (cell, col) in row.cells.iter().zip(f.columns) {
                                    td { (cell_markup(csrf, &row.name, cell, col, f.choices)) }
                                }
                                td.env-row-actions {
                                    form.inline-form method="get" action="/environment#env-add" {
                                        input type="hidden" name="name" value=(row.name);
                                        @if let Some(v) = row.common_value() {
                                            input type="hidden" name="value" value=(v);
                                        }
                                        input type="hidden" name="on" value=(row.suggested(f.columns).join(","));
                                        button.btn.btn-sm type="submit" { "Set on…" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// "Same on all", "N different values", and where it's missing.
fn agreement(row: &Row, columns: &[Column]) -> Markup {
    let missing = row.missing_on(columns);
    let everywhere = row.cells.iter().all(|c| matches!(c, Cell::Value { .. }));
    html! {
        @match row.agreement() {
            Agreement::Same => span.presence.presence-set {
                (icon(Icon::Check))
                span { @if everywhere { "same on all" } @else { "same where set" } }
            },
            Agreement::Different(n) => span.presence.presence-queued { (n) " different values" },
            Agreement::Unset => span.presence.presence-absent { "not set" },
        }
        @if !missing.is_empty() {
            div.cell-secondary.bulk-error { "missing on " (missing.join(", ")) }
        }
    }
}

fn users_title(prefix: &str, users: &[String]) -> String {
    if users.is_empty() {
        "Not used there".to_string()
    } else {
        format!("{prefix} {}", users.join(", "))
    }
}

/// One cell: the value there, and Remove when sooth set it and the hub may
/// change that machine now.
fn cell_markup(csrf: &str, name: &str, cell: &Cell, col: &Column, choices: &[Choice]) -> Markup {
    let may_change = choices
        .iter()
        .any(|c| c.key == col.key && c.blocked.is_none());
    html! {
        @match cell {
            Cell::Value { value, pending, managed, users } => {
                span title=(users_title("Used by", users)) {
                    @if value.is_empty() { span.muted { "(empty)" } } @else { code { (value) } }
                }
                @if *pending {
                    " "
                    span.chip.chip-muted title="Not in the running manager yet — applies on the next login there" { "pending" }
                }
                @if *managed && may_change {
                    " "
                    form.inline-form method="post" action="/environment/delete"
                        onsubmit="return confirm('Remove this variable there? Units there using it get an empty value at their next reload.')" {
                        (csrf_input(csrf))
                        input type="hidden" name="name" value=(name);
                        @if col.key != LOCAL_PLACE { input type="hidden" name="place" value=(col.key); }
                        button.btn-icon.btn-icon-sm.btn-icon-danger type="submit"
                            aria-label={"Remove ${" (name) "} on " (col.name)}
                            title="Remove it there" {
                            (icon(Icon::Trash))
                        }
                    }
                }
            },
            Cell::Missing { users } => span.presence.presence-missing title=(users_title("Needed by", users)) {
                (icon(Icon::X)) span { "missing" }
            },
            Cell::Absent => span.presence.presence-absent title="Not set and not used there" { "—" },
            Cell::Unknown(why) => span.presence.presence-unknown title={"Couldn't ask: " (why)} { "unknown" },
        }
    }
}

/// What a change on several machines did, one line per machine.
pub fn report_summary(r: &Report) -> Markup {
    html! {
        code { "${" (r.name) "}" } ": "
        @for (i, o) in r.outcomes.iter().enumerate() {
            @if i > 0 { "; " }
            strong { (o.machine) } " "
            @match &o.result {
                Ok(what) => (what),
                Err(why) => span.bulk-error { "failed: " (why) },
            }
        }
        "."
    }
}

/// The same as plain text, for the form's error banner.
pub fn report_text(r: &Report) -> String {
    let lines: Vec<String> = r
        .outcomes
        .iter()
        .map(|o| match &o.result {
            Ok(what) => format!("{} {what}", o.machine),
            Err(why) => format!("{} failed: {why}", o.machine),
        })
        .collect();
    format!("${{{}}}: {}.", r.name, lines.join("; "))
}

/// The value column: the live manager value when it has one, otherwise the
/// value from the file with a "pending" marker. When the two disagree, both
/// are shown so a stale live value is obvious.
fn value_cell(v: &EnvVar, live: &[(String, String)]) -> Markup {
    let live_val = live
        .iter()
        .find(|(k, _)| *k == v.name)
        .map(|(_, val)| val.as_str());
    html! {
        @match live_val {
            Some(val) if val == v.value => { @if val.is_empty() { span.muted { "—" } } @else { code { (val) } } }
            Some(val) => {
                @if val.is_empty() { span.muted { "—" } } @else { code { (val) } }
                div.cell-secondary { "file: " (v.value) }
            }
            None => {
                @if v.value.is_empty() { span.muted { "—" } } @else { code { (v.value) } }
                " "
                span.chip.chip-muted title="Not in the running manager yet — applies on next login" { "pending" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_row_links_each_name_or_renders_nothing() {
        assert!(missing_row(&BTreeMap::new()).into_string().is_empty());
        let missing = BTreeMap::from([("TAG".to_string(), vec!["web.container".to_string()])]);
        let html = missing_row(&missing).into_string();
        assert!(html.contains("1 missing"));
        assert!(html.contains("/environment?name=TAG"));
        assert!(html.contains("Used by web.container"));
    }

    fn page_with(fleet: Option<FleetView>) -> String {
        page(EnvironmentPage {
            csrf: "tok",
            configured: &[],
            live: &[],
            managed_file: "/f",
            prefill: None,
            notice: None,
            report: None,
            error: None,
            fleet,
            health: Health::default(),
        })
        .into_string()
    }

    #[test]
    fn the_matrix_compares_values_and_acts_only_where_it_may() {
        use crate::hostenv::HostVar;
        use crate::web::handlers::hostenv_fleet::matrix;
        let var = |name: &str, value: Option<&str>, users: &[&str]| HostVar {
            name: name.into(),
            file: value.map(str::to_string),
            managed: true,
            live: value.map(str::to_string),
            used_by: users.iter().map(|s| s.to_string()).collect(),
        };
        let column = |key: &str, vars| Column {
            key: key.into(),
            name: key.into(),
            answer: Ok(vars),
        };
        let columns = vec![
            column("local", vec![var("TAG", Some("1.2"), &[])]),
            column("pi", vec![var("TAG", Some("1.3"), &["web.container"])]),
            column("nas", vec![var("TAG", None, &["web.container"])]),
        ];
        let rows = matrix(&columns);
        let choice = |key: &str, blocked: Option<&str>| Choice {
            key: key.into(),
            name: key.into(),
            note: None,
            blocked: blocked.map(str::to_string),
        };
        let choices = vec![
            choice("local", None),
            choice("pi", None),
            choice("nas", Some("not answering")),
        ];
        let ticked = vec!["local".to_string()];
        let html = page_with(Some(FleetView {
            columns: &columns,
            rows: &rows,
            choices: &choices,
            ticked: &ticked,
        }));
        assert!(html.contains("On each machine"));
        assert!(html.contains("2 different values"));
        assert!(html.contains("missing on nas"));
        // Remove on the hub (no place) and on pi, never for nas.
        assert!(html.contains(r#"aria-label="Remove ${TAG} on local""#));
        assert!(html.contains(r#"name="place" value="pi""#));
        assert!(!html.contains(r#"name="place" value="nas""#));
        // "Set on…" ticks where it's missing.
        assert!(html.contains(r#"name="on" value="nas""#));
        assert!(html.contains(r#"id="env-place-local" checked"#));
        assert!(html.contains(r#"id="env-place-nas" disabled"#));
        assert!(html.contains("Set variable"));
    }

    #[test]
    fn one_machine_keeps_the_plain_page() {
        let html = page_with(None);
        assert!(!html.contains("On each machine"));
        assert!(!html.contains("places_shown"));
        assert!(html.contains("Add variable"));
    }

    #[test]
    fn a_report_names_each_machine() {
        use crate::web::handlers::fleet_pick::Outcome;
        let r = Report {
            name: "TAG".into(),
            outcomes: vec![
                Outcome {
                    machine: "hub".into(),
                    result: Ok("set".into()),
                },
                Outcome {
                    machine: "pi".into(),
                    result: Err("read-only access".into()),
                },
            ],
        };
        assert_eq!(
            report_text(&r),
            "${TAG}: hub set; pi failed: read-only access."
        );
        assert!(
            report_summary(&r)
                .into_string()
                .contains("<strong>pi</strong>")
        );
    }
}
