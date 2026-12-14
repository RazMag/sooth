//! A unit on another machine (`/machines/{id}/units/{file}`): its status,
//! start / stop / restart, Edit, Move to a group and Delete when the hub may
//! act there, its quadlet's sections and the end of its journal; and its
//! edit page ([`remote_edit_page`]), the quadlet's text in the same editor
//! this hub's own units get.
//!
//! Also the list rows' menu for such a unit ([`remote_kebab`]).

use maud::{Markup, html};

use super::list::{OnMachine, remote_unit_url};
use super::logs::log_lines;
use super::{
    BannerKind, EditorFileName, Icon, NavItem, back_link, banner, code_editor, csrf_input,
    detail_links, group_picker, icon, page_header, plain_status_badge, section_table, shell,
};
use crate::fleet::MachineEntry;
use crate::health::Health;
use crate::journal::LogLine;
use crate::link::trust::Permission;
use crate::quadlet::{QuadletUnit, UnitKind};
use crate::systemd::UnitStatus;

/// How many journal lines the page shows.
pub const LOG_LINES: u32 = 200;

/// The actions offered for a unit in `status`: (route, label, icon, class).
fn actions_for(status: &UnitStatus) -> Vec<(&'static str, &'static str, Icon, &'static str)> {
    if status.is_active() {
        vec![
            ("stop", "Stop", Icon::Stop, "btn-stop"),
            ("restart", "Restart", Icon::Restart, "btn-restart"),
        ]
    } else {
        vec![("start", "Start", Icon::Play, "btn-start")]
    }
}

/// The list row's menu for another machine's unit: its actions and Edit
/// when the hub may run them now (each action answers in the menu, then
/// redraws the list), and links to the unit's page.
pub fn remote_kebab(on: &OnMachine, unit: &QuadletUnit, status: &UnitStatus, csrf: &str) -> Markup {
    let base = remote_unit_url(on.id, &unit.file_name);
    html! {
        details.menu {
            summary aria-label="Actions" { (icon(Icon::More)) }
            div.menu-panel {
                @if on.actions && !unit.is_template() {
                    div.menu-actions {
                        @for (action, label, ic, class) in actions_for(status) {
                            form.inline-form hx-post={(base) "/" (action) "?style=menu"}
                                hx-target="next .menu-result" hx-swap="innerHTML" {
                                (csrf_input(csrf))
                                button class={"btn btn-sm " (class)} type="submit" {
                                    (icon(ic)) span { (label) }
                                }
                            }
                        }
                    }
                    span.menu-result role="status" {}
                }
                a href=(base) { (icon(Icon::Info)) span { "Details" } }
                @if on.actions {
                    a href={(base) "/edit"} { (icon(Icon::Edit)) span { "Edit" } }
                }
                a href={(base) "#logs"} { (icon(Icon::Logs)) span { "Logs" } }
            }
        }
    }
}

/// The one-line answer an action gives in a list row's menu.
pub fn menu_result(outcome: Result<&str, &str>) -> Markup {
    html! {
        @match outcome {
            Ok(done) => span.menu-result-ok { (done) },
            Err(e) => span.menu-result-error { (e) },
        }
    }
}

/// Why the hub can't act on any unit there right now, if it can't.
fn blocked_reason(machine: &MachineEntry, live: bool) -> Option<&'static str> {
    if machine.permission == Permission::ReadOnly {
        Some("This hub has read-only access to this machine.")
    } else if !live {
        Some("The machine isn't answering, so its units can't be started or stopped from here.")
    } else {
        None
    }
}

/// Why the hub can't act on `unit` right now, if it can't. `gap` is why
/// the machine's sooth doesn't match this hub's (`Fleet::version_gap`).
pub fn blocked_for(
    machine: &MachineEntry,
    unit: &QuadletUnit,
    live: bool,
    gap: Option<&str>,
) -> Option<String> {
    if unit.is_template() {
        Some("Template unit — managed read-only.".into())
    } else if let Some(reason) = blocked_reason(machine, live) {
        Some(reason.into())
    } else {
        gap.map(str::to_string)
    }
}

/// Whether the hub may edit, move and delete units there now: Full access,
/// a machine that answers, and a sooth that matches this hub's. Unlike
/// start / stop, a template's file can be changed too.
pub fn may_write(machine: &MachineEntry, live: bool, gap: Option<&str>) -> bool {
    blocked_reason(machine, live).is_none() && gap.is_none()
}

/// The status and action buttons, re-rendered by each action.
pub fn live_block(
    machine: &MachineEntry,
    file_name: &str,
    status: &UnitStatus,
    blocked: Option<&str>,
    message: Option<Result<&str, &str>>,
    csrf: &str,
) -> Markup {
    let base = remote_unit_url(&machine.id, file_name);
    html! {
        div #remote-unit-live .detail-actions-live {
            (plain_status_badge(status))
            @if let Some(reason) = blocked {
                span.muted { (reason) }
            } @else {
                @for (action, label, ic, class) in actions_for(status) {
                    form.inline-form hx-post={(base) "/" (action)}
                        hx-target="#remote-unit-live" hx-swap="outerHTML" {
                        (csrf_input(csrf))
                        button class={"btn btn-sm " (class)} type="submit" {
                            (icon(ic)) span { (label) }
                        }
                    }
                }
            }
            @match message {
                Some(Ok(done)) => span.muted role="status" { (done) },
                Some(Err(e)) => span.action-error role="status" { (e) },
                None => {}
            }
        }
    }
}

/// Whether the page shows fresh data, or what it last heard.
pub enum Freshness<'a> {
    Live,
    Stale { ago: String, reason: &'a str },
}

pub struct RemoteUnitPage<'a> {
    pub machine: &'a MachineEntry,
    pub unit: &'a QuadletUnit,
    pub status: &'a UnitStatus,
    pub freshness: Freshness<'a>,
    /// The end of its journal, or why it couldn't be read.
    pub logs: Result<&'a [LogLine], String>,
    pub csrf: &'a str,
    pub health: Health,
    /// See [`blocked_for`].
    pub gap: Option<&'a str>,
    /// The groups its units are filed under, offered by Move.
    pub known_groups: &'a [String],
    /// The compare page against another machine that has this file.
    pub compare: Option<String>,
}

const TABS: [(&str, &str); 3] = [
    ("overview", "Overview"),
    ("config", "Config"),
    ("logs", "Logs"),
];

pub fn remote_unit_page(p: RemoteUnitPage<'_>) -> Markup {
    let m = p.machine;
    let unit = p.unit;
    let live = matches!(p.freshness, Freshness::Live);
    let blocked = blocked_for(m, unit, live, p.gap);
    let writable = may_write(m, live, p.gap);
    let base = remote_unit_url(&m.id, &unit.file_name);
    let scoped = format!("/services?m={}", m.id);
    let body = html! {
        (back_link(&scoped, &m.name))
        (page_header(&unit.file_name, html! {
            a.chip.chip-machine href=(scoped) title="The machine this unit is on" {
                span.machine-dot.is-online[live].is-offline[!live] aria-hidden="true" {}
                (m.name)
            }
        }))
        @if let Freshness::Stale { ago, reason } = &p.freshness {
            div.banner.banner-warn {
                (m.name) " isn't answering (" (reason) "). This is what it reported " (ago) ". "
                a href="?retry" { "Retry" }
            }
        }
        div.detail-toolbar {
            // Redrawn whenever the machine reports a change (`fleet::relay`).
            div.detail-actions-live hx-get={(base) "/live"}
                hx-trigger={"sse:machine-" (m.id) " delay:500ms"} hx-swap="innerHTML" {
                (live_block(m, &unit.file_name, p.status, blocked.as_deref(), None, p.csrf))
            }
            @if writable { (detail_links(&base, p.csrf)) }
            @if let Some(href) = &p.compare { (super::detail::compare_button(href)) }
        }

        div.unit-tabs {
            @for (id, _) in TABS {
                input.tab-radio type="radio" name="unit-tab" id={"tab-" (id)} value=(id) checked[id == "overview"];
            }
            nav.tab-bar aria-label="Unit sections" {
                @for (id, label) in TABS {
                    label for={"tab-" (id)} data-tab=(id) { (label) }
                }
            }
            section.tab-panel data-panel="overview" {
                div.detail-grid.solo {
                    aside.detail-aside { div.card {
                        h2.card-title { "Overview" }
                        table.kv-table {
                            tr { td { "Machine" } td { (m.name) } }
                            tr { td { "Kind" } td { (unit.kind.primary_section()) } }
                            tr { td { "Service" } td { code { (unit.service_name()) } } }
                            tr { td { "File" } td { code { (unit.rel_path()) } } }
                            tr {
                                td { "Group" }
                                td {
                                    @if writable {
                                        (group_picker(&base, &unit.group, p.csrf, p.known_groups))
                                    } @else if unit.group.is_empty() {
                                        span.muted { "root" }
                                    } @else {
                                        (unit.group)
                                    }
                                }
                            }
                            tr { td { "Access" } td { (m.permission.label()) } }
                        }
                    } }
                }
            }
            section.tab-panel data-panel="config" {
                div.config-head { code.page-meta { (unit.rel_path()) } }
                (section_table(unit))
            }
            section.tab-panel data-panel="logs" {
                div.logs-panel-head {
                    span.muted { "The last " (LOG_LINES) " lines, as of this page load." }
                    // A new query string, so the browser loads the page again
                    // and the hash reopens this tab.
                    a.btn.btn-ghost.btn-sm href="?logs#logs" { (icon(Icon::Refresh)) span { "Refresh" } }
                }
                @match &p.logs {
                    Ok(lines) => (log_lines(lines)),
                    Err(reason) => (banner(BannerKind::Info, &format!("Couldn't read its logs: {reason}"))),
                }
            }
        }
    };
    shell(
        &unit.file_name,
        Some(NavItem::Services),
        Some(p.health),
        body,
    )
}

pub struct RemoteEditPage<'a> {
    pub machine: &'a MachineEntry,
    pub file_name: &'a str,
    /// The text in the editor: the file as the machine has it, or what was
    /// just submitted when `error` says why it was refused.
    pub raw: &'a str,
    pub csrf: &'a str,
    pub error: Option<&'a str>,
    pub health: Health,
}

pub fn remote_edit_page(p: RemoteEditPage<'_>) -> Markup {
    let m = p.machine;
    let base = remote_unit_url(&m.id, p.file_name);
    let title = format!("Edit {}", p.file_name);
    let has_env = matches!(
        crate::quadlet::naming::kind_of(p.file_name),
        Some(UnitKind::Container | UnitKind::Build)
    );
    let body = html! {
        (back_link(&base, p.file_name))
        (page_header(&title, html! {
            a.chip.chip-machine href={"/services?m=" (m.id)} title="The machine this unit is on" {
                span.machine-dot.is-online aria-hidden="true" {}
                (m.name)
            }
        }))
        @if let Some(msg) = p.error { (banner(BannerKind::Error, msg)) }
        form method="post" action={(base) "/edit"} {
            (csrf_input(p.csrf))
            div.editor-row {
                div.editor-col {
                    label { "Contents" }
                    (code_editor(p.raw, EditorFileName::Fixed(p.file_name)))
                }
            }
            @if has_env {
                p.field-hint {
                    "Its environment variables stay as they are on " (m.name)
                    "; they can't be changed from here yet."
                }
            }
            button.btn.btn-primary type="submit" { "Save on " (m.name) }
        }
    };
    shell(&title, Some(NavItem::Services), Some(p.health), body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::Identity;
    use crate::machine::UnitRecord;

    fn machine(permission: Permission) -> MachineEntry {
        MachineEntry {
            id: "pi".into(),
            name: "Pi".into(),
            address: "https://10.0.0.5:8421".into(),
            agent_port: None,
            fingerprint: Identity::generate().unwrap().fingerprint,
            rotating_from: None,
            old_hub_key: false,
            permission,
            added_at: 0,
        }
    }

    fn unit() -> QuadletUnit {
        UnitRecord {
            file_name: "web.container".into(),
            group: String::new(),
            raw: "[Container]\nImage=nginx\n".into(),
            status: None,
        }
        .into_unit(std::path::Path::new("/"))
        .unwrap()
        .0
    }

    fn page(permission: Permission, freshness: Freshness) -> String {
        let m = machine(permission);
        let u = unit();
        remote_unit_page(RemoteUnitPage {
            compare: None,
            machine: &m,
            unit: &u,
            status: &UnitStatus::not_found(),
            freshness,
            logs: Ok(&[]),
            csrf: "tok",
            health: Health::default(),
            gap: None,
            known_groups: &["media".to_string()],
        })
        .into_string()
    }

    #[test]
    fn a_full_access_machine_that_answers_offers_actions_there() {
        let html = page(Permission::Full, Freshness::Live);
        assert!(html.contains(r#"hx-post="/machines/pi/units/web.container/start""#));
        assert!(html.contains("Image"), "its sections are shown");
        assert!(html.contains(r#"href="/services?m=pi""#));
        assert!(!html.contains("sse-swap"));
        assert!(html.contains(r#"href="/machines/pi/units/web.container/edit""#));
        assert!(html.contains(r#"action="/machines/pi/units/web.container/delete""#));
        assert!(html.contains(r#"action="/machines/pi/units/web.container/move""#));
        assert!(
            html.contains(r#"value="media""#),
            "known groups are offered"
        );
        assert!(html.contains(r#"hx-trigger="sse:machine-pi delay:500ms""#));
    }

    #[test]
    fn read_only_or_offline_says_why_instead_of_offering_actions() {
        let html = page(Permission::ReadOnly, Freshness::Live);
        assert!(!html.contains("hx-post"));
        assert!(html.contains("read-only access"));
        assert!(!html.contains("/edit"));
        assert!(!html.contains("/delete"));
        assert!(!html.contains("/move"));

        let html = page(
            Permission::Full,
            Freshness::Stale {
                ago: "3m ago".into(),
                reason: "no answer within 4 seconds",
            },
        );
        assert!(!html.contains("hx-post"));
        assert!(html.contains("This is what it reported 3m ago"));
        assert!(html.contains("Retry"));
        assert!(!html.contains("/edit"));
    }

    #[test]
    fn a_version_gap_also_stops_changes() {
        let m = machine(Permission::Full);
        assert!(may_write(&m, true, None));
        assert!(!may_write(&m, true, Some("update sooth there")));
        assert!(!may_write(&m, false, None));
    }

    #[test]
    fn the_edit_page_posts_back_to_the_machine() {
        let m = machine(Permission::Full);
        let html = remote_edit_page(RemoteEditPage {
            machine: &m,
            file_name: "web.container",
            raw: "[Container]\nImage=nginx\n",
            csrf: "tok",
            error: Some("missing required [Container] section"),
            health: Health::default(),
        })
        .into_string();
        assert!(html.contains(r#"action="/machines/pi/units/web.container/edit""#));
        assert!(html.contains("Image=nginx"));
        assert!(html.contains("missing required"));
        assert!(html.contains("environment variables stay"));
    }

    #[test]
    fn the_menu_answer_says_what_happened() {
        assert!(
            menu_result(Ok("Started."))
                .into_string()
                .contains("Started.")
        );
        assert!(
            menu_result(Err("read-only"))
                .into_string()
                .contains("menu-result-error")
        );
    }
}
