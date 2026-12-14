//! The compare page: one quadlet file on two machines, side by side (see
//! `handlers::compare`).

use maud::{Markup, html};

use super::{BannerKind, NavItem, back_link, banner, page_header, shell};
use crate::health::Health;
use crate::web::handlers::compare::DiffRow;

/// One side of the page.
pub struct Pane<'a> {
    pub key: &'a str,
    pub name: &'a str,
    /// The unit's page there, when the file was found.
    pub href: Option<String>,
    /// Why the file can't be shown.
    pub problem: Option<&'a str>,
}

pub struct ComparePage<'a> {
    pub file: &'a str,
    /// Every place to pick from: (key, name), this hub first.
    pub places: &'a [(String, String)],
    pub left: Pane<'a>,
    pub right: Pane<'a>,
    /// The diff, when both files were read.
    pub rows: Option<&'a [DiffRow]>,
    pub health: Health,
}

fn picker(name: &str, label: &str, places: &[(String, String)], chosen: &str) -> Markup {
    html! {
        label.compare-pick {
            span.muted { (label) }
            select.input name=(name) onchange="this.form.submit()" {
                @for (key, place) in places {
                    option value=(key) selected[key == chosen] { (place) }
                }
            }
        }
    }
}

fn pane_head(p: &Pane) -> Markup {
    html! {
        th colspan="2" {
            @match &p.href {
                Some(href) => a href=(href) { (p.name) },
                None => { (p.name) },
            }
            @if let Some(why) = p.problem { " " span.bulk-error { "(" (why) ")" } }
        }
    }
}

fn side(line: &Option<(usize, String)>) -> Markup {
    html! {
        @match line {
            Some((n, text)) => {
                td.diff-num { (n) }
                td.diff-text { (text) }
            }
            None => {
                td.diff-num {}
                td.diff-text.diff-blank {}
            }
        }
    }
}

pub fn compare_page(p: ComparePage<'_>) -> Markup {
    let changed = p.rows.map(|rows| rows.iter().filter(|r| !r.same()).count());
    let body = html! {
        (back_link("/services", "Services"))
        (page_header(&format!("Compare {}", p.file), html! {}))
        form.compare-picks method="get" {
            (picker("a", "Left", p.places, p.left.key))
            (picker("b", "Right", p.places, p.right.key))
            noscript { button.btn.btn-sm type="submit" { "Compare" } }
        }
        @match changed {
            Some(0) => (banner(BannerKind::Success, "The file is the same on both.")),
            Some(n) => p.page-meta {
                (n) @if n == 1 { " line differs." } @else { " lines differ." }
                " Changed lines are marked on both sides."
            },
            None => {
                (banner(BannerKind::Error, "One of the files couldn't be read, so there's nothing to compare."))
                ul.compare-problems {
                    @for pane in [&p.left, &p.right] {
                        @if let Some(why) = pane.problem { li { strong { (pane.name) } " (" (why) ")" } }
                    }
                }
            }
        }
        @if let Some(rows) = p.rows {
            div.table-wrap {
                table.diff-table {
                    thead { tr { (pane_head(&p.left)) (pane_head(&p.right)) } }
                    tbody {
                        @for row in rows {
                            @let class = match (&row.left, &row.right) {
                                _ if row.same() => "diff-same",
                                (Some(_), Some(_)) => "diff-changed",
                                (Some(_), None) => "diff-removed",
                                _ => "diff-added",
                            };
                            tr class=(class) { (side(&row.left)) (side(&row.right)) }
                        }
                    }
                }
            }
        }
    };
    shell(
        &format!("Compare {}", p.file),
        Some(NavItem::Services),
        Some(p.health),
        body,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::handlers::compare::diff;

    fn render(rows: Option<&[DiffRow]>, problem: Option<&str>) -> String {
        let places = vec![
            ("local".to_string(), "hub (this hub)".to_string()),
            ("pi".to_string(), "pi".to_string()),
        ];
        compare_page(ComparePage {
            file: "web.container",
            places: &places,
            left: Pane {
                key: "local",
                name: "hub (this hub)",
                href: Some("/containers/web.container".into()),
                problem: None,
            },
            right: Pane {
                key: "pi",
                name: "pi",
                href: problem
                    .is_none()
                    .then(|| "/machines/pi/units/web.container".into()),
                problem,
            },
            rows,
            health: Health::default(),
        })
        .into_string()
    }

    #[test]
    fn differing_lines_are_marked_and_counted() {
        let rows = diff("[Container]\nImage=a:1\n", "[Container]\nImage=a:2\nTZ=x\n");
        let html = render(Some(&rows), None);
        assert!(html.contains("2 lines differ."));
        assert!(html.contains(r#"class="diff-changed""#));
        assert!(html.contains(r#"class="diff-added""#));
        assert!(html.contains("Image=a:2"));
        assert!(html.contains(r#"<option value="pi" selected>"#));
        assert!(html.contains(r#"href="/machines/pi/units/web.container""#));
    }

    #[test]
    fn same_files_and_missing_ones_say_so() {
        let rows = diff("x\n", "x\n");
        assert!(render(Some(&rows), None).contains("The file is the same on both."));
        let html = render(None, Some("not on this machine"));
        assert!(html.contains("(not on this machine)"));
        assert!(html.contains("nothing to compare"));
    }
}
