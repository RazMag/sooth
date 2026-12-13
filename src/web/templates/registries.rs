use maud::{Markup, html};

use super::generic::LOCAL_PLACE;
use super::{BannerKind, Icon, NavItem, banner, csrf_input, icon, page_header, shell};
use crate::health::Health;
use crate::registries::RegistryLogin;
use crate::web::handlers::registries_fleet::{Cell, Column, Report, Row};
use crate::web::handlers::secrets_fleet::Choice;

/// The page's machines part, once the hub has other machines.
pub struct FleetView<'a> {
    pub columns: &'a [Column],
    pub rows: &'a [Row],
    /// What the login form's "Log in on" can pick.
    pub choices: &'a [Choice],
    /// The keys ticked there.
    pub ticked: &'a [String],
}

/// Parameters for [`page`] -- same grouping as `secrets::SecretsPage`.
pub struct RegistriesPage<'a> {
    pub csrf: &'a str,
    pub logins: &'a [RegistryLogin],
    /// `registries::auth_file`, for the page's explanation.
    pub saved_file: &'a str,
    /// Registry and username only -- a rejected password is never echoed.
    pub prefill_registry: &'a str,
    pub prefill_username: &'a str,
    pub notice: Option<Markup>,
    pub error: Option<&'a str>,
    pub fleet: Option<FleetView<'a>>,
    pub health: Health,
}

/// The Registries page: the registries podman holds a login for (never the
/// password), and a form that logs in to one through `registries::login`.
pub fn page(p: RegistriesPage<'_>) -> Markup {
    let RegistriesPage {
        csrf,
        logins,
        saved_file,
        prefill_registry,
        prefill_username,
        notice,
        error,
        fleet,
        health,
    } = p;

    let body = html! {
        (page_header("Registries", html! {}))
        (super::config_tabs(NavItem::Registries))
        p.page-meta {
            "Logins for pulling private images. sooth saves them to " code { (saved_file) }
            ", where podman finds them for every unit it starts — including after a reboot. "
            "Then reference the image as usual, e.g. " code { "Image=ghcr.io/me/app:1.2" } "."
        }

        @if let Some(msg) = notice { div.banner.banner-success { (msg) } }
        @if let Some(msg) = error { (banner(BannerKind::Error, msg)) }

        h2 { @if fleet.is_some() { "Logged in on this hub" } @else { "Logged in" } }
        @if logins.is_empty() {
            p.empty { "No registry logins yet." }
        } @else {
            div.table-wrap {
                table.data-table.registries-table {
                    thead { tr { th { "Registry" } th { "Username" } th { "Stored" } th {} } }
                    tbody {
                        @for l in logins {
                            tr id={"registry-" (l.registry)} {
                                td { code { (l.registry) } }
                                td {
                                    @match &l.username {
                                        Some(u) => { (u) }
                                        None => { span.muted { "—" } }
                                    }
                                }
                                td { (stored_badge(l)) }
                                td.registry-row-actions {
                                    @if l.session {
                                        (permanent_form(csrf, &l.registry, None))
                                    }
                                    // A GET form, so the browser does the
                                    // query-string encoding of `host:port/path`.
                                    form.inline-form method="get" action="/registries#login" {
                                        input type="hidden" name="registry" value=(l.registry);
                                        @if let Some(u) = &l.username {
                                            input type="hidden" name="username" value=(u);
                                        }
                                        button.btn-icon.btn-icon-sm type="submit"
                                            aria-label={"Update the login for " (l.registry)}
                                            title="Update credentials" {
                                            (icon(Icon::Edit))
                                        }
                                    }
                                    form.inline-form method="post" action="/registries/logout"
                                        onsubmit="return confirm('Remove this login? Units pulling from this registry will fail to pull until you log in again.')" {
                                        (csrf_input(csrf))
                                        input type="hidden" name="registry" value=(l.registry);
                                        button.btn-icon.btn-icon-sm.btn-icon-danger type="submit"
                                            aria-label={"Remove the login for " (l.registry)}
                                            title="Remove login" {
                                            (icon(Icon::Trash))
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        @if let Some(f) = &fleet { (matrix(csrf, f)) }

        h2 #login { "Log in" }
        form.card method="post" action="/registries" autocomplete="off" {
            (csrf_input(csrf))
            @if let Some(f) = &fleet { (place_choices(f)) }
            div.field {
                label for="registry-host" { "Registry" }
                input.input #registry-host type="text" name="registry" value=(prefill_registry)
                    autocomplete="off" autocapitalize="off" spellcheck="false"
                    placeholder="ghcr.io" required;
                p.field-hint {
                    "A host, optionally with a " code { ":port" } " — or with a "
                    code { "/namespace" } " to use this login only for images under it."
                }
            }
            div.field {
                label for="registry-username" { "Username" }
                input.input #registry-username type="text" name="username" value=(prefill_username)
                    autocomplete="off" autocapitalize="off" spellcheck="false" required;
            }
            div.field {
                label for="registry-password" { "Password or access token" }
                // `new-password` keeps the browser from offering sooth's own
                // saved password here.
                input.input #registry-password type="password" name="password"
                    autocomplete="new-password" required;
            }
            button.btn.btn-primary type="submit" { "Log in" }
        }

        p.field-hint {
            "podman checks the credentials with the registry before saving them. Prefer a "
            "read-only token over your account password: the file is owner-only but not "
            "encrypted. Logging in again to the same registry replaces its credentials. "
            "A plain " code { "podman login" } " from a shell is saved under "
            code { "$XDG_RUNTIME_DIR" } " instead and lasts only until reboot — those show as "
            "\"Until reboot\" above; Make permanent saves one as it is."
        }
    };
    shell("Registries", Some(NavItem::Registries), Some(health), body)
}

/// Where a login lives: saved (survives a reboot), session-only (doesn't),
/// or both -- where the session entry is the one podman uses for now.
fn stored_badge(l: &RegistryLogin) -> Markup {
    html! {
        @match (l.saved, l.session) {
            (true, false) => {
                span.badge.badge-running title="Saved — survives a reboot" { "Saved" }
            }
            (false, true) => {
                span.badge.badge-warn
                    title="Only in $XDG_RUNTIME_DIR — gone at reboot. Log in here to save it." {
                    "Until reboot"
                }
            }
            _ => {
                span.badge.badge-running { "Saved" }
                " "
                span.muted title="podman reads the session login first until the next reboot" {
                    "(session login overrides)"
                }
            }
        }
    }
}

/// The Make permanent button for a session-only login on this hub
/// (`place` none) or another machine.
fn permanent_form(csrf: &str, registry: &str, place: Option<&str>) -> Markup {
    html! {
        form.inline-form method="post" action="/registries/permanent" {
            (csrf_input(csrf))
            input type="hidden" name="registry" value=(registry);
            @if let Some(p) = place { input type="hidden" name="place" value=(p); }
            @if place.is_some() {
                button.btn-icon.btn-icon-sm type="submit"
                    aria-label={"Make the login for " (registry) " permanent"}
                    title="Make permanent: save it so it outlasts a reboot" {
                    (icon(Icon::Check))
                }
            } @else {
                button.btn.btn-sm type="submit"
                    title="Save it so it outlasts a reboot, without asking for the password again" {
                    "Make permanent"
                }
            }
        }
    }
}

/// "Log in on" checkboxes (`place-<key>`, as on the New unit form): this
/// hub and each machine, those that can't be changed now disabled.
fn place_choices(f: &FleetView) -> Markup {
    html! {
        fieldset.field.place-on {
            legend { "Log in on" }
            input type="hidden" name="places_shown" value="1";
            div.place-choices {
                @for c in f.choices {
                    label.place-choice title=[c.blocked.as_deref()] {
                        input type="checkbox" name={"place-" (c.key)} value="1"
                            id={"registry-place-" (c.key)}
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

/// Which registry is logged in to where: a row per registry, a column per
/// machine. Names and users only, never passwords.
fn matrix(csrf: &str, f: &FleetView) -> Markup {
    html! {
        h2 { "On each machine" }
        p.page-meta {
            "Each registry login and where it's stored on every machine. "
            "\"Until reboot\" is a session-only login from a plain podman login: "
            "make it permanent, or units there fail to pull after the next reboot."
        }
        @if f.rows.is_empty() {
            p.empty { "No registry logins on any machine." }
        } @else {
            div.table-wrap {
                table.data-table.registries-table.presence-table {
                    thead {
                        tr {
                            th { "Registry" }
                            @for c in f.columns { th { (c.name) } }
                            th {}
                        }
                    }
                    tbody {
                        @for row in f.rows {
                            tr {
                                td { code { (row.registry) } }
                                @for (cell, col) in row.cells.iter().zip(f.columns) {
                                    td { (cell_markup(csrf, &row.registry, cell, col, f.choices)) }
                                }
                                td.registry-row-actions {
                                    form.inline-form method="get" action="/registries#login" {
                                        input type="hidden" name="registry" value=(row.registry);
                                        @if let Some(u) = row.username() {
                                            input type="hidden" name="username" value=(u);
                                        }
                                        input type="hidden" name="on" value=(row.suggested(f.columns).join(","));
                                        button.btn.btn-sm type="submit" { "Log in on…" }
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

/// One cell: where the login is stored there, and its actions when the hub
/// may change that machine now.
fn cell_markup(
    csrf: &str,
    registry: &str,
    cell: &Cell,
    col: &Column,
    choices: &[Choice],
) -> Markup {
    let may_change = choices
        .iter()
        .any(|c| c.key == col.key && c.blocked.is_none());
    let place = (col.key != LOCAL_PLACE).then_some(col.key.as_str());
    html! {
        @match cell {
            Cell::In { user, saved, session } => {
                @let who = user.as_deref().map(|u| format!("As {u}")).unwrap_or_default();
                @match (saved, session) {
                    (true, false) => span.presence.presence-set title=(who) {
                        (icon(Icon::Check)) span { "saved" }
                    },
                    (false, _) => span.presence.presence-queued
                        title={(who) " — only until reboot"} { "until reboot" },
                    (true, true) => span.presence.presence-set
                        title={(who) " — a session login overrides it until reboot"} {
                        (icon(Icon::Check)) span { "saved, session overrides" }
                    },
                }
                @if may_change {
                    " "
                    @if *session { (permanent_form(csrf, registry, Some(place.unwrap_or(LOCAL_PLACE)))) }
                    form.inline-form method="post" action="/registries/logout"
                        onsubmit="return confirm('Log out of this registry there? Units there pulling from it will fail to pull until you log in again.')" {
                        (csrf_input(csrf))
                        input type="hidden" name="registry" value=(registry);
                        @if let Some(p) = place { input type="hidden" name="place" value=(p); }
                        button.btn-icon.btn-icon-sm.btn-icon-danger type="submit"
                            aria-label={"Log out of " (registry) " on " (col.name)}
                            title="Log out there" {
                            (icon(Icon::LogOut))
                        }
                    }
                }
            },
            Cell::Absent => span.presence.presence-absent title="Not logged in there" { "—" },
            Cell::Unknown(why) => span.presence.presence-unknown title={"Couldn't ask: " (why)} { "unknown" },
        }
    }
}

/// What an action on several machines did, one line per machine.
pub fn report_summary(r: &Report) -> Markup {
    html! {
        "Registry " code { (r.registry) } ": "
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
    format!("{}: {}.", r.registry, lines.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login(registry: &str, saved: bool, session: bool) -> RegistryLogin {
        RegistryLogin {
            registry: registry.into(),
            username: Some("alice".into()),
            saved,
            session,
        }
    }

    fn render(logins: &[RegistryLogin]) -> String {
        page(RegistriesPage {
            csrf: "tok",
            logins,
            saved_file: "/home/u/.config/containers/auth.json",
            prefill_registry: "",
            prefill_username: "",
            notice: None,
            error: None,
            fleet: None,
            health: Health::default(),
        })
        .into_string()
    }

    #[test]
    fn lists_logins_with_update_and_remove() {
        let html = render(&[login("ghcr.io/org", true, false)]);
        assert!(html.contains(r#"id="registry-ghcr.io/org""#));
        assert!(html.contains("alice"));
        assert!(html.contains(r#"action="/registries/logout""#));
        assert!(html.contains(r#"name="registry" value="ghcr.io/org""#));
        assert!(html.contains(r#"name="csrf_token" value="tok""#));
        assert!(html.contains(">Saved<"));
    }

    #[test]
    fn flags_session_only_and_shadowed_logins() {
        let html = render(&[login("a.io", false, true)]);
        assert!(html.contains("Until reboot"));
        let html = render(&[login("b.io", true, true)]);
        assert!(html.contains("session login overrides"));
    }

    #[test]
    fn empty_state_and_password_field_never_prefilled() {
        let html = render(&[]);
        assert!(html.contains("No registry logins yet."));
        assert!(html.contains(r#"type="password" name="password" autocomplete="new-password""#));
        assert!(!html.contains(r#"name="password" value"#));
    }

    #[test]
    fn a_session_login_on_this_hub_offers_make_permanent() {
        let html = render(&[login("a.io", false, true)]);
        assert!(html.contains(r#"action="/registries/permanent""#));
        assert!(html.contains("Make permanent"));
        let html = render(&[login("b.io", true, false)]);
        assert!(!html.contains(r#"action="/registries/permanent""#));
    }

    #[test]
    fn the_matrix_shows_each_machine_and_acts_only_where_it_may() {
        let logins = [login("ghcr.io", true, false)];
        let columns = vec![
            Column {
                key: "local".into(),
                name: "hub (this hub)".into(),
                answer: Ok(logins.to_vec()),
            },
            Column {
                key: "pi".into(),
                name: "pi".into(),
                answer: Ok(vec![login("ghcr.io", false, true)]),
            },
            Column {
                key: "nas".into(),
                name: "nas".into(),
                answer: Ok(vec![login("ghcr.io", false, true)]),
            },
        ];
        let rows = crate::web::handlers::registries_fleet::matrix(&columns);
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
        let html = page(RegistriesPage {
            csrf: "tok",
            logins: &logins,
            saved_file: "/f",
            prefill_registry: "",
            prefill_username: "",
            notice: None,
            error: None,
            fleet: Some(FleetView {
                columns: &columns,
                rows: &rows,
                choices: &choices,
                ticked: &ticked,
            }),
            health: Health::default(),
        })
        .into_string();
        assert!(html.contains("On each machine"));
        assert!(html.contains("until reboot"));
        // pi can be changed: its session login gets Make permanent and
        // Log out; nas isn't answering, so it gets neither.
        assert!(html.contains(r#"name="place" value="pi""#));
        assert!(!html.contains(r#"name="place" value="nas""#));
        assert!(html.contains(r#"aria-label="Log out of ghcr.io on pi""#));
        // "Log in on…" ticks the machines with only a session login.
        assert!(html.contains(r#"name="on" value="pi,nas""#));
        // The form's choices: this hub ticked, nas disabled.
        assert!(html.contains(r#"name="places_shown""#));
        assert!(html.contains(r#"id="registry-place-local" checked"#));
        assert!(html.contains(r#"id="registry-place-nas" disabled"#));
    }

    #[test]
    fn a_report_names_each_machine() {
        use crate::web::handlers::registries_fleet::Outcome;
        let r = Report {
            registry: "ghcr.io".into(),
            outcomes: vec![
                Outcome {
                    machine: "hub".into(),
                    result: Ok("logged in".into()),
                },
                Outcome {
                    machine: "pi".into(),
                    result: Err("unauthorized".into()),
                },
            ],
        };
        assert_eq!(
            report_text(&r),
            "ghcr.io: hub logged in; pi failed: unauthorized."
        );
        let html = report_summary(&r).into_string();
        assert!(html.contains("<strong>pi</strong>"));
        assert!(html.contains("failed: unauthorized"));
    }
}
