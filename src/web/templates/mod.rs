//! Shared rendering: the page shell/sidebar, and small widgets reused by
//! every section (status badges, action/delete forms, the kebab menu, error
//! pages). Section-specific templates live in sibling modules.

pub mod bulk;
pub mod compare;
pub mod containers;
pub mod detail;
pub mod environment;
pub mod generic;
pub mod gitsync;
pub mod icons;
pub mod images;
pub mod imagetags;
pub mod list;
pub mod logs;
pub mod machine;
pub mod machines;
pub mod networks;
pub mod overview;
pub mod pods;
pub mod ports;
pub mod registries;
pub mod remote_unit;
pub mod scope;
pub mod secrets;
pub mod selfupdate;
pub mod services;
pub mod settings;
pub mod starters;
pub mod tagspage;
pub mod volumes;

use axum::http::StatusCode;
use maud::{DOCTYPE, Markup, html};
use uuid::Uuid;

use crate::health::Health;
use crate::hostenv::EnvVar;
use crate::imageinfo::UpdateCheck;
use crate::quadlet::autoupdate::AutoUpdateMode;
use crate::quadlet::ports::{PortMapping, Protocol, SplitPorts, Why};
use crate::quadlet::{QuadletUnit, UnitKind};
use crate::systemd::UnitStatus;
use crate::web::core;

pub use icons::{Icon, brand_mark, favicon_href, icon};

/// Which sidebar link (if any) is "active" for the current page. `None` for
/// pages outside the sidebar entirely (login, the generic `/units` fallback,
/// error pages).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavItem {
    Overview,
    Services,
    Machine,
    Machines,
    ImageTags,
    Volumes,
    Networks,
    Images,
    Ports,
    Environment,
    Secrets,
    Registries,
    GitSync,
    /// Not part of `sections()` -- rendered as its own control in the sidebar
    /// footer, not the main nav list.
    Settings,
}

impl NavItem {
    pub fn href(self) -> &'static str {
        match self {
            NavItem::Overview => "/",
            NavItem::Services => "/services",
            NavItem::Machine => "/machine",
            NavItem::Machines => "/machines",
            NavItem::ImageTags => "/tags",
            NavItem::Volumes => "/volumes",
            NavItem::Networks => "/networks",
            NavItem::Images => "/images",
            NavItem::Ports => "/ports",
            NavItem::Environment => "/environment",
            NavItem::Secrets => "/secrets",
            NavItem::Registries => "/registries",
            NavItem::GitSync => "/git-sync",
            NavItem::Settings => "/settings",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            NavItem::Overview => "Overview",
            NavItem::Services => "Services",
            NavItem::Machine => "Machine",
            NavItem::Machines => "Machines",
            NavItem::ImageTags => "Images & tags",
            NavItem::Volumes => "Volumes",
            NavItem::Networks => "Networks",
            NavItem::Images => "Images",
            NavItem::Ports => "Ports",
            NavItem::Environment => "Environment",
            NavItem::Secrets => "Secrets & env",
            NavItem::Registries => "Registries",
            NavItem::GitSync => "Git Sync",
            NavItem::Settings => "Settings",
        }
    }

    fn nav_icon(self) -> Icon {
        match self {
            NavItem::Overview => Icon::Overview,
            NavItem::Services => Icon::Services,
            NavItem::Machine => Icon::Monitor,
            NavItem::Machines => Icon::Link,
            NavItem::ImageTags => Icon::Images,
            NavItem::Volumes => Icon::Volumes,
            NavItem::Networks => Icon::Networks,
            NavItem::Images => Icon::Images,
            NavItem::Ports => Icon::Ports,
            NavItem::Environment => Icon::Environment,
            NavItem::Secrets => Icon::Secrets,
            NavItem::Registries => Icon::Registries,
            NavItem::GitSync => Icon::GitSync,
            NavItem::Settings => Icon::Settings,
        }
    }

    /// The sidebar's grouped sections, in order: a small caps label, then
    /// its links. Fleet-wide pages first, then this machine's own resources,
    /// then configuration. Settings is not here -- it's its own control in
    /// the sidebar footer.
    fn sections() -> [(&'static str, &'static [NavItem]); 3] {
        [
            (
                "Fleet",
                &[
                    NavItem::Overview,
                    NavItem::Services,
                    NavItem::Machines,
                    NavItem::Ports,
                    NavItem::ImageTags,
                ],
            ),
            ("This machine", &[NavItem::Machine]),
            ("Configuration", &[NavItem::GitSync, NavItem::Secrets]),
        ]
    }

    /// The sidebar entry that stands for this page: the machine's own
    /// resource pages sit under Machine (its tabs, see [`machine_tabs`]),
    /// Registries and host variables under Secrets & env (see
    /// [`config_tabs`]), everything else is its own entry.
    pub fn sidebar_entry(self) -> NavItem {
        match self {
            NavItem::Volumes | NavItem::Networks | NavItem::Images => NavItem::Machine,
            NavItem::Registries | NavItem::Environment => NavItem::Secrets,
            other => other,
        }
    }

    /// The sidebar item to highlight for a unit of a given kind -- the nav
    /// analogue of `core::section_path`, so a detail page's active link
    /// follows the loaded unit's real kind. `None` for Kube (no section).
    pub fn for_kind(kind: UnitKind) -> Option<NavItem> {
        match kind {
            UnitKind::Container | UnitKind::Pod => Some(NavItem::Services),
            UnitKind::Volume => Some(NavItem::Volumes),
            UnitKind::Network => Some(NavItem::Networks),
            UnitKind::Image | UnitKind::Build => Some(NavItem::Images),
            UnitKind::Kube => None,
        }
    }
}

/// The list page a unit of this kind belongs under, as `(href, label)` -- the
/// target of the "Back" link on that unit's detail/logs/edit pages. Kube has
/// no sidebar section, so it points at the generic `/units` list.
pub fn section_back_target(kind: UnitKind) -> (&'static str, &'static str) {
    match NavItem::for_kind(kind) {
        Some(nav) => (nav.href(), nav.label()),
        None => ("/units", "All units"),
    }
}

/// The `<head>` shared by every full page. The bundled `app.js` carries htmx,
/// its SSE extension, and CodeMirror; the inline script resolves the saved
/// theme *preference* (`light` / `dark` / `system`) into an effective
/// light/dark theme and stamps both on `<html>` before first paint (a
/// deferred script would run too late and flash the wrong theme).
fn head_tag(title: &str) -> Markup {
    html! {
        head {
            meta charset="utf-8";
            meta name="viewport" content="width=device-width, initial-scale=1";
            title { (title) " · Sooth" }
            link rel="icon" type="image/svg+xml" href=(favicon_href());
            script {
                (maud::PreEscaped(
                    "try{var p=localStorage.getItem('sooth-theme');\
                     if(p!=='light'&&p!=='dark'&&p!=='system')p='system';\
                     var eff=p==='system'?(matchMedia('(prefers-color-scheme: dark)').matches?'dark':'light'):p;\
                     document.documentElement.dataset.theme=eff;\
                     document.documentElement.dataset.themePref=p;}catch(e){}"
                ))
            }
            link rel="stylesheet" href="/static/style.css";
            script src="/static/app.js" defer {}
        }
    }
}

/// The page shell: doctype, head, sidebar, and the page's own content.
/// `active` highlights the current sidebar link; pages outside the sidebar
/// pass `None`.
/// `health` is `None` only for pages rendered outside `AppState` (currently
/// just `error_page`) -- everywhere else it's `Some(state.health)`, so the
/// banners below reflect the real, once-at-startup snapshot rather than a
/// guess.
pub fn shell(title: &str, active: Option<NavItem>, health: Option<Health>, body: Markup) -> Markup {
    html! {
        (DOCTYPE)
        html lang="en" {
            (head_tag(title))
            body hx-ext="sse" sse-connect="/events" {
                div.app-shell {
                    div.nav-scrim data-nav-scrim {}
                    nav.sidebar {
                        a.brand href="/" { (brand_mark()) span { "Sooth" } }
                        div.nav-list {
                            @for (label, items) in NavItem::sections() {
                                div.nav-section-label { (label) }
                                ul.nav-group {
                                    @for item in items {
                                        li {
                                            a href=(item.href())
                                                aria-current=[active.filter(|a| a.sidebar_entry() == *item).map(|_| "page")] {
                                                (icon(item.nav_icon())) span { (item.label()) }
                                            }
                                        }
                                    }
                                }
                                // The paired machines, under this hub's own
                                // (see `handlers::machines::nav`).
                                @if items.contains(&NavItem::Machine) {
                                    div.nav-machines hx-get="/machines/nav"
                                        hx-trigger="load, sse:machines-changed" hx-swap="innerHTML" {}
                                }
                            }
                        }
                        // How the live connections stand: this browser's to
                        // the hub (`frontend/connection.js` shows the first
                        // line while the event stream is down) and the hub's
                        // to its machines (`handlers::machines::status`).
                        div.conn {
                            div.conn-hub role="status" {
                                span.machine-dot.is-offline aria-hidden="true" {}
                                "Reconnecting to this hub…"
                            }
                            div.conn-machines hx-get="/machines/status"
                                hx-trigger="load, sse:machines-changed" hx-swap="innerHTML" {}
                        }
                        div.sidebar-version { "v" (env!("CARGO_PKG_VERSION")) }
                        div.sidebar-footer {
                            a class={
                                "btn-icon"
                                (if health.is_some_and(|h| h.has_warning()) { " has-warning" } else { "" })
                            } href="/settings"
                                aria-current=[(active == Some(NavItem::Settings)).then_some("page")]
                                title=(if health.is_some_and(|h| h.has_warning()) {
                                    "Settings — a host dependency needs attention"
                                } else {
                                    "Settings"
                                }) { (icon(Icon::Settings)) }
                            button.btn-icon.theme-toggle type="button" data-theme-toggle
                                title="Theme: click to cycle Light / Dark / System"
                                aria-label="Change theme (Light / Dark / System)" {
                                span.i-sun { (icon(Icon::Sun)) }
                                span.i-moon { (icon(Icon::Moon)) }
                                span.i-monitor { (icon(Icon::Monitor)) }
                            }
                            span.spacer {}
                            form method="post" action="/logout" {
                                button.btn-link type="submit" { (icon(Icon::LogOut)) span { "Log out" } }
                            }
                        }
                    }
                    div.content {
                        div.content-topbar {
                            button.btn-icon type="button" data-nav-toggle aria-label="Open menu" {
                                (icon(Icon::Menu))
                            }
                            a.brand href="/" { (brand_mark()) span { "Sooth" } }
                        }
                        div.content-inner {
                            @if let Some(h) = health { (health_banners(h)) }
                            (body)
                        }
                    }
                }
            }
        }
    }
}

pub fn csrf_input(csrf: &str) -> Markup {
    html! { input type="hidden" name="csrf_token" value=(csrf); }
}

/// A small "← Back to X" button, shown at the very top of a page that sits
/// below a section list in the nav tree (a unit's detail/logs/edit pages and
/// the "New" pages). The target is structural -- the page's natural parent,
/// not wherever the user actually came from.
pub fn back_link(href: &str, label: &str) -> Markup {
    html! {
        a.back-link.btn.btn-sm href=(href) {
            (icon(Icon::ArrowLeft)) span { "Back to " (label) }
        }
    }
}

/// A page's title bar: `<h1>` plus a right-aligned slot for actions (a
/// "+ New" button, a status badge, ...). Used by every full page so headers
/// stay identical across sections.
/// The tab bar every page about this machine carries under its header:
/// the Machine page itself, then its resource lists. `active` is `None`
/// for the All units list.
pub fn machine_tabs(active: Option<NavItem>) -> Markup {
    let tabs: [(Option<NavItem>, &str, &str); 5] = [
        (Some(NavItem::Machine), "/machine", "Overview"),
        (Some(NavItem::Volumes), "/volumes", "Volumes"),
        (Some(NavItem::Networks), "/networks", "Networks"),
        (Some(NavItem::Images), "/images", "Images & builds"),
        (None, "/units", "All units"),
    ];
    html! {
        nav.tab-bar.machine-tabs aria-label="This machine" {
            @for (item, href, label) in tabs {
                a href=(href) aria-current=[(item == active).then_some("page")] { (label) }
            }
        }
    }
}

/// The tab bar of the Secrets & env pages: secrets, registry logins and
/// host variables are all values that stay on this machine.
pub fn config_tabs(active: NavItem) -> Markup {
    let tabs = [
        (NavItem::Secrets, "Secrets"),
        (NavItem::Registries, "Registries"),
        (NavItem::Environment, "Host variables"),
    ];
    html! {
        nav.tab-bar.machine-tabs aria-label="Secrets & env" {
            @for (item, label) in tabs {
                a href=(item.href()) aria-current=[(item == active).then_some("page")] { (label) }
            }
        }
    }
}

pub fn page_header(title: &str, actions: Markup) -> Markup {
    html! {
        div.page-header {
            h1 { (title) }
            div.actions { (actions) }
        }
    }
}

#[derive(Clone, Copy)]
pub enum BannerKind {
    Error,
    Success,
    Info,
    Warn,
}

pub fn banner(kind: BannerKind, message: &str) -> Markup {
    let class = match kind {
        BannerKind::Error => "banner banner-error",
        BannerKind::Success => "banner banner-success",
        BannerKind::Info => "banner banner-info",
        BannerKind::Warn => "banner banner-warn",
    };
    html! { div class=(class) { (message) } }
}

/// Warning banners for the two host dependencies `Health` checks -- rendered
/// at the top of every page's content area (see `shell`) so they're seen
/// without a dedicated visit to Settings. Silent (no markup) when a check
/// passed or couldn't be determined; see `Health` and `settings::health_card`
/// for the fuller Settings-page write-up of the same checks.
fn health_banners(health: Health) -> Markup {
    html! {
        @if !health.podman_generator_found {
            (banner(
                BannerKind::Warn,
                "Podman's quadlet generator wasn't found on this host, so new and edited units \
                 skip dry-run validation against it — structural checks still run. See Settings \
                 for details.",
            ))
        }
        @if health.linger_enabled == Some(false) {
            (banner(
                BannerKind::Warn,
                "Linger isn't enabled for this user, so Sooth and everything it manages will \
                 stop when you log out. Run `loginctl enable-linger $USER` to keep them running.",
            ))
        }
    }
}

/// A systemd service name like `myapp.service` is not a valid bare CSS
/// identifier (the `.` reads as a class selector to `querySelector`, and
/// instance units can contain `@`), so it can't be used directly in an
/// `id`/`hx-target` pair -- only in places matched by plain string equality
/// (SSE event names). This gives every unit a stable, selector-safe DOM id.
pub fn dom_id(service: &str) -> String {
    let safe: String = service
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    format!("status-{safe}")
}

/// A friendly label + `.badge-*` variant for a unit's live state. The raw
/// systemd `active/sub` states are kept in the badge's `title`.
fn status_display(status: &UnitStatus) -> (&'static str, &'static str) {
    if status.is_failed() {
        ("badge-failed", "Failed")
    } else if status.is_active() {
        ("badge-running", "Running")
    } else if status.load_state == "not-found" {
        ("badge-unknown", "Not loaded")
    } else {
        match status.active_state.as_str() {
            "activating" => ("badge-stopped", "Starting"),
            "deactivating" => ("badge-stopped", "Stopping"),
            _ => ("badge-stopped", "Stopped"),
        }
    }
}

pub(crate) fn now_usec() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or_default()
}

/// A short, rough span: "45s", "12 min", "3h", "6 days".
pub(crate) fn rough_span(usec: u64) -> String {
    let secs = usec / 1_000_000;
    match secs {
        0..60 => format!("{secs}s"),
        60..3600 => format!("{} min", secs / 60),
        3600..86_400 => format!("{}h", secs / 3600),
        _ => {
            let days = secs / 86_400;
            if days == 1 {
                "1 day".to_string()
            } else {
                format!("{days} days")
            }
        }
    }
}

/// The second line of a status cell, under the state word: how long a
/// running unit has been up, and for a failed one why and when. Empty when
/// there's nothing worth saying (a transitional state, an unknown time).
pub(crate) fn status_detail(status: &UnitStatus, now: u64) -> String {
    let ago = |t: u64| (t > 0 && t <= now).then(|| rough_span(now - t));
    if status.is_failed() {
        match (status.failure.as_deref(), ago(status.state_change_usec)) {
            (Some(why), Some(when)) => format!("{why} \u{b7} {when} ago"),
            (Some(why), None) => why.to_string(),
            (None, Some(when)) => format!("{when} ago"),
            (None, None) => String::new(),
        }
    } else if status.is_active() {
        ago(status.active_since_usec)
            .map(|span| format!("up {span}"))
            .unwrap_or_default()
    } else {
        String::new()
    }
}

fn status_inner(status: &UnitStatus) -> Markup {
    let (_, label) = status_display(status);
    let detail = status_detail(status, now_usec());
    html! {
        span.status-word { (label) }
        @if !detail.is_empty() { span.status-detail { (detail) } }
    }
}

/// The live-updating status cell for one unit: a status dot and a word
/// ("Running"), with the detail under it ("up 6 days", "exit 1 \u{b7} 2h
/// ago"). Rendered inline on list/detail pages and as the payload of
/// `status-{service}` SSE events, so both paths converge on identical
/// markup.
pub fn status_badge(service: &str, status: &UnitStatus) -> Markup {
    let (variant, _) = status_display(status);
    let raw = format!("{}/{}", status.active_state, status.sub_state);
    html! {
        span id=(dom_id(service)) class={"badge status " (variant)} title=(raw)
            sse-swap={"status-" (service)} hx-swap="outerHTML" {
            (status_inner(status))
        }
    }
}

/// A status cell with no SSE wiring -- for a unit shown more than once on a
/// page (e.g. a pod member on every one of its pod's port rows), where
/// `status_badge`'s id would repeat. The surrounding fragment has to
/// re-render itself to stay current.
pub fn plain_status_badge(status: &UnitStatus) -> Markup {
    let (variant, _) = status_display(status);
    let raw = format!("{}/{}", status.active_state, status.sub_state);
    html! { span class={"badge status " (variant)} title=(raw) { (status_inner(status)) } }
}

/// A small "Autostart" pill shown next to a unit's actions when its quadlet
/// file carries an `[Install]` / `WantedBy=` -- the rootless stand-in for
/// `systemctl is-enabled` (which always reports `generated` for these).
pub fn autostart_pill(enabled: bool) -> Markup {
    html! {
        @if enabled {
            span.chip title="Starts on login (has an [Install] section)" { "Autostart" }
        }
    }
}

/// The list-table form of [`autostart_pill`]: just an icon, same tooltip.
pub fn autostart_icon(enabled: bool) -> Markup {
    html! {
        @if enabled {
            span.status-icon title="Autostart -- starts on login (has an [Install] section)" {
                (icon(Icon::Power))
            }
        }
    }
}

/// `text` with a soft line break offered after each `/` -- for image
/// references and paths in narrow table columns, which otherwise can't wrap
/// and squeeze the name column instead.
pub fn soft_wrap_path(text: &str) -> Markup {
    html! {
        @for (i, part) in text.split('/').enumerate() {
            @if i > 0 { "/" wbr; }
            (part)
        }
    }
}

/// A unit kind's round, tinted icon -- the list tables' stand-in for a Kind
/// column (`templates::list::kind_icon` picks the glyph).
pub fn kind_dot(kind: UnitKind) -> Markup {
    html! {
        span class={"kind-dot kind-" (kind.extension())} title=(kind.primary_section()) {
            (icon(list::kind_icon(kind)))
        }
    }
}

/// Reads a container's current `[Container]` `AutoUpdate=` policy from the
/// parsed model (`None` == off / absent / unrecognised).
pub(crate) fn autoupdate_mode(unit: &QuadletUnit) -> Option<AutoUpdateMode> {
    unit.section("Container")
        .and_then(|s| s.get("AutoUpdate"))
        .and_then(AutoUpdateMode::parse)
}

/// The container detail-page auto-update control: a `<select>` (Off / Registry
/// / Local) that posts its new value over htmx and swaps itself with the
/// re-rendered control (the same shape as `actions` returning `action_row`).
/// Shown only for Container units -- `core::set_container_autoupdate` rejects
/// other kinds.
pub fn autoupdate_control(unit: &QuadletUnit, csrf: &str) -> Markup {
    let base = core::unit_url(unit);
    let current = autoupdate_mode(unit);
    html! {
        form.inline-form.autoupdate-control.is-on[current.is_some()] hx-post={(base) "/autoupdate"}
            hx-trigger="change" hx-target="this" hx-swap="outerHTML" {
            (csrf_input(csrf))
            span.autoupdate-label {
                (icon(Icon::AutoUpdate))
                span { "Auto-update" }
            }
            span.autoupdate-select {
                select name="mode" aria-label="Auto-update policy" {
                    option value="off" selected[current.is_none()] { "Off" }
                    option value="registry" selected[current == Some(AutoUpdateMode::Registry)] { "Registry" }
                    option value="local" selected[current == Some(AutoUpdateMode::Local)] { "Local" }
                }
                (icon(Icon::ChevronDown))
            }
        }
    }
}

/// A read-only icon for list rows showing a container's `AutoUpdate=` policy
/// (named in its tooltip) when one is set -- nothing for "off" or for a
/// non-container unit (which has no `[Container]` section).
pub fn autoupdate_icon(unit: &QuadletUnit) -> Markup {
    html! {
        @if let Some(m) = autoupdate_mode(unit) {
            span.status-icon title={"Auto-update: " (m.as_str()) " -- updates when podman-auto-update runs"} {
                (icon(Icon::AutoUpdate))
            }
        }
    }
}

/// One systemd action, as a small htmx form that swaps the freshly rendered
/// status badge in place. `btn_class` is the semantic `.btn .btn-sm .btn-*`
/// combo -- the same on detail pages and in the kebab menu.
fn action_form(
    base_url: &str,
    service: &str,
    action: &str,
    label: &str,
    ic: Icon,
    csrf: &str,
    btn_class: &str,
) -> Markup {
    html! {
        form.inline-form hx-post={(base_url) "/" (action)} hx-target={"#" (dom_id(service))} hx-swap="outerHTML" {
            (csrf_input(csrf))
            button class=[(!btn_class.is_empty()).then_some(btn_class)] type="submit" {
                (icon(ic)) span { (label) }
            }
        }
    }
}

/// A `<datalist>` of the group paths currently in use, referenced by the
/// free-text group fields (`list="known-groups"`) -- the toolbar's "Add
/// group", the New/Edit pages' group field, and the group kebab's "new
/// parent". Rendered once per page.
pub fn known_groups_datalist(groups: &[String]) -> Markup {
    html! {
        datalist id="known-groups" {
            @for g in groups {
                option value=(g) {}
            }
        }
    }
}

/// A group-picking field for a create/add form that has no existing unit to
/// move yet, just a local field value to set: a plain text input with a
/// `<datalist>` (the no-JS fallback -- pick a suggestion or type any new
/// path) progressively enhanced into the same picker-with-an-add-field
/// control [`group_picker`] uses, so choosing an existing group or filing
/// under a brand-new one both stay one click away. Not `group_move_menu`
/// reused directly (there's no unit/group to POST a move for here, just a
/// field), but it shares its CSS classes (`.group-picker`, `.group-opt`, …)
/// for an identical look, and its open disclosure gets the same
/// outside-click-to-close handling from `frontend/groups.js` for free.
/// Shared by the New/Edit Pod pages (`required: false` -- a pod can live at
/// the quadlet-dir root) and the Git Sync "Add" form (`required: true` --
/// syncing into the root isn't offered) -- `frontend/podpicker.js`'s
/// `initPodGroupField` scans for any `[data-group-field]` on the page, not
/// just pods', so it activates wherever this markup shows up with no extra
/// wiring.
pub fn group_field(prefill: &str, known: &[String], required: bool) -> Markup {
    let hint = if required {
        "(subdirectory to use)"
    } else {
        "(optional subdirectory)"
    };
    // A required field has no "root" choice, so an empty one reads as
    // "nothing picked yet" rather than looking like root was selected.
    let empty_label = if required {
        "choose a group…"
    } else {
        "root"
    };
    html! {
        div.field data-group-field {
            label for="group" { "Group " span.field-hint { (hint) } }
            input.input type="text" id="group" name="group" list="known-groups"
                value=(prefill) placeholder="e.g. media/arr" required[required]
                autocomplete="off" autocapitalize="off" spellcheck="false"
                data-group-source;
            (known_groups_datalist(known))
            details.group-picker hidden data-group-picker {
                summary.btn.btn-ghost.btn-sm {
                    (icon(Icon::Folder))
                    span data-group-picker-label data-empty-label=(empty_label) {
                        @if prefill.is_empty() { (empty_label) } @else { (prefill) }
                    }
                    (icon(Icon::ChevronDown))
                }
                div.group-picker-panel {
                    div.group-picker-list {
                        @if !required {
                            button.group-opt type="button" data-group-choice="" { "root" }
                        }
                        @for g in known {
                            button.group-opt type="button" data-group-choice=(g) { (g) }
                        }
                    }
                    div.group-picker-new {
                        input.input.input-sm type="text" placeholder="new group…" data-group-new-input
                            autocomplete="off" autocapitalize="off" spellcheck="false";
                        button.btn.btn-sm type="button" data-group-new-add { "Add" }
                    }
                }
            }
        }
    }
}

/// The group-move control: a disclosure whose summary shows the unit's
/// current group, opening a panel that lists every other group (one click
/// moves) plus a field to file it under a brand-new one. Shared by the
/// detail page and the list-row kebab -- `live` is the only difference:
///
/// * `false` (detail page): the choices are plain POST forms, so
///   `core::move_unit` redirects back to the (unchanged) detail URL, now
///   rendered under the new group.
/// * `true` (row kebab): the choices post over htmx with `hx-swap="none"`,
///   so nothing navigates -- `move_group` returns `204`, `UnitsChanged` is
///   broadcast, and the table's `sse:units-changed` trigger redraws the row
///   in place. The `.group-picker` panel styling is reused verbatim; extra
///   rules scope its summary to look like the other kebab rows.
fn group_move_menu(
    base_url: &str,
    current_group: &str,
    csrf: &str,
    known: &[String],
    live: bool,
) -> Markup {
    let label = if current_group.is_empty() {
        "root"
    } else {
        current_group
    };
    let action = format!("{base_url}/move");
    // Each `<form>` gets either `method`/`action` (plain POST) or
    // `hx-post`/`hx-swap` (htmx), never both.
    let form_attrs = |markup: Markup| {
        html! {
            @if live {
                form.group-picker-list hx-post=(action) hx-swap="none" { (markup) }
            } @else {
                form.group-picker-list method="post" action=(action) { (markup) }
            }
        }
    };
    let new_form_attrs = |markup: Markup| {
        html! {
            @if live {
                form.group-picker-new hx-post=(action) hx-swap="none" { (markup) }
            } @else {
                form.group-picker-new method="post" action=(action) { (markup) }
            }
        }
    };
    html! {
        details.group-picker {
            summary.btn.btn-ghost.btn-sm {
                (icon(Icon::Folder)) span title=(label) { (label) } (icon(Icon::ChevronDown))
            }
            div.group-picker-panel {
                (form_attrs(html! {
                    (csrf_input(csrf))
                    @if !current_group.is_empty() {
                        button.group-opt type="submit" name="group" value="" { "root" }
                    }
                    @for g in known {
                        @if g.as_str() != current_group {
                            button.group-opt type="submit" name="group" value=(g) { (g) }
                        }
                    }
                }))
                (new_form_attrs(html! {
                    (csrf_input(csrf))
                    input.input.input-sm type="text" name="group" placeholder="new group…"
                        aria-label="New group" autocomplete="off" autocapitalize="off"
                        spellcheck="false" required;
                    button.btn.btn-sm type="submit" { "Add" }
                }))
            }
        }
    }
}

/// The detail-page group control -- see `group_move_menu`.
pub fn group_picker(base_url: &str, current_group: &str, csrf: &str, known: &[String]) -> Markup {
    group_move_menu(base_url, current_group, csrf, known, false)
}

fn delete_form(base_url: &str, csrf: &str, btn_class: &str) -> Markup {
    html! {
        form.inline-form
            method="post"
            action={(base_url) "/delete"}
            onsubmit="return confirm('Delete this quadlet file? This cannot be undone.')" {
            (csrf_input(csrf))
            button class=[(!btn_class.is_empty()).then_some(btn_class)] type="submit" {
                (icon(Icon::Trash)) span { "Delete" }
            }
        }
    }
}

/// The status-dependent action forms (start-or-stop+restart, then
/// enable-or-disable) -- shared by the kebab menu and the detail-page action
/// row. Every button carries its semantic `.btn-*` variant (green Start, red
/// Stop, yellow Restart, blue Enable/Disable) in both places; the kebab's own
/// CSS keeps them full-width in the menu panel.
fn unit_action_forms(base: &str, service: &str, status: &UnitStatus, csrf: &str) -> Markup {
    let cls = |variant: &str| format!("btn btn-sm {variant}");
    html! {
        @if status.is_active() {
            (action_form(base, service, "stop", "Stop", Icon::Stop, csrf, &cls("btn-stop")))
            (action_form(base, service, "restart", "Restart", Icon::Restart, csrf, &cls("btn-restart")))
        } @else {
            (action_form(base, service, "start", "Start", Icon::Play, csrf, &cls("btn-start")))
        }
        @if status.is_autostart_enabled() {
            (action_form(base, service, "disable", "Disable", Icon::Power, csrf, &cls("btn-enable")))
        } @else {
            (action_form(base, service, "enable", "Enable", Icon::Power, csrf, &cls("btn-enable")))
        }
    }
}

/// Just the kebab's status-dependent forms, no wrapper -- the payload of
/// `GET {unit}/actions?style=menu`. Swapped into `.menu-actions` on a status
/// change so the Start/Stop choice tracks live state *without* re-rendering
/// (and thereby closing) the whole `<details>` menu.
pub fn kebab_action_forms(unit: &QuadletUnit, status: &UnitStatus, csrf: &str) -> Markup {
    unit_action_forms(&core::unit_url(unit), &unit.service_name(), status, csrf)
}

/// The per-row quick-actions menu: a native `<details>` disclosure, no JS
/// needed. Every URL is built from `core::unit_url`, so this works
/// identically regardless of which section the unit belongs to. Only the
/// status-dependent forms live in a live-refreshing `.menu-actions` slot;
/// the `<details>` and the Edit/Logs/Delete links are never replaced, so an
/// open menu stays open through a status change.
pub fn kebab_menu(
    unit: &QuadletUnit,
    status: &UnitStatus,
    csrf: &str,
    known_groups: &[String],
) -> Markup {
    let base = core::unit_url(unit);
    let service = unit.service_name();
    html! {
        details.menu {
            summary aria-label="Actions" { (icon(Icon::More)) }
            div.menu-panel {
                @if !unit.is_template() {
                    div.menu-actions hx-get={(base) "/actions?style=menu"}
                        hx-trigger={"sse:status-" (service) " delay:300ms"} hx-swap="innerHTML" {
                        (unit_action_forms(&base, &service, status, csrf))
                    }
                }
                @if !unit.is_template() && has_registry_image(unit) {
                    (image_update_slot(&base, ImageUpdateView::Unchecked, csrf))
                }
                a href={(base) "/edit"} { (icon(Icon::Edit)) span { "Edit" } }
                a href={(base) "/logs"} { (icon(Icon::Logs)) span { "Logs" } }
                @if !unit.is_template() {
                    (group_move_menu(&base, &unit.group, csrf, known_groups, true))
                }
                (delete_form(&base, csrf, "danger"))
            }
        }
    }
}

/// Whether a unit is a container whose image comes from a registry -- not a
/// `.build` quadlet -- i.e. one the kebab offers an update check for.
fn has_registry_image(unit: &QuadletUnit) -> bool {
    unit.kind == UnitKind::Container
        && unit
            .section("Container")
            .and_then(|s| s.get("Image"))
            .is_some_and(|i| !i.trim().ends_with(".build"))
}

/// What the kebab's image-update slot shows.
pub enum ImageUpdateView<'a> {
    /// Just the "Check for update" row.
    Unchecked,
    /// The answer to a check.
    Checked(&'a UpdateCheck),
    /// The update ran: pulled, and restarted if the unit was up.
    Updated { restarted: bool },
    /// The pull failed; podman's message.
    UpdateFailed(&'a str),
}

/// The kebab's image-update slot: a "Check for update" row that swaps itself
/// for the answer (`GET {unit}/image-update`), which offers an "Update"
/// button when the registry has a newer image (`POST {unit}/image-update`:
/// pull, then restart the unit if it's running or failed). Every response is
/// this same `.menu-update` element, swapped in place so the menu stays open.
pub fn image_update_slot(base: &str, view: ImageUpdateView<'_>, csrf: &str) -> Markup {
    let check = |label: &str, ic: Icon| {
        html! {
            button type="button" hx-get={(base) "/image-update"}
                hx-target="closest .menu-update" hx-swap="outerHTML" hx-disabled-elt="this"
                title="Ask the registry whether this image's tag has a newer image" {
                (icon(ic)) span.menu-idle { (label) } span.menu-busy { "Checking…" }
            }
        }
    };
    let update = |label: &str| {
        html! {
            form hx-post={(base) "/image-update"}
                hx-target="closest .menu-update" hx-swap="outerHTML" hx-disabled-elt="find button" {
                (csrf_input(csrf))
                button.btn.btn-sm.btn-enable type="submit"
                    title="Pull the new image, then restart the container if it's running" {
                    (icon(Icon::AutoUpdate)) span.menu-idle { (label) } span.menu-busy { "Updating…" }
                }
            }
        }
    };
    html! {
        div.menu-update {
            @match view {
                ImageUpdateView::Unchecked => (check("Check for update", Icon::Refresh)),
                ImageUpdateView::Checked(UpdateCheck::UpToDate) => {
                    (check("Image up to date", Icon::Check))
                }
                ImageUpdateView::Checked(UpdateCheck::Available) => {
                    p.menu-note.ok { "A newer image is available." }
                    (update("Update"))
                }
                ImageUpdateView::Checked(UpdateCheck::NotPulled) => {
                    p.menu-note { "The image isn't pulled yet." }
                    (update("Pull image"))
                }
                ImageUpdateView::Checked(UpdateCheck::Unsupported(why)) => {
                    p.menu-note { "Can't check for updates: " (why) "." }
                }
                ImageUpdateView::Checked(UpdateCheck::Failed(msg)) => {
                    p.menu-note.error { (msg) }
                    (check("Check again", Icon::Refresh))
                }
                ImageUpdateView::Updated { restarted } => {
                    p.menu-note.ok {
                        (icon(Icon::Check))
                        @if restarted { "Updated and restarted." } @else { "Updated; used on next start." }
                    }
                }
                ImageUpdateView::UpdateFailed(msg) => {
                    p.menu-note.error { (msg) }
                    (update("Retry update"))
                }
            }
        }
    }
}

/// The per-row actions menu for a *group directory* header: add a subgroup,
/// rename its leaf, re-parent it, or delete it (empty groups only). Each is a
/// small htmx form (`hx-swap="none"`) that leans on the `units-changed` SSE
/// refresh; `hx-on::htmx:response-error` surfaces a rejected change.
pub fn group_kebab(path: &str, csrf: &str) -> Markup {
    let leaf = path.rsplit('/').next().unwrap_or(path);
    html! {
        details.menu.group-menu {
            summary aria-label="Group actions" { (icon(Icon::More)) }
            div.menu-panel
                hx-on::response-error="alert('That group change was rejected — the name may be taken, invalid, the group still has units, or it is synced from git (see the Git Sync page).')" {
                form.group-menu-form hx-post="/groups" hx-swap="none" {
                    (csrf_input(csrf))
                    input type="hidden" name="parent" value=(path);
                    (icon(Icon::Plus))
                    input.input type="text" name="group" placeholder="subgroup…"
                        aria-label="New subgroup name" autocomplete="off" autocapitalize="off"
                        spellcheck="false" required;
                    button type="submit" { "Add" }
                }
                form.group-menu-form hx-post="/groups/rename" hx-swap="none" {
                    (csrf_input(csrf))
                    input type="hidden" name="group" value=(path);
                    (icon(Icon::Edit))
                    input.input type="text" name="name" value=(leaf)
                        aria-label="New group name" autocomplete="off" autocapitalize="off"
                        spellcheck="false" required;
                    button type="submit" { "Rename" }
                }
                form.group-menu-form hx-post="/groups/move" hx-swap="none" {
                    (csrf_input(csrf))
                    input type="hidden" name="group" value=(path);
                    (icon(Icon::Folder))
                    input.input type="text" name="parent" list="known-groups"
                        placeholder="new parent (blank = root)" aria-label="New parent group"
                        autocomplete="off" autocapitalize="off" spellcheck="false";
                    button type="submit" { "Move" }
                }
                form.inline-form
                    hx-post="/groups/delete" hx-swap="none"
                    onsubmit="return confirm('Delete this group directory? It must be empty of units.')" {
                    (csrf_input(csrf))
                    input type="hidden" name="group" value=(path);
                    button.danger type="submit" { (icon(Icon::Trash)) span { "Delete group" } }
                }
            }
        }
    }
}

/// The same actions as `kebab_menu`, laid out as plain buttons -- used on
/// detail pages where there's room and the extra visibility is welcome.
pub fn action_row(unit: &QuadletUnit, status: &UnitStatus, csrf: &str) -> Markup {
    html! {
        div.action-row {
            (unit_action_forms(
                &core::unit_url(unit),
                &unit.service_name(),
                status,
                csrf,
            ))
            (autostart_pill(status.is_autostart_enabled()))
            @if unit.kind == UnitKind::Container {
                (autoupdate_control(unit, csrf))
            }
        }
    }
}

/// The Edit / Logs / Delete row shown on every detail page.
pub fn detail_links(base_url: &str, csrf: &str) -> Markup {
    html! {
        div.detail-links {
            a.btn.btn-ghost.btn-sm href={(base_url) "/edit"} { (icon(Icon::Edit)) span { "Edit" } }
            (delete_form(base_url, csrf, "btn btn-danger btn-sm"))
        }
    }
}

pub fn login_page(error: Option<&str>) -> Markup {
    html! {
        (DOCTYPE)
        html lang="en" {
            (head_tag("Sign in"))
            body.login-body {
                main.login-card {
                    h1 { (brand_mark()) span { "Sooth" } }
                    @if let Some(msg) = error { (banner(BannerKind::Error, msg)) }
                    form method="post" action="/login" {
                        div.field {
                            label for="password" { "Password" }
                            input.input type="password" id="password" name="password" required autofocus;
                        }
                        button.btn.btn-primary.btn-block type="submit" { "Sign in" }
                    }
                }
            }
        }
    }
}

/// How many mappings [`ports_summary`] shows before folding the rest behind
/// a "+N more" toggle -- a pod publishing dozens of ports would otherwise
/// swallow the table's width and stretch its row several lines tall.
const PORTS_SHOWN: usize = 4;

/// A summary of a Container/Pod unit's declared `PublishPort=` entries, e.g.
/// `8080:80  53:53/udp` -- shared by the Services list column and the
/// Container/Pod detail Overview. When `active`, a static host port is
/// wrapped in a `data-host-port` span that `frontend/ports.js` turns into a
/// link (pill) to the same host on that port; when the unit isn't running
/// the same port renders as a greyed, unclickable pill instead. The
/// container-port half stays muted beside it.
///
/// Past [`PORTS_SHOWN`] the rest are hidden behind a "+N more" toggle (never
/// cut to a lone extra one). It's a visually-hidden checkbox plus a `<label>`
/// rather than a `<details>`, whose summary would have to come first and so
/// split the list where it opens: the hidden pills sit right after the shown
/// ones and the label last, so opening it just continues the list, with
/// "show less" at its end. Pure CSS (`.port-more-toggle:checked ~ …`).
pub fn ports_summary(unit: &QuadletUnit, active: bool) -> Markup {
    let mappings = crate::quadlet::ports::extract(std::slice::from_ref(unit));
    let pills: Vec<_> = mappings.iter().map(|m| (m, None)).collect();
    port_list(&pills, active, &unit.service_name())
}

/// A small (i) icon that explains `text` in a styled tooltip on hover or
/// keyboard focus (`frontend/tooltip.js`). Focusable so it works without a
/// mouse; `aria-label` carries the same text for screen readers.
pub fn info_tip(text: &str) -> Markup {
    html! {
        span.info-tip tabindex="0" role="img" aria-label=(text) data-tip=(text) {
            (icon(Icon::Info))
        }
    }
}

/// `80/tcp` -- how a pod port is named in [`port_why`] and the Ports
/// screen.
pub fn container_port_label(m: &PortMapping) -> String {
    format!("{}/{}", m.container_port, m.protocol.as_str())
}

/// Why a port `pod` publishes is shown against `member` (or, for `None`,
/// left on the pod) -- the tooltip on the Ports screen's Container cell and
/// on the Services list's split pills, so both explain it the same way.
pub fn port_why(why: Option<&Why>, member: &str, pod: &str, port: &str) -> String {
    match why {
        Some(Why::Assigned) => format!(
            "{pod} publishes {port}. Assigned to {member} by hand on the Ports screen \
             (saved by sooth, not in the quadlet)."
        ),
        Some(Why::Declared) => format!(
            "{pod} publishes {port}. Matched automatically: {member} declares it with ExposeHostPort=."
        ),
        Some(Why::Image(image)) => format!(
            "{pod} publishes {port}. Matched automatically: {member}'s image {image} EXPOSEs it."
        ),
        None => format!(
            "No container in {pod} declares {port} (ExposeHostPort= or its image's EXPOSE), \
             so it stays on the pod. Assign it to one on the Ports screen."
        ),
    }
}

/// The Services list's Ports cell once a pod's published ports have been
/// split between it and its members (`core::split_pod_ports`): a member
/// shows the pod ports it serves, the pod the ones none of them do, plus a
/// note of how many moved -- so a collapsed pod still says where they went.
/// Each split pill's tooltip says why it landed where it did ([`port_why`]).
pub fn split_ports_summary(unit: &QuadletUnit, active: bool, split: &SplitPorts) -> Markup {
    let moved = split.moved;
    let pills: Vec<_> = split
        .mappings
        .iter()
        .map(|(m, why)| {
            let title = port_why(
                why.as_ref(),
                &unit.file_name,
                &split.pod,
                &container_port_label(m),
            );
            (m, Some(title))
        })
        .collect();
    html! {
        @if !pills.is_empty() || moved == 0 {
            (port_list(&pills, active, &unit.service_name()))
        }
        @if moved > 0 {
            // The Ports column header already says what the number counts.
            div.cell-secondary title="Published by this pod, but listed on the member container that serves each one (matched as on the Ports screen)" {
                (moved) @if moved == 1 { " served by a member" } @else { " served by members" }
            }
        }
    }
}

/// `pills` (each mapping with an optional tooltip) as a wrapping list, or a
/// muted dash when empty -- the body of [`ports_summary`] and
/// [`split_ports_summary`]. `key` (the unit's service name) keeps the "+N
/// more" toggle's id unique per page.
fn port_list(pills: &[(&PortMapping, Option<String>)], active: bool, key: &str) -> Markup {
    if pills.is_empty() {
        return html! { span.muted { "—" } };
    }
    let shown = if pills.len() > PORTS_SHOWN + 1 {
        PORTS_SHOWN
    } else {
        pills.len()
    };
    let (head, rest) = pills.split_at(shown);
    let toggle_id = format!("ports-more-{}", dom_id(key));
    html! {
        span class={"port-list" @if !rest.is_empty() { " port-list-long" }} {
            @if !rest.is_empty() {
                input.port-more-toggle type="checkbox" id=(toggle_id);
            }
            @for (m, title) in head { (port_map(m, title.as_deref(), active, false)) }
            @for (m, title) in rest { (port_map(m, title.as_deref(), active, true)) }
            @if !rest.is_empty() {
                label.port-more-label for=(toggle_id) title={(pills.len()) " published ports"} {
                    span.port-more-count { "+" (rest.len()) " more" }
                    span.port-more-less { "show less" }
                }
            }
        }
    }
}

/// One `HOST:CONTAINER` pill of [`ports_summary`]; `extra` ones are hidden
/// until its "+N more" toggle is checked.
///
/// A host-network port (`PortMapping::host_network`) has no container half:
/// it reads `8080 host`, its tooltip saying where it came from.
fn port_map(m: &PortMapping, title: Option<&str>, active: bool, extra: bool) -> Markup {
    if m.host_network {
        let tip = title.map(str::to_string).unwrap_or_else(|| {
            ports::host_port_why(
                &m.file_name,
                &format!("{}/{}", m.container_port, m.protocol.as_str()),
            )
        });
        return html! {
            span class={"port-map" @if extra { " port-extra" }} title=(tip) {
                @match m.host_port {
                    Some(range) if range.start == range.end && active => {
                        span data-host-port=(range.start.to_string()) { (range.start) }
                    }
                    Some(range) if range.start == range.end => {
                        span.port-static title="Service not running" { (range.start) }
                    }
                    _ => { span.mono { (m.container_port) } }
                }
                span.port-dest {
                    @if m.protocol == Protocol::Udp { "/udp" }
                    " host"
                }
            }
        };
    }
    html! {
        span class={"port-map" @if extra { " port-extra" }} title=[title] {
            @match m.host_port {
                Some(range) if range.start == range.end => {
                    @if active {
                        span data-host-port=(range.start.to_string()) { (range.start) }
                    } @else {
                        span.port-static title="Service not running" { (range.start) }
                    }
                    span.port-dest { ":" (m.container_port) }
                }
                Some(range) => {
                    span.mono { (format!("{}-{}", range.start, range.end)) }
                    span.port-dest { ":" (m.container_port) }
                }
                None => { span.port-dest { (m.container_port) " (dynamic)" } }
            }
        }
    }
}

/// `ports_summary` in a slot that re-fetches itself on this unit's status
/// change. The `status-{service}` SSE event only swaps the badge, so a
/// stopped -> running transition would otherwise leave the Ports cell's
/// greyed `.port-static` pills untouched until a full reload; re-rendering
/// here emits the `data-host-port` span that `frontend/ports.js` upgrades
/// into a live link on the following `htmx:afterSwap`.
pub fn ports_cell_live(unit: &QuadletUnit, status: &UnitStatus) -> Markup {
    let base = core::unit_url(unit);
    let service = unit.service_name();
    html! {
        span.ports-live hx-get={(base) "/ports"}
            hx-trigger={"sse:status-" (service) " delay:300ms"} hx-swap="innerHTML" {
            (ports_summary(unit, status.is_active()))
        }
    }
}

/// [`ports_cell_live`] for a row whose ports were split with its pod's (see
/// [`split_ports_summary`]); its refresh asks for the same split view back.
pub fn split_ports_cell_live(
    unit: &QuadletUnit,
    status: &UnitStatus,
    split: &SplitPorts,
) -> Markup {
    let base = core::unit_url(unit);
    let service = unit.service_name();
    html! {
        span.ports-live hx-get={(base) "/ports?split=1"}
            hx-trigger={"sse:status-" (service) " delay:300ms"} hx-swap="innerHTML" {
            (split_ports_summary(unit, status.is_active(), split))
        }
    }
}

/// A pod member's Ports fact on its detail page: the pod ports that reach
/// it, each pill with an info icon saying why ([`port_why`]), then the pod
/// that publishes them and a link to the Ports screen to change it. A
/// member that none reach says how many the pod publishes instead.
pub fn member_ports_summary(
    unit: &QuadletUnit,
    active: bool,
    pod: &QuadletUnit,
    mine: &SplitPorts,
    published: usize,
) -> Markup {
    html! {
        @if mine.mappings.is_empty() {
            span.muted { "—" }
        } @else {
            span.port-list {
                @for (m, why) in &mine.mappings {
                    span.port-why {
                        (port_map(m, None, active, false))
                        (info_tip(&port_why(why.as_ref(), &unit.file_name, &mine.pod, &container_port_label(m))))
                    }
                }
            }
        }
        div.cell-secondary.port-route {
            "via "
            a.chip.chip-pod href=(core::unit_url(pod)) title={"Published by " (pod.file_name)} {
                (icon(Icon::Pod)) (crate::quadlet::naming::stem(&pod.file_name))
            }
            @if mine.mappings.is_empty() {
                span.port-route-sep { "·" }
                "none of its " (published) @if published == 1 { " port" } @else { " ports" } " reach it"
            }
            span.port-route-sep { "·" }
            a href="/ports" { @if mine.mappings.is_empty() { "assign one" } @else { "change" } }
        }
    }
}

/// [`member_ports_summary`] in a slot that re-fetches itself on this unit's
/// status change, like [`ports_cell_live`] (`?split=1&member=1` asks the
/// same view back).
pub fn member_ports_cell_live(
    unit: &QuadletUnit,
    status: &UnitStatus,
    pod: &QuadletUnit,
    mine: &SplitPorts,
    published: usize,
) -> Markup {
    let base = core::unit_url(unit);
    let service = unit.service_name();
    html! {
        span.ports-live hx-get={(base) "/ports?split=1&member=1"}
            hx-trigger={"sse:status-" (service) " delay:300ms"} hx-swap="innerHTML" {
            (member_ports_summary(unit, status.is_active(), pod, mine, published))
        }
    }
}

/// A comma-separated list of links to quadlet units named by `file_names`,
/// resolved against `all_units` for the correct section URL. A muted dash
/// when the list is empty. Used by the Volumes/Networks "Used by" column and
/// detail Overview row.
pub fn unit_links(all_units: &[QuadletUnit], file_names: &[String]) -> Markup {
    if file_names.is_empty() {
        return html! { span.muted { "—" } };
    }
    html! {
        @for (i, name) in file_names.iter().enumerate() {
            @if i > 0 { ", " }
            @match all_units.iter().find(|u| &u.file_name == name) {
                Some(u) => { a href=(core::unit_url(u)) { (name) } }
                None => { (name) }
            }
        }
    }
}

pub fn error_page(status: StatusCode, message: &str, id: Uuid) -> Markup {
    let title = format!(
        "{} {}",
        status.as_u16(),
        status.canonical_reason().unwrap_or("Error")
    );
    let body = html! {
        (page_header(&title, html! {}))
        p.muted { (message) }
        p.muted { "Error ID: " code { (id.to_string()) } }
    };
    shell("Error", None, None, body)
}

/// A unit's parsed `[Section]` blocks, one card each, rendered verbatim as
/// key/value tables. Used by the detail skeleton.
pub fn section_table(unit: &QuadletUnit) -> Markup {
    html! {
        @for section in &unit.sections {
            div.config-block {
                div.config-block-name { "[" (section.name) "]" }
                table.kv-table {
                    @for (k, v) in &section.entries {
                        tr { td { (k) } td { (v) } }
                    }
                }
            }
        }
    }
}

/// How the editor works out the full quadlet file name to live-validate
/// against `/validate`.
pub enum EditorFileName<'a> {
    /// Edit page: the name is fixed and not shown as an input.
    Fixed(&'a str),
    /// Section "New" page: `input` is the CSS selector of the stem field,
    /// `suffix` the fixed extension shown beside it (e.g. `.container`).
    StemSuffix { input: &'a str, suffix: &'a str },
    /// `/units/new`: `input` is the stem field, `select` the CSS selector of
    /// the `<select>` whose value is the extension.
    StemSelect { input: &'a str, select: &'a str },
}

/// The quadlet-content editor: a plain `<textarea>` progressively enhanced
/// into a syntax-highlighted, live-validated CodeMirror editor by the
/// bundle. `field_name` is almost always `"contents"` -- the one exception is
/// the Pod pages' inline "new container" rows, which need one independently
/// named editor per row (see [`code_editor`] for the common case).
pub fn code_editor_named(
    contents: &str,
    file_name: EditorFileName<'_>,
    field_name: &str,
) -> Markup {
    let (fixed, stem_input, suffix, kind_select) = match file_name {
        EditorFileName::Fixed(n) => (Some(n), None, None, None),
        EditorFileName::StemSuffix { input, suffix } => (None, Some(input), Some(suffix), None),
        EditorFileName::StemSelect { input, select } => (None, Some(input), None, Some(select)),
    };
    html! {
        textarea.input
            name=(field_name)
            rows="18"
            data-code-editor
            data-file-name=[fixed]
            data-stem-input=[stem_input]
            data-suffix=[suffix]
            data-kind-select=[kind_select]
            required
            { (contents) }
        // No `id` here -- a page can carry more than one of these (one per
        // inline "new container" row), and `frontend/editor.js` locates each
        // instance's own status slot positionally (the element right after
        // its textarea), not by a document-wide id.
        div { div.validate-status {} }
    }
}

/// [`code_editor_named`] with the one field name every page but the Pod
/// pages' inline container rows actually uses.
pub fn code_editor(contents: &str, file_name: EditorFileName<'_>) -> Markup {
    code_editor_named(contents, file_name, "contents")
}

/// The Name/Value environment-variable editor for `.container` / `.build`
/// units (and the Pod pages' inline "new container" rows). `body` is the
/// current `KEY=VALUE` lines (one per variable); it renders as a plain
/// `<textarea>` that `frontend/envvars.js` progressively enhances into
/// add/remove rows. Written to a sidecar `env/<name>.env` referenced by a
/// managed `EnvironmentFile=` line. `field_name` is almost always
/// `"env_vars"` (see [`env_var_editor`]) -- a page with more than one of
/// these (one per inline container row) needs each independently named.
pub fn env_var_editor_named(body: &str, field_name: &str) -> Markup {
    html! {
        div.field data-envvars {
            label { "Environment variables" }
            p.field-hint {
                "Saved to a sidecar " code { "env/<name>.env" }
                " and wired into the unit with " code { "EnvironmentFile=" } "."
            }
            textarea.input name=(field_name) rows="4" data-envvars-source { (body) }
        }
    }
}

/// [`env_var_editor_named`] with the one field name every page but the Pod
/// pages' inline container rows actually uses.
pub fn env_var_editor(body: &str) -> Markup {
    env_var_editor_named(body, "env_vars")
}

/// A collapsible reference panel, shown near the editor, listing the host
/// `${NAME}` variables the systemd user manager passes to the quadlet
/// generator (see the Environment page). Each name is a button that inserts
/// its `${NAME}` reference at the editor's cursor; the current value is shown
/// beside it for context.
pub fn host_vars_panel(vars: &[EnvVar]) -> Markup {
    html! {
        details.host-vars {
            summary {
                span {
                    "Host variables"
                    @if !vars.is_empty() { span.muted { " · " (vars.len()) } }
                }
                // Purely visual -- there's no separate click handler, closing
                // relies on the native `<summary>` toggle a click anywhere in
                // this row already triggers (see `.host-vars-close` in
                // styles.css, shown only while `[open]`). A real nested
                // `<button>` here would be invalid HTML (interactive content
                // inside the implicit disclosure control `<summary>` already
                // is), so this is a decorative icon, not a focusable control.
                span.host-vars-close aria-hidden="true" { (icon(Icon::X)) }
            }
            div.host-vars-body {
                @if vars.is_empty() {
                    p.field-hint {
                        "None set. "
                        a href="/environment" { "Add host variables" }
                        " to reference them here as " code { "${NAME}" } "."
                    }
                } @else {
                    p.field-hint {
                        "Click a name to insert its " code { "${NAME}" } " reference at the cursor."
                    }
                    div.host-vars-grid {
                        @for v in vars {
                            button.chip type="button" data-insert-ref={"${" (v.name) "}"} {
                                "${" (v.name) "}"
                            }
                            span.host-vars-val {
                                @if v.value.is_empty() { span.muted { "—" } } @else { (v.value) }
                            }
                        }
                    }
                }
                // Podman secrets (`Secret=` lines, container units only),
                // fetched on load so none of this panel's callers has to
                // thread a podman round trip through -- see
                // `handlers::secrets::chips`.
                p.field-hint { strong { "Secrets" } }
                div hx-get="/secrets/chips" hx-trigger="load" hx-swap="innerHTML" {
                    p.field-hint.muted { "Loading…" }
                }
            }
        }
    }
}

pub fn validate_ok() -> Markup {
    html! { div.validate-status.valid { (icon(Icon::Check)) span { "Valid" } } }
}

pub fn validate_error(message: &str) -> Markup {
    html! { div.validate-status.invalid { (icon(Icon::X)) span { (message) } } }
}

pub fn error_fragment(message: &str, id: Uuid) -> Markup {
    html! {
        div.banner.banner-error {
            (message)
            span.muted { " (id: " (id.to_string()) ")" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(active_state: &str) -> UnitStatus {
        UnitStatus {
            load_state: "loaded".into(),
            active_state: active_state.into(),
            ..UnitStatus::not_found()
        }
    }

    #[test]
    fn status_detail_reads_uptime_and_failures() {
        const DAY: u64 = 86_400_000_000;
        let now = 100 * DAY;
        let running = UnitStatus {
            active_since_usec: now - 6 * DAY - 5,
            ..st("active")
        };
        assert_eq!(status_detail(&running, now), "up 6 days");
        let fresh = UnitStatus {
            active_since_usec: now - 90_000_000,
            ..st("active")
        };
        assert_eq!(status_detail(&fresh, now), "up 1 min");
        let failed = UnitStatus {
            failure: Some("exit 1".into()),
            state_change_usec: now - 2 * 3_600_000_000,
            ..st("failed")
        };
        assert_eq!(status_detail(&failed, now), "exit 1 \u{b7} 2h ago");
        // No timestamp (never active, or a clock from the future): nothing.
        assert_eq!(status_detail(&st("active"), now), "");
        assert_eq!(status_detail(&st("inactive"), now), "");
        let future = UnitStatus {
            active_since_usec: now + 1,
            ..st("active")
        };
        assert_eq!(status_detail(&future, now), "");
    }

    #[test]
    fn sidebar_sections_list_every_nav_item_once() {
        let listed: Vec<NavItem> = NavItem::sections()
            .iter()
            .flat_map(|(_, items)| items.iter().copied())
            .collect();
        for item in [
            NavItem::Overview,
            NavItem::Services,
            NavItem::Machine,
            NavItem::ImageTags,
            NavItem::Ports,
            NavItem::Secrets,
            NavItem::GitSync,
        ] {
            assert_eq!(
                listed.iter().filter(|i| **i == item).count(),
                1,
                "{:?}",
                item.label()
            );
        }
        assert!(!listed.contains(&NavItem::Settings));
    }

    #[test]
    fn section_back_target_covers_every_kind() {
        assert_eq!(
            section_back_target(UnitKind::Container),
            ("/services", "Services")
        );
        assert_eq!(
            section_back_target(UnitKind::Pod),
            ("/services", "Services")
        );
        assert_eq!(
            section_back_target(UnitKind::Volume),
            ("/volumes", "Volumes")
        );
        assert_eq!(
            section_back_target(UnitKind::Network),
            ("/networks", "Networks")
        );
        assert_eq!(section_back_target(UnitKind::Image), ("/images", "Images"));
        assert_eq!(section_back_target(UnitKind::Build), ("/images", "Images"));
        // Kube has no sidebar section -- falls back to the generic list.
        assert_eq!(section_back_target(UnitKind::Kube), ("/units", "All units"));
    }

    #[test]
    fn detail_page_renders_overview_and_config_cards() {
        use crate::quadlet::model::Section;

        let unit = QuadletUnit {
            file_name: "web.container".into(),
            group: String::new(),
            path: "/tmp/web.container".into(),
            kind: UnitKind::Container,
            sections: vec![Section {
                name: "Container".into(),
                entries: vec![("Image".into(), "docker.io/library/nginx".into())],
            }],
            raw: String::new(),
            port_notes: Default::default(),
        };
        let markup = detail::detail_page(
            &unit,
            &UnitStatus::not_found(),
            "csrf",
            &[("Image", html! { code { "docker.io/library/nginx" } })],
            None,
            &detail::DetailCtx {
                known_groups: &[],
                health: Health::default(),
                host_vars: &[("TAG".into(), Some(false)), ("HOME".into(), Some(true))],
                compare: None,
            },
        )
        .into_string();

        assert!(markup.contains("Overview"));
        assert!(markup.contains("Configuration"));
        assert!(markup.contains("config-block-name"));
        assert!(markup.contains("web.service"));
        assert!(markup.contains("detail-grid"));
        assert!(markup.contains("Host variables"));
        assert!(markup.contains("/environment?name=TAG"));
        assert!(!markup.contains("/environment?name=HOME"));
    }

    #[test]
    fn host_network_ports_render_without_a_container_half() {
        let raw = "[Container]\nImage=x\nNetwork=host\n";
        let unit = QuadletUnit {
            file_name: "edge.container".into(),
            group: String::new(),
            path: "/tmp/edge.container".into(),
            kind: UnitKind::Container,
            sections: crate::quadlet::parser::parse(raw).unwrap(),
            raw: raw.into(),
            port_notes: crate::quadlet::portnotes::PortNotes {
                host: ["8080", "53/udp"]
                    .iter()
                    .map(|p| crate::quadlet::ports::parse_exposed(p).unwrap())
                    .collect(),
                ..Default::default()
            },
        };
        let live = ports_summary(&unit, true).into_string();
        assert!(live.contains(r#"data-host-port="8080""#));
        assert!(live.contains("/udp host"));
        assert!(!live.contains(":8080"));
        assert!(live.contains("runs with Network=host"));
        let stopped = ports_summary(&unit, false).into_string();
        assert!(!stopped.contains("data-host-port"));
        assert!(stopped.contains("port-static"));
    }

    #[test]
    fn member_ports_summary_explains_each_port() {
        let unit = |file: &str, kind, raw: &str| QuadletUnit {
            file_name: file.into(),
            group: String::new(),
            path: format!("/tmp/{file}").into(),
            kind,
            sections: crate::quadlet::parser::parse(raw).unwrap(),
            raw: raw.into(),
            port_notes: Default::default(),
        };
        let pod = unit("web.pod", UnitKind::Pod, "[Pod]\nPublishPort=8080:80\n");
        let member = unit(
            "app.container",
            UnitKind::Container,
            "[Container]\nImage=x\nPod=web.pod\n",
        );
        let mapping = crate::quadlet::ports::extract(std::slice::from_ref(&pod)).remove(0);
        let mine = SplitPorts {
            pod: "web.pod".into(),
            mappings: vec![(mapping, Some(Why::Assigned))],
            moved: 0,
        };
        let html = member_ports_summary(&member, false, &pod, &mine, 1).into_string();
        assert!(html.contains("data-tip=\"web.pod publishes 80/tcp. Assigned to app.container"));
        assert!(html.contains("href=\"/pods/web.pod\""));
        assert!(html.contains(">change<"));

        // None of the pod's ports reach it.
        let none = SplitPorts {
            pod: "web.pod".into(),
            ..SplitPorts::default()
        };
        let html = member_ports_summary(&member, false, &pod, &none, 1).into_string();
        assert!(html.contains("none of its 1 port reach it"));
        assert!(html.contains(">assign one<"));
        assert!(!html.contains("data-tip"));
    }
}
