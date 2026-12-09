//! Templates for the generic `/units` fallback section: a kind-agnostic
//! detail page (used for Kube units, which have no dedicated section) and the
//! shared raw-textarea create/edit forms used by every section (Volumes,
//! Networks, Images) plus this fallback itself.

use maud::{Markup, html};

use super::detail::{self, DetailCtx};
use super::{
    BannerKind, EditorFileName, NavItem, back_link, banner, code_editor, csrf_input,
    env_var_editor, host_vars_panel, known_groups_datalist, page_header, shell,
};
use crate::health::Health;
use crate::hostenv::EnvVar;
use crate::quadlet::{QuadletUnit, UnitKind};
use crate::systemd::UnitStatus;

/// A plain, kind-branch-free detail page -- used for any kind without a
/// dedicated section template (today, just Kube).
pub fn detail_page(unit: &QuadletUnit, status: &UnitStatus, csrf: &str, ctx: &DetailCtx) -> Markup {
    detail::detail_page(unit, status, csrf, &[], None, ctx)
}

/// How the "New" page's file-name field behaves: a stem plus a fixed
/// extension suffix (section pages), or a stem plus a `<select>` of every
/// kind (`/units/new`). Either way the server composes the full name.
pub enum KindChoice {
    Fixed(UnitKind),
    Choose { selected: UnitKind },
}

impl KindChoice {
    fn kind(&self) -> UnitKind {
        match self {
            KindChoice::Fixed(k) | KindChoice::Choose { selected: k } => *k,
        }
    }

    /// Whether this kind gets the sidecar env-file editor.
    fn wants_env_editor(&self) -> bool {
        matches!(self.kind(), UnitKind::Container | UnitKind::Build)
            || matches!(self, KindChoice::Choose { .. })
    }
}

/// Parameters for [`new_unit_page`]. Grouped into a struct because the "New"
/// form now carries the kind choice, a stem prefill, the env-var editor body,
/// and the host-variable panel on top of the original three.
pub struct NewUnitPage<'a> {
    pub csrf: &'a str,
    pub active: Option<NavItem>,
    /// POST target, e.g. `/containers`.
    pub action: &'a str,
    pub kind: KindChoice,
    /// The editor's starting text -- the skeleton on first render, the
    /// rejected submission on a 422 redisplay.
    pub editor_body: &'a str,
    /// The stem field's value (`""` first render, the posted stem on 422).
    pub stem_prefill: &'a str,
    /// The group (subdirectory) field's value -- `""` for the quadlet-dir root.
    pub group_prefill: &'a str,
    /// Group paths already in use, offered as datalist suggestions.
    pub known_groups: &'a [String],
    /// Current `KEY=VALUE` lines for the env editor (`""` unless redisplaying
    /// a Container/Build submission).
    pub env_vars_body: &'a str,
    pub host_vars: &'a [EnvVar],
    pub error: Option<&'a str>,
    pub health: Health,
    /// The starter template the editor opened with (`?template=`), to
    /// highlight in the picker.
    pub starter: Option<&'a str>,
    /// The machines it can be created on; empty while this hub has no
    /// paired machines, when it goes on this hub without asking.
    pub places: &'a [Place],
}

/// A machine the New unit form can create on.
pub struct Place {
    /// [`LOCAL_PLACE`] for this hub, otherwise the machine's id.
    pub key: String,
    pub name: String,
    pub checked: bool,
    /// Why it can't be chosen now (read-only access, not answering, ...).
    pub blocked: Option<String>,
}

/// The [`Place::key`] of this hub itself.
pub const LOCAL_PLACE: &str = "local";

/// The form field a place's checkbox posts as.
pub fn place_field(key: &str) -> String {
    format!("place-{key}")
}

/// The "Create on" choices, with a line per chosen machine saying whether
/// it's ready (filled in by `/units/preflight` as the form changes).
fn place_on(places: &[Place]) -> Markup {
    html! {
        fieldset.field.place-on {
            legend { "Create on" }
            // Tells the handler the choice was offered, so none ticked is an
            // error rather than "this hub".
            input type="hidden" name="places_shown" value="1";
            div.place-choices {
                @for pl in places {
                    label.place-choice.is-blocked[pl.blocked.is_some()] {
                        input type="checkbox" name=(place_field(&pl.key)) value="1"
                            checked[pl.checked && pl.blocked.is_none()]
                            disabled[pl.blocked.is_some()];
                        span { (pl.name) }
                        @if let Some(why) = &pl.blocked { span.field-hint { (why) } }
                    }
                }
            }
            ul #place-preflight .place-preflight hx-post="/units/preflight" hx-include="closest form"
                hx-trigger="load, change from:closest form, input changed delay:600ms from:#file_name, input changed delay:600ms from:#group"
                hx-swap="innerHTML" aria-live="polite" {}
        }
    }
}

/// Whether the file can go on each chosen machine: `(machine, Ok(note) |
/// Err(problem))`.
pub fn place_preflight(lines: &[(String, Result<String, String>)]) -> Markup {
    html! {
        @for (name, outcome) in lines {
            @match outcome {
                Ok(note) => li.preflight-ok { strong { (name) } " " (note) },
                Err(problem) => li.preflight-problem { strong { (name) } " " (problem) },
            }
        }
    }
}

/// Shared by every section's "New" page -- the differences are the POST
/// target, nav highlight, kind choice, and starter skeleton.
pub fn new_unit_page(p: NewUnitPage<'_>) -> Markup {
    let dot_ext = format!(".{}", p.kind.kind().extension());
    let file_name = match &p.kind {
        KindChoice::Fixed(_) => EditorFileName::StemSuffix {
            input: "#file_name",
            suffix: &dot_ext,
        },
        KindChoice::Choose { .. } => EditorFileName::StemSelect {
            input: "#file_name",
            select: "#file_kind",
        },
    };

    let (back_href, back_label) = match p.active {
        Some(nav) => (nav.href(), nav.label()),
        None => ("/units", "All units"),
    };

    let body = html! {
        (back_link(back_href, back_label))
        (page_header("New quadlet", html! {}))
        @if let Some(msg) = p.error { (banner(BannerKind::Error, msg)) }
        form method="post" action=(p.action) {
            (csrf_input(p.csrf))
            div.field {
                label for="file_name" { "File name" }
                div.stem-row {
                    input.input type="text" id="file_name" name="file_name"
                        value=(p.stem_prefill) placeholder="myapp"
                        autocomplete="off" autocapitalize="off" spellcheck="false" required;
                    @match &p.kind {
                        KindChoice::Fixed(k) => {
                            span.stem-suffix { "." (k.extension()) }
                            input type="hidden" name="kind" value=(k.extension());
                            input type="hidden" name="origin" value="section";
                        }
                        KindChoice::Choose { selected } => {
                            select.input #file_kind name="kind" {
                                @for k in UnitKind::all() {
                                    option value=(k.extension()) selected[k == *selected] { "." (k.extension()) }
                                }
                            }
                            input type="hidden" name="origin" value="units";
                        }
                    }
                }
            }
            div.field {
                label for="group" { "Group " span.field-hint { "(optional subdirectory)" } }
                input.input type="text" id="group" name="group" list="known-groups"
                    value=(p.group_prefill) placeholder="e.g. media/arr"
                    autocomplete="off" autocapitalize="off" spellcheck="false";
                (known_groups_datalist(p.known_groups))
            }
            @if let KindChoice::Fixed(k) = &p.kind {
                (super::starters::picker(*k, p.starter))
            }
            div.editor-row {
                div.editor-col {
                    label { "Contents" }
                    (code_editor(p.editor_body, file_name))
                }
                @if p.kind.wants_env_editor() {
                    div.editor-col {
                        (env_var_editor(p.env_vars_body))
                    }
                }
            }
            div.host-vars-flyout { (host_vars_panel(p.host_vars)) }
            @if !p.places.is_empty() { (place_on(p.places)) }
            button.btn.btn-primary type="submit" { "Create" }
        }
    };
    shell("New quadlet", p.active, Some(p.health), body)
}

/// The raw-INI edit form. `.container` / `.build` units also get the sidecar
/// env-var editor (prefilled from `env_vars_body`); every kind gets the
/// host-variable reference panel.
pub fn edit_unit_page(
    unit: &QuadletUnit,
    csrf: &str,
    env_vars_body: &str,
    host_vars: &[EnvVar],
    error: Option<&str>,
    health: Health,
) -> Markup {
    let base = crate::web::core::unit_url(unit);
    let wants_env = matches!(unit.kind, UnitKind::Container | UnitKind::Build);
    let body = html! {
        (back_link(&base, &unit.file_name))
        (page_header(&format!("Edit {}", unit.file_name), html! {}))
        @if let Some(msg) = error { (banner(BannerKind::Error, msg)) }
        form method="post" action=(base + "/edit") {
            (csrf_input(csrf))
            div.editor-row {
                div.editor-col {
                    label { "Contents" }
                    (code_editor(&unit.raw, EditorFileName::Fixed(&unit.file_name)))
                }
                @if wants_env {
                    div.editor-col {
                        (env_var_editor(env_vars_body))
                    }
                }
            }
            div.host-vars-flyout { (host_vars_panel(host_vars)) }
            button.btn.btn-primary type="submit" { "Save" }
        }
    };
    shell(
        &format!("Edit {}", unit.file_name),
        NavItem::for_kind(unit.kind),
        Some(health),
        body,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(places: &[Place]) -> String {
        new_unit_page(NewUnitPage {
            csrf: "tok",
            active: Some(NavItem::Services),
            action: "/containers",
            kind: KindChoice::Fixed(UnitKind::Container),
            editor_body: "[Container]\n",
            stem_prefill: "",
            group_prefill: "",
            known_groups: &[],
            env_vars_body: "",
            host_vars: &[],
            error: None,
            health: Health::default(),
            starter: None,
            places,
        })
        .into_string()
    }

    #[test]
    fn create_on_is_offered_only_with_other_machines() {
        assert!(!page(&[]).contains("Create on"));

        let html = page(&[
            Place {
                key: LOCAL_PLACE.into(),
                name: "hub01 (this hub)".into(),
                checked: true,
                blocked: None,
            },
            Place {
                key: "pi".into(),
                name: "Pi".into(),
                checked: false,
                blocked: None,
            },
            Place {
                key: "nas".into(),
                name: "NAS".into(),
                checked: true,
                blocked: Some("read-only access".into()),
            },
        ]);
        assert!(html.contains("Create on"));
        assert!(html.contains(r#"name="places_shown""#));
        assert!(html.contains(r#"name="place-local" value="1" checked"#));
        assert!(html.contains(r#"name="place-pi" value="1">"#));
        // A machine it can't go on is never ticked, whatever was asked.
        assert!(html.contains(r#"name="place-nas" value="1" disabled"#));
        assert!(html.contains("read-only access"));
        assert!(html.contains(r#"hx-post="/units/preflight""#));
    }

    #[test]
    fn preflight_lines_say_ready_or_why_not() {
        let html = place_preflight(&[
            ("Pi".into(), Ok("is ready.".into())),
            ("NAS".into(), Err("already has web.container.".into())),
        ])
        .into_string();
        assert!(html.contains(r#"<li class="preflight-ok"><strong>Pi</strong> is ready.</li>"#));
        assert!(html.contains("preflight-problem"));
    }
}
