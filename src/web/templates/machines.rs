//! The Machines page: the machines this hub is paired with, and the Add
//! machine flow (address and code, then confirm the fingerprint).

use maud::{Markup, html};

use super::{BannerKind, Icon, NavItem, banner, csrf_input, icon, page_header, shell};
pub use crate::fleet::AgentUpdate;
use crate::fleet::MachineEntry;
pub use crate::fleet::Reach;
use crate::health::Health;
use crate::link::trust::Permission;
use crate::machine::api::Hello;
use crate::selfupdate::{UpdateMode, UpdatePolicy};
use crate::web::templates::generic::LOCAL_PLACE;

/// This hub's own sooth version.
const HUB_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Whether a machine's sooth `version` is older than this hub's.
fn older_than_hub(version: &str) -> bool {
    self_update::version::bump_is_greater(version, HUB_VERSION).unwrap_or(false)
}

pub struct Row {
    pub entry: MachineEntry,
    pub reach: Reach,
    /// `HTTPS` or `SSH`.
    pub via: &'static str,
    /// When it last answered, as "3m ago"; `None` if it hasn't since the
    /// hub started.
    pub last_answered: Option<String>,
    /// Why the hub won't act on it (`Fleet::version_gap`).
    pub gap: Option<String>,
}

pub struct MachinesPage<'a> {
    pub csrf: &'a str,
    pub hub_name: &'a str,
    pub hub_fingerprint: String,
    pub rows: &'a [Row],
    /// Kept in the Add machine form after a failed attempt.
    pub address: &'a str,
    pub notice: Option<Markup>,
    pub error: Option<&'a str>,
    /// This hub's SSH public key, for machines reached over SSH; `None`
    /// when it couldn't be made (no `ssh-keygen` here).
    pub ssh_key: Option<String>,
    pub health: Health,
    /// How this hub updates its own sooth.
    pub hub_policy: UpdatePolicy,
}

/// What Update everything did on this hub, after its machines.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum HubUpdate {
    /// Installed `to` and is restarting into it.
    Restarting {
        to: String,
    },
    /// Already on the latest release.
    Current,
    /// Not updated because these machines failed to.
    Held(Vec<String>),
    Failed(String),
}

/// "updates itself" and the like, for a notice about a new setting.
pub fn policy_phrase(mode: UpdateMode) -> &'static str {
    match mode {
        UpdateMode::Off => "doesn't check for sooth updates",
        UpdateMode::Notify => "checks for sooth updates and says when one is out",
        UpdateMode::Auto => "installs sooth updates as they come out",
    }
}

/// The Off/Notify/Auto choice for machine `id` (or this hub, `local`),
/// sent as soon as it changes.
fn policy_form(id: &str, name: &str, policy: &UpdatePolicy, csrf: &str) -> Markup {
    html! {
        form.inline-form.update-policy method="post" action="/machines/update-policy" {
            (csrf_input(csrf))
            input type="hidden" name="id" value=(id);
            label.muted for={"policy-" (id)} { "Updates" }
            select.input.input-sm id={"policy-" (id)} name="mode"
                aria-label={"How " (name) " updates sooth"}
                onchange="this.form.requestSubmit()" {
                @for (mode, label) in [(UpdateMode::Off, "Off"), (UpdateMode::Notify, "Notify"), (UpdateMode::Auto, "Auto")] {
                    option value=(mode.as_str()) selected[policy.mode == mode] { (label) }
                }
            }
            noscript { button.btn.btn-sm type="submit" { "Save" } }
            @if let Some(v) = &policy.available {
                span.chip.chip-available title="Found by its last check" { (v) " available" }
            }
        }
    }
}

/// The update setting of a machine this hub may only look at.
fn policy_text(policy: &UpdatePolicy) -> Markup {
    let label = match policy.mode {
        UpdateMode::Off => "Off",
        UpdateMode::Notify => "Notify",
        UpdateMode::Auto => "Auto",
    };
    html! {
        div.machine-sub {
            "Updates: " (label)
            @if let Some(v) = &policy.available { " · " (v) " available" }
        }
    }
}

/// What Update everything did, machine by machine, then this hub.
pub fn update_report(machines: &[(String, AgentUpdate)], hub: &HubUpdate) -> Markup {
    html! {
        div.update-report {
            p { strong { "Update everything" } }
            ul {
                @for (name, outcome) in machines {
                    li {
                        strong { (name) } ": "
                        @match outcome {
                            AgentUpdate::Updated { from, to } => {
                                "installed sooth " (to) " (from " (from) ") and is restarting into it."
                            }
                            AgentUpdate::Current { version } => { "already on the latest (" (version) ")." }
                            AgentUpdate::Skipped(why) => { "left alone: " (why) "." }
                            AgentUpdate::Failed(why) => { "didn't update: " (why) }
                        }
                    }
                }
                li {
                    strong { "This hub" } ": "
                    @match hub {
                        HubUpdate::Restarting { to } => { "installed sooth " (to) " and is restarting into it. Sign in again once it's back." }
                        HubUpdate::Current => { "already on the latest (" (HUB_VERSION) ")." }
                        HubUpdate::Held(names) => {
                            "kept on " (HUB_VERSION) " because " (names.join(", "))
                            " didn't update; a newer hub might not manage "
                            (if names.len() == 1 { "it" } else { "them" })
                            ". Fix that and run Update everything again, or update this hub from Settings."
                        }
                        HubUpdate::Failed(why) => { "didn't update: " (why) }
                    }
                }
            }
        }
    }
}

pub fn machines_page(p: MachinesPage<'_>) -> Markup {
    let body = html! {
        (page_header("Machines", html! {
            @if !p.rows.is_empty() {
                form.inline-form method="post" action="/machines/update-all"
                    onsubmit="return confirm('Install the latest sooth release on every machine this hub may change, then on this hub? Each restarts into it, which takes a few seconds; services keep running. This hub goes last, and you sign in again after it restarts.')" {
                    (csrf_input(p.csrf))
                    button.btn.btn-sm type="submit" title="Update sooth on every machine, then this hub" {
                        (icon(Icon::AutoUpdate)) span { "Update everything" }
                    }
                }
            }
            a.btn.btn-sm.btn-primary href="#add" { (icon(Icon::Plus)) span { "Add machine" } }
        }))
        div.page-meta.hub-key {
            span {
                "This hub: " strong { (p.hub_name) } " · sooth " (HUB_VERSION) " · key "
                code.fingerprint { (p.hub_fingerprint) }
            }
            (policy_form(LOCAL_PLACE, "this hub", &p.hub_policy, p.csrf))
            @if !p.rows.is_empty() {
                form.inline-form method="post" action="/machines/rotate-hub"
                    onsubmit="return confirm('Give this hub a new key? Each machine is told the new key; one that is offline is told when it next answers.')" {
                    (csrf_input(p.csrf))
                    button.btn.btn-ghost.btn-sm type="submit" title="Rotate this hub's key" {
                        (icon(Icon::Key)) span { "Rotate key" }
                    }
                }
            }
        }
        @if let Some(msg) = p.notice { div.banner.banner-success { (msg) } }
        @if let Some(msg) = p.error { (banner(BannerKind::Error, msg)) }

        @if p.rows.is_empty() {
            p.empty { "No other machines yet. This hub manages its own machine; add another to manage it from here too." }
        } @else {
            div.table-wrap {
                table.data-table.machines-table {
                    thead { tr { th { "Name" } th { "Status" } th { "Address" } th { "Access" } th {} } }
                    tbody {
                        @for row in p.rows { (machine_row(row, p.csrf)) }
                    }
                }
            }
        }

        h2 #add { "Add machine" }
        form.card method="post" action="/machines/add" autocomplete="off" {
            (csrf_input(p.csrf))
            div.field {
                label for="machine-address" { "Address" }
                input.input #machine-address type="text" name="address" value=(p.address)
                    placeholder="https://192.168.1.20:8421 or ssh://pi@192.168.1.20" required
                    autocapitalize="off" spellcheck="false";
                p.field-hint {
                    "Where this hub reaches the machine's agent: its " code { "https://" }
                    " address when the agent listens where this hub can reach it (set "
                    code { "SOOTH_AGENT_BIND_ADDR" } " on that machine, e.g. "
                    code { "0.0.0.0:8421" } "), or " code { "ssh://user@host" }
                    " to go through SSH to an agent left on its default "
                    code { "127.0.0.1:8421" } "."
                }
            }
            details.field.ssh-setup open[p.address.starts_with("ssh://")] {
                summary { "Adding over SSH" }
                @match &p.ssh_key {
                    Some(key) => {
                        p.field-hint {
                            "Add this hub's key to that user's " code { "~/.ssh/authorized_keys" }
                            " on the machine. The hub keeps an SSH tunnel open to the agent and "
                            "talks to it through that, with the same pinned keys as a direct link."
                        }
                        pre.ssh-key { code { (key) } }
                    }
                    None => p.banner.banner-warn {
                        "This hub couldn't make an SSH key: install OpenSSH (" code { "ssh" }
                        " and " code { "ssh-keygen" } ") here to add machines over SSH."
                    },
                }
                label for="machine-agent-port" { "Agent port on that machine" }
                input.input.input-sm #machine-agent-port type="text" name="agent_port"
                    inputmode="numeric" placeholder="8421";
            }
            div.field {
                label for="machine-code" { "Pairing code" }
                input.input #machine-code type="text" name="code" placeholder="ABCD-EFGH-JKLM"
                    required autocapitalize="characters" spellcheck="false";
                p.field-hint {
                    "On the new machine, " code { "sooth --agent" } " prints one at its first start, and "
                    code { "sooth --pair-code" } " makes a fresh one (add " code { "--read-only" }
                    " to let this hub look but not act). A code works once, for 10 minutes."
                }
            }
            button.btn.btn-primary type="submit" { "Continue" }
        }
    };
    shell("Machines", Some(NavItem::Machines), Some(p.health), body)
}

fn machine_row(row: &Row, csrf: &str) -> Markup {
    let e = &row.entry;
    html! {
        tr id={"machine-" (e.id)} {
            td {
                a.machine-link href={"/services?m=" (e.id)} title="Its services" { strong { (e.name) } }
                @if let Reach::Online { facts, .. } = &row.reach {
                    div.machine-sub {
                        (facts.hostname) " · " (facts.arch)
                        @if let Some(os) = &facts.os { " · " (os) }
                    }
                }
                @let key = e.fingerprint.to_string();
                div.machine-sub title={"Its key: " (key)} {
                    "key " code.fingerprint { (key.get(..14).unwrap_or(&key)) "…" }
                }
            }
            td {
                @match &row.reach {
                    Reach::Online { facts, millis } => {
                        span.badge.badge-running { "Online" }
                        " " span.muted { "sooth " (facts.sooth_version) " · " (millis) " ms" }
                        @if older_than_hub(&facts.sooth_version) {
                            div.field-hint { "Older than this hub's sooth (" (HUB_VERSION) ")." }
                        }
                        @if let Some(policy) = &facts.update {
                            @if e.permission == Permission::Full {
                                div.machine-sub { (policy_form(&e.id, &e.name, policy, csrf)) }
                            } @else {
                                (policy_text(policy))
                            }
                        }
                    }
                    Reach::Offline { reason } => {
                        span.badge.badge-failed title=(reason) { "Offline" }
                        div.field-hint {
                            (reason) ". "
                            @match &row.last_answered {
                                Some(ago) => { "Last answered " (ago) "." }
                                None => "It hasn't answered since this hub started.",
                            }
                        }
                    }
                }
                @if let Some(gap) = &row.gap {
                    div.field-hint.machine-gap { (gap) }
                }
            }
            td {
                code { (e.address) }
                " " span.chip.chip-muted title=(if row.via == "SSH" { "Through an SSH tunnel" } else { "Straight to the agent, over HTTPS" }) { (row.via) }
            }
            td.nowrap {
                (e.permission.label())
                @if e.rotating_from.is_some() {
                    div.field-hint { "Switching to a new key; finishes when it next answers." }
                }
                @if e.old_hub_key {
                    div.field-hint { "Knows this hub's old key; it's told the new one when it next answers." }
                }
            }
            td.registry-row-actions {
                details.inline-rename {
                    summary.btn-icon.btn-icon-sm title="Rename" aria-label={"Rename " (e.name)} {
                        (icon(Icon::Edit))
                    }
                    form.inline-form method="post" action="/machines/rename" {
                        (csrf_input(csrf))
                        input type="hidden" name="id" value=(e.id);
                        input.input.input-sm type="text" name="name" value=(e.name) required maxlength="40";
                        button.btn.btn-sm type="submit" { "Save" }
                    }
                }
                @if e.permission == Permission::Full && row.reach.is_online() {
                    form.inline-form method="post" action="/machines/update"
                        onsubmit="return confirm('Install the latest sooth release on this machine? It restarts into it, which takes a few seconds; its services keep running.')" {
                        (csrf_input(csrf))
                        input type="hidden" name="id" value=(e.id);
                        button.btn-icon.btn-icon-sm type="submit"
                            aria-label={"Update sooth on " (e.name)} title="Update sooth" {
                            (icon(Icon::AutoUpdate))
                        }
                    }
                }
                @if e.permission == Permission::Full {
                    form.inline-form method="post" action="/machines/rotate"
                        onsubmit="return confirm('Give this machine a new key? The old key stops working once it has switched. Any other hub paired with it will have to pair again.')" {
                        (csrf_input(csrf))
                        input type="hidden" name="id" value=(e.id);
                        button.btn-icon.btn-icon-sm type="submit"
                            aria-label={"Rotate the key of " (e.name)} title="Rotate key" {
                            (icon(Icon::Key))
                        }
                    }
                }
                form.inline-form method="post" action="/machines/remove"
                    onsubmit="return confirm('Unpair this machine? Its services keep running, but this hub stops managing it. Pairing again needs a new code from the machine.')" {
                    (csrf_input(csrf))
                    input type="hidden" name="id" value=(e.id);
                    button.btn-icon.btn-icon-sm.btn-icon-danger type="submit"
                        aria-label={"Unpair " (e.name)} title="Unpair" {
                        (icon(Icon::Trash))
                    }
                }
            }
        }
    }
}

/// The sidebar's line about machines that aren't answering (`names`), or
/// nothing when every machine is.
pub fn connection_status(names: &[String]) -> Markup {
    html! {
        @if !names.is_empty() {
            a.conn-line href="/machines" title="The hub asks again every 30 seconds" {
                span.machine-dot.is-offline aria-hidden="true" {}
                @match names {
                    [one] => { (one) " isn't answering" },
                    many => { (many.len()) " machines aren't answering" },
                }
            }
        }
    }
}

/// A paired machine in the sidebar.
pub struct NavMachine {
    pub id: String,
    pub name: String,
    /// How it last answered; `None` before the first check.
    pub online: Option<bool>,
}

/// The sidebar's other machines, under this hub's own: a dot and a name
/// each, linking to its services. Empty when there are none.
pub fn nav_machines(items: &[NavMachine]) -> Markup {
    if items.is_empty() {
        return html! {};
    }
    html! {
        div.nav-section-label { "Other machines" }
        ul.nav-group {
        @for m in items {
            li {
                a href={"/services?m=" (m.id)} title=(match m.online {
                    Some(true) => "Online",
                    Some(false) => "Offline",
                    None => "Not checked yet",
                }) {
                    span.nav-machine-mark aria-hidden="true" {
                        (monogram(&m.name))
                        span.machine-dot.is-online[m.online == Some(true)]
                            .is-offline[m.online == Some(false)] {}
                    }
                    span { (m.name) }
                }
            }
        }
        }
    }
}

/// A machine's one or two letters, from its name's first words.
fn monogram(name: &str) -> String {
    let mut words = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty());
    let first = words.next().and_then(|w| w.chars().next());
    let second = words.next().and_then(|w| w.chars().next());
    first
        .into_iter()
        .chain(second)
        .flat_map(char::to_uppercase)
        .collect()
}

pub struct ConfirmPage<'a> {
    pub csrf: &'a str,
    pub address: &'a str,
    /// The agent's port behind an SSH address, if one was given.
    pub agent_port: Option<u16>,
    pub code: &'a str,
    pub fingerprint: String,
    pub hello: &'a Hello,
    pub name: &'a str,
    pub error: Option<&'a str>,
    pub health: Health,
}

/// Step two of Add machine: the agent's key, to compare by eye with the one
/// the machine printed, and a name for it.
pub fn confirm_page(p: ConfirmPage<'_>) -> Markup {
    let body = html! {
        (super::back_link("/machines", "Machines"))
        (page_header("Check the machine's key", html! {}))
        @if let Some(msg) = p.error { (banner(BannerKind::Error, msg)) }
        div.card.fingerprint-card {
            p {
                "The agent at " code { (p.address) } " is " strong { (p.hello.hostname) }
                ", running sooth " (p.hello.sooth_version) ". Its key's fingerprint is:"
            }
            p.fingerprint-big { code { (p.fingerprint) } }
            p.field-hint {
                "Compare it with the " strong { "Fingerprint" } " line that "
                code { "sooth --pair-code" } " or the agent's startup log printed on that machine. "
                "If they differ, something between here and there is answering in its place: don't pair."
            }
        }
        form.card method="post" action="/machines/pair" autocomplete="off" {
            (csrf_input(p.csrf))
            input type="hidden" name="address" value=(p.address);
            @if let Some(port) = p.agent_port {
                input type="hidden" name="agent_port" value=(port);
            }
            input type="hidden" name="code" value=(p.code);
            input type="hidden" name="fingerprint" value=(p.fingerprint);
            div.field {
                label for="machine-name" { "Name" }
                input.input #machine-name type="text" name="name" value=(p.name) required maxlength="40";
                p.field-hint { "How this machine shows up in sooth. You can rename it later." }
            }
            div.form-actions {
                button.btn.btn-primary type="submit" { "The keys match, pair" }
                a.btn href="/machines" { "Cancel" }
            }
        }
    };
    shell("Add machine", Some(NavItem::Machines), Some(p.health), body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::Identity;
    use crate::link::trust::Permission;

    fn entry() -> MachineEntry {
        MachineEntry {
            id: "pi".into(),
            name: "Pi".into(),
            address: "https://10.0.0.5:8421".into(),
            agent_port: None,
            fingerprint: Identity::generate().unwrap().fingerprint,
            rotating_from: None,
            old_hub_key: false,
            permission: Permission::ReadOnly,
            added_at: 0,
        }
    }

    #[test]
    fn rows_show_reach_access_and_actions() {
        let rows = [Row {
            entry: entry(),
            reach: Reach::Offline {
                reason: "couldn't reach it".into(),
            },
            via: "SSH",
            last_answered: Some("3m ago".into()),
            gap: None,
        }];
        let html = machines_page(MachinesPage {
            csrf: "tok",
            hub_name: "hub01",
            hub_fingerprint: "ab12".into(),
            rows: &rows,
            address: "",
            notice: None,
            error: None,
            ssh_key: Some("ssh-ed25519 AAAATEST sooth-hub@hub01".into()),
            health: Health::default(),
            hub_policy: UpdatePolicy {
                mode: UpdateMode::Off,
                available: None,
            },
        })
        .into_string();
        assert!(html.contains("ssh-ed25519 AAAATEST"));
        assert!(html.contains(r#"name="agent_port""#));
        assert!(html.contains(">SSH<"));
        assert!(html.contains(r#"id="machine-pi""#));
        assert!(html.contains("Offline"));
        assert!(html.contains("Last answered 3m ago"));
        assert!(html.contains("Read-only"));
        assert!(html.contains(r#"action="/machines/remove""#));
        assert!(html.contains(r#"action="/machines/add""#));
        assert!(html.contains(r#"aria-current="page""#));
        assert!(
            !html.contains(r#"action="/machines/rotate""#),
            "a read-only hub can't change the machine's key"
        );

        let mut full = entry();
        full.permission = Permission::Full;
        full.rotating_from = Some(full.fingerprint);
        full.old_hub_key = true;
        let rows = [Row {
            entry: full,
            reach: Reach::Offline {
                reason: "couldn't reach it".into(),
            },
            via: "HTTPS",
            last_answered: None,
            gap: Some("Pi runs sooth 1.0.0, older than this hub; update sooth there to manage it from here.".into()),
        }];
        let html = machines_page(MachinesPage {
            csrf: "tok",
            hub_name: "hub01",
            hub_fingerprint: "ab12".into(),
            rows: &rows,
            address: "",
            notice: None,
            error: None,
            ssh_key: None,
            health: Health::default(),
            hub_policy: UpdatePolicy {
                mode: UpdateMode::Off,
                available: None,
            },
        })
        .into_string();
        assert!(html.contains(r#"action="/machines/rotate""#));
        assert!(html.contains("Switching to a new key"));
        assert!(html.contains(r#"action="/machines/rotate-hub""#));
        assert!(html.contains("Knows this hub's old key"));
        assert!(html.contains("hasn't answered since this hub started"));
        assert!(html.contains("update sooth there"));
        assert!(
            !html.contains(r#"action="/machines/update""#),
            "an offline machine can't be updated"
        );
    }

    #[test]
    fn a_full_access_machine_that_answers_can_be_updated() {
        let mut full = entry();
        full.permission = Permission::Full;
        let mut facts = crate::machine::fake::FakeMachine::default().facts();
        facts.sooth_version = "0.1.0".into();
        facts.update = Some(UpdatePolicy {
            mode: UpdateMode::Notify,
            available: Some("9.9.9".into()),
        });
        let rows = [Row {
            entry: full,
            reach: Reach::Online { facts, millis: 3 },
            via: "HTTPS",
            last_answered: Some("just now".into()),
            gap: None,
        }];
        let html = machines_page(MachinesPage {
            csrf: "tok",
            hub_name: "hub01",
            hub_fingerprint: "ab12".into(),
            rows: &rows,
            address: "",
            notice: None,
            error: None,
            ssh_key: None,
            health: Health::default(),
            hub_policy: UpdatePolicy {
                mode: UpdateMode::Off,
                available: None,
            },
        })
        .into_string();
        assert!(html.contains(r#"action="/machines/update""#));
        assert!(html.contains("Older than this hub"));
        assert!(html.contains(r#"action="/machines/update-all""#));
        assert!(html.contains(r#"id="policy-pi""#));
        assert!(html.contains(r#"<option value="notify" selected>"#));
        assert!(html.contains("9.9.9 available"));
        assert!(
            html.contains(r#"id="policy-local""#),
            "the hub's own setting sits beside its version"
        );
        assert!(older_than_hub("0.1.0"));
        assert!(!older_than_hub(HUB_VERSION));
        assert!(!older_than_hub("99.0.0"));
        assert!(!older_than_hub("not a version"));
    }

    #[test]
    fn the_sidebar_says_which_machines_arent_answering() {
        assert_eq!(connection_status(&[]).into_string(), "");
        assert!(
            connection_status(&["Pi".into()])
                .into_string()
                .contains("Pi isn't answering")
        );
        assert!(
            connection_status(&["Pi".into(), "NAS".into()])
                .into_string()
                .contains("2 machines aren't answering")
        );
    }

    #[test]
    fn the_sidebar_lists_each_machine_with_a_dot() {
        let html = nav_machines(&[
            NavMachine {
                id: "pi-garage".into(),
                name: "Pi garage".into(),
                online: Some(false),
            },
            NavMachine {
                id: "nas".into(),
                name: "nas".into(),
                online: None,
            },
        ])
        .into_string();
        assert!(html.contains(r#"href="/services?m=pi-garage""#));
        assert!(html.contains(">PG<"), "monogram from the first two words");
        assert!(html.contains("machine-dot is-offline"));
        assert!(html.contains("Not checked yet"));
        assert_eq!(nav_machines(&[]).into_string(), "");
    }

    #[test]
    fn the_confirm_step_carries_the_fingerprint_it_showed() {
        let hello = Hello {
            hostname: "pi".into(),
            sooth_version: "2.0.0".into(),
            api_version: 1,
        };
        let html = confirm_page(ConfirmPage {
            csrf: "tok",
            address: "https://10.0.0.5:8421",
            agent_port: Some(8422),
            code: "AAAA-BBBB-CCCC",
            fingerprint: "ab12 cd34".into(),
            hello: &hello,
            name: "pi",
            error: None,
            health: Health::default(),
        })
        .into_string();
        assert!(html.contains(r#"name="fingerprint" value="ab12 cd34""#));
        assert!(html.contains(r#"name="code" value="AAAA-BBBB-CCCC""#));
        assert!(html.contains(r#"name="agent_port" value="8422""#));
    }

    #[test]
    fn a_read_only_machine_shows_its_update_setting_without_a_choice() {
        let mut facts = crate::machine::fake::FakeMachine::default().facts();
        facts.update = Some(UpdatePolicy {
            mode: UpdateMode::Auto,
            available: None,
        });
        let row = Row {
            entry: entry(),
            reach: Reach::Online { facts, millis: 3 },
            via: "HTTPS",
            last_answered: None,
            gap: None,
        };
        let html = machine_row(&row, "tok").into_string();
        assert!(html.contains("Updates: Auto"));
        assert!(!html.contains("update-policy"));
    }

    #[test]
    fn the_update_report_says_what_each_machine_and_the_hub_did() {
        let machines = vec![
            (
                "Pi".to_string(),
                AgentUpdate::Updated {
                    from: "2.0.0".into(),
                    to: "2.1.0".into(),
                },
            ),
            (
                "Nas".to_string(),
                AgentUpdate::Failed("couldn't reach GitHub".into()),
            ),
            (
                "Box".to_string(),
                AgentUpdate::Skipped("this hub may only look at it".into()),
            ),
        ];
        let html = update_report(&machines, &HubUpdate::Held(vec!["Nas".into()])).into_string();
        assert!(html.contains("installed sooth 2.1.0 (from 2.0.0)"));
        assert!(html.contains("didn't update: couldn't reach GitHub"));
        assert!(html.contains("left alone: this hub may only look at it."));
        assert!(html.contains("because Nas didn't update"));
    }
}
