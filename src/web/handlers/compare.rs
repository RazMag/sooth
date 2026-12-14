//! Comparing a unit across machines: the same quadlet file on two machines,
//! side by side with its differing lines marked (`GET /compare/{file}`),
//! and image drift -- a container whose image differs between the machines
//! that have it, flagged on Services and the Overview.
//!
//! Other machines' files come from what they last listed (`Fleet::cached`)
//! or, on the compare page, what they answer now; nothing here writes.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use crate::config::AppState;
use crate::error::{AppError, PageError};
use crate::fleet::Listing;
use crate::quadlet::{QuadletUnit, UnitKind, discovery, refs};
use crate::web::handlers::fleet_pick::hub_name;
use crate::web::templates;
use crate::web::templates::compare::{ComparePage, Pane};
use crate::web::templates::generic::LOCAL_PLACE;

/// The kinds Services lists: its listings are the ones most likely cached,
/// and a listing carries every unit there whatever the kinds.
const KINDS: &[UnitKind] = templates::services::SPEC.kinds;

/// Where a compare page is: `file` on `a` against `b` (`local` is this hub).
pub fn compare_url(file: &str, a: &str, b: &str) -> String {
    format!("/compare/{file}?a={a}&b={b}")
}

// ---- The line diff ----

/// One row of a side-by-side diff: a line from each file, either missing
/// where the other file has a line the first lacks. Line numbers count
/// from 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffRow {
    pub left: Option<(usize, String)>,
    pub right: Option<(usize, String)>,
}

impl DiffRow {
    pub fn same(&self) -> bool {
        matches!((&self.left, &self.right), (Some((_, a)), Some((_, b))) if a == b)
    }
}

/// Past this many line pairs the diff gives up on alignment and shows the
/// files as wholly different; a quadlet is a few dozen lines.
const MAX_CELLS: usize = 4_000_000;

/// A line and its number.
type Numbered = (usize, String);

/// The two texts side by side: equal lines aligned (a longest common
/// subsequence of lines), and each run of changed lines paired up row by
/// row, the longer side's extra lines against a blank.
pub fn diff(a: &str, b: &str) -> Vec<DiffRow> {
    let a: Vec<&str> = a.lines().collect();
    let b: Vec<&str> = b.lines().collect();
    let (n, m) = (a.len(), b.len());
    // `keep[i][j]`: the longest common subsequence of a[i..] and b[j..].
    let aligned = n.saturating_mul(m) <= MAX_CELLS;
    let mut keep = vec![0u32; if aligned { (n + 1) * (m + 1) } else { 0 }];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    if aligned {
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                keep[at(i, j)] = if a[i] == b[j] {
                    keep[at(i + 1, j + 1)] + 1
                } else {
                    keep[at(i + 1, j)].max(keep[at(i, j + 1)])
                };
            }
        }
    }
    let mut rows = Vec::new();
    let (mut removed, mut added): (Vec<Numbered>, Vec<Numbered>) = (Vec::new(), Vec::new());
    let flush =
        |rows: &mut Vec<DiffRow>, removed: &mut Vec<Numbered>, added: &mut Vec<Numbered>| {
            let len = removed.len().max(added.len());
            let mut r = removed.drain(..);
            let mut d = added.drain(..);
            for _ in 0..len {
                rows.push(DiffRow {
                    left: r.next(),
                    right: d.next(),
                });
            }
        };
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if aligned && i < n && j < m && a[i] == b[j] {
            flush(&mut rows, &mut removed, &mut added);
            rows.push(DiffRow {
                left: Some((i + 1, a[i].to_string())),
                right: Some((j + 1, b[j].to_string())),
            });
            i += 1;
            j += 1;
        } else if i < n && (j == m || !aligned || keep[at(i + 1, j)] >= keep[at(i, j + 1)]) {
            removed.push((i + 1, a[i].to_string()));
            i += 1;
        } else {
            added.push((j + 1, b[j].to_string()));
            j += 1;
        }
    }
    flush(&mut rows, &mut removed, &mut added);
    rows
}

// ---- Image drift ----

/// One machine's units, for working out drift.
pub struct Side {
    pub key: String,
    pub name: String,
    pub all: Vec<QuadletUnit>,
}

/// One machine's image for a container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holding {
    pub key: String,
    pub machine: String,
    pub image: String,
}

/// A container that runs a different image on some machine than on
/// another: every machine that has it, with its image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drift {
    pub holdings: Vec<Holding>,
}

impl Drift {
    /// How many different images.
    pub fn distinct(&self) -> usize {
        self.holdings
            .iter()
            .map(|h| h.image.as_str())
            .collect::<BTreeSet<_>>()
            .len()
    }

    /// The first machine whose image differs from `key`'s, to compare with.
    pub fn other_than(&self, key: &str) -> Option<&Holding> {
        let mine = self.holdings.iter().find(|h| h.key == key)?;
        self.holdings.iter().find(|h| h.image != mine.image)
    }

    /// "hub: app:1.2 · pi: app:1.3".
    pub fn describe(&self) -> String {
        self.holdings
            .iter()
            .map(|h| format!("{}: {}", h.machine, h.image))
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

/// Every container, by file name, whose image (through its `.image` or
/// `.build` quadlet, as `refs::container_image` resolves it) isn't the same
/// on every machine that has it.
pub fn drift(sides: &[Side]) -> BTreeMap<String, Drift> {
    let mut by_file: BTreeMap<String, Vec<Holding>> = BTreeMap::new();
    for side in sides {
        for unit in side.all.iter().filter(|u| u.kind == UnitKind::Container) {
            if let Some(image) = refs::container_image(unit, &side.all) {
                by_file
                    .entry(unit.file_name.clone())
                    .or_default()
                    .push(Holding {
                        key: side.key.clone(),
                        machine: side.name.clone(),
                        image,
                    });
            }
        }
    }
    by_file
        .into_iter()
        .map(|(file, holdings)| (file, Drift { holdings }))
        .filter(|(_, d)| d.distinct() > 1)
        .collect()
}

/// What a machine last listed, every unit there.
fn cached_all(state: &AppState, id: &str) -> Option<Vec<QuadletUnit>> {
    state
        .fleet
        .cached(id, KINDS)
        .or_else(|| {
            state
                .fleet
                .cached(id, crate::web::handlers::remote_unit::ALL_KINDS)
        })
        .map(|(_, all)| all)
}

/// This hub's units (`local`, when the caller has them already, else read
/// from disk) and each machine's as it last listed them; a machine that
/// hasn't is left out. Nothing is asked over the network.
pub fn fleet_sides(state: &AppState, local: Option<&[QuadletUnit]>) -> Vec<Side> {
    let machines = state.fleet.machines();
    if machines.is_empty() {
        return Vec::new();
    }
    let local = match local {
        Some(all) => all.to_vec(),
        None => discovery::load_all(&state.quadlet_dir).unwrap_or_default(),
    };
    let mut out = vec![Side {
        key: LOCAL_PLACE.to_string(),
        name: hub_name(),
        all: local,
    }];
    out.extend(machines.into_iter().filter_map(|m| {
        Some(Side {
            all: cached_all(state, &m.entry.id)?,
            key: m.entry.id.clone(),
            name: m.entry.name.clone(),
        })
    }));
    out
}

/// Image drift across this hub and every machine, as last listed.
pub fn fleet_drift(state: &AppState, local: Option<&[QuadletUnit]>) -> HashMap<String, Drift> {
    drift(&fleet_sides(state, local)).into_iter().collect()
}

/// The compare page's link from a unit page: to the first other machine
/// that has `file`, or `None` when none does.
pub fn compare_link(state: &AppState, file: &str, here: &str) -> Option<String> {
    if state.fleet.machines().is_empty() {
        return None;
    }
    let local_has = || discovery::find_in_tree(&state.quadlet_dir, file).is_some();
    let other = if here != LOCAL_PLACE && local_has() {
        Some(LOCAL_PLACE.to_string())
    } else {
        state
            .fleet
            .machines()
            .into_iter()
            .filter(|m| m.entry.id != here)
            .find(|m| {
                cached_all(state, &m.entry.id)
                    .is_some_and(|all| all.iter().any(|u| u.file_name == file))
            })
            .map(|m| m.entry.id.clone())
    }?;
    Some(compare_url(file, here, &other))
}

// ---- The page ----

#[derive(Deserialize)]
pub struct CompareQuery {
    a: Option<String>,
    b: Option<String>,
}

/// The file on one place: its text, or why it can't be shown.
async fn load(state: &AppState, key: &str, file: &str) -> (String, Result<String, String>) {
    if key == LOCAL_PLACE {
        let text = discovery::load_by_name(&state.quadlet_dir, file)
            .map(|u| u.raw)
            .map_err(|_| "not on this machine".to_string());
        return (hub_name(), text);
    }
    let Some(linked) = state.fleet.get(key) else {
        return (key.to_string(), Err("isn't paired with this hub".into()));
    };
    let listing = state.fleet.listing(&linked, KINDS).await;
    let text = match listing.units() {
        Some((_, all)) => all
            .iter()
            .find(|u| u.file_name == file)
            .map(|u| u.raw.clone())
            .ok_or_else(|| "not on this machine".to_string()),
        None => Err(match &listing {
            Listing::Unreachable { reason } => format!("isn't answering: {reason}"),
            _ => "isn't answering".to_string(),
        }),
    };
    (linked.entry.name.clone(), text)
}

/// The places to pick from: this hub and every machine.
fn places(state: &AppState) -> Vec<(String, String)> {
    let mut out = vec![(LOCAL_PLACE.to_string(), hub_name())];
    out.extend(
        state
            .fleet
            .machines()
            .into_iter()
            .map(|m| (m.entry.id.clone(), m.entry.name.clone())),
    );
    out
}

/// `GET /compare/{file}?a=&b=`: the file on `a` and on `b`, side by side.
pub async fn page(
    State(state): State<AppState>,
    Path(file): Path<String>,
    Query(q): Query<CompareQuery>,
) -> Result<Response, PageError> {
    use crate::quadlet::naming;
    if naming::kind_of(&file).is_none() || !naming::valid_stem(naming::stem(&file)) {
        return Err(AppError::NotFound(file).into());
    }
    let places = places(&state);
    let pick = |want: Option<&str>, fallback: usize| -> String {
        want.filter(|k| places.iter().any(|(p, _)| p == k))
            .map(str::to_string)
            .or_else(|| places.get(fallback).map(|(k, _)| k.clone()))
            .unwrap_or_else(|| LOCAL_PLACE.to_string())
    };
    let a = pick(q.a.as_deref(), 0);
    let b = pick(q.b.as_deref(), 1);
    let ((a_name, a_text), (b_name, b_text)) =
        tokio::join!(load(&state, &a, &file), load(&state, &b, &file));
    let rows = match (&a_text, &b_text) {
        (Ok(x), Ok(y)) => Some(diff(x, y)),
        _ => None,
    };
    let href = |key: &str| {
        if key == LOCAL_PLACE {
            discovery::load_by_name(&state.quadlet_dir, &file)
                .map(|u| crate::web::core::unit_url(&u))
                .ok()
        } else {
            Some(templates::list::remote_unit_url(key, &file))
        }
    };
    Ok(templates::compare::compare_page(ComparePage {
        file: &file,
        places: &places,
        left: Pane {
            key: &a,
            name: &a_name,
            href: a_text.is_ok().then(|| href(&a)).flatten(),
            problem: a_text.as_ref().err().map(String::as_str),
        },
        right: Pane {
            key: &b,
            name: &b_name,
            href: b_text.is_ok().then(|| href(&b)).flatten(),
            problem: b_text.as_ref().err().map(String::as_str),
        },
        rows: rows.as_deref(),
        health: state.health.get(),
    })
    .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path as FsPath;

    fn rows(a: &str, b: &str) -> Vec<(Option<usize>, Option<usize>, bool)> {
        diff(a, b)
            .iter()
            .map(|r| {
                (
                    r.left.as_ref().map(|l| l.0),
                    r.right.as_ref().map(|l| l.0),
                    r.same(),
                )
            })
            .collect()
    }

    #[test]
    fn equal_lines_line_up_and_changes_pair_off() {
        let a = "[Container]\nImage=app:1.2\nVolume=data:/d\n";
        let b = "[Container]\nImage=app:1.3\nVolume=data:/d\nEnvironment=TZ=UTC\n";
        assert_eq!(
            rows(a, b),
            vec![
                (Some(1), Some(1), true),
                (Some(2), Some(2), false),
                (Some(3), Some(3), true),
                (None, Some(4), false),
            ]
        );
        let changed = &diff(a, b)[1];
        assert_eq!(changed.left.as_ref().unwrap().1, "Image=app:1.2");
        assert_eq!(changed.right.as_ref().unwrap().1, "Image=app:1.3");
    }

    #[test]
    fn removed_lines_face_a_blank() {
        assert_eq!(
            rows("a\nb\nc\n", "a\nc\n"),
            vec![
                (Some(1), Some(1), true),
                (Some(2), None, false),
                (Some(3), Some(2), true)
            ]
        );
        assert!(diff("same\n", "same\n").iter().all(DiffRow::same));
        assert_eq!(rows("", "x"), vec![(None, Some(1), false)]);
    }

    fn unit(file: &str, raw: &str) -> QuadletUnit {
        crate::machine::UnitRecord {
            file_name: file.into(),
            group: String::new(),
            raw: raw.into(),
            status: None,
        }
        .into_unit(FsPath::new("/q"))
        .unwrap()
        .0
    }

    fn side(key: &str, units: Vec<QuadletUnit>) -> Side {
        Side {
            key: key.into(),
            name: key.into(),
            all: units,
        }
    }

    #[test]
    fn drift_flags_a_container_whose_image_differs_between_machines() {
        let web = |image: &str| unit("web.container", &format!("[Container]\nImage={image}\n"));
        let sides = vec![
            side(
                "local",
                vec![
                    web("app:1.2"),
                    unit("db.container", "[Container]\nImage=pg:16\n"),
                ],
            ),
            side(
                "pi",
                vec![
                    web("app:1.3"),
                    unit("db.container", "[Container]\nImage=pg:16\n"),
                ],
            ),
            side("vps", vec![web("app:1.2")]),
        ];
        let found = drift(&sides);
        assert_eq!(found.keys().collect::<Vec<_>>(), ["web.container"]);
        let d = &found["web.container"];
        assert_eq!(d.distinct(), 2);
        assert_eq!(d.other_than("local").unwrap().key, "pi");
        assert_eq!(d.other_than("pi").unwrap().key, "local");
        assert_eq!(d.describe(), "local: app:1.2 · pi: app:1.3 · vps: app:1.2");
    }

    #[test]
    fn drift_reads_through_an_image_quadlet() {
        let web = unit("web.container", "[Container]\nImage=app.image\n");
        let image = |tag: &str| {
            unit(
                "app.image",
                &format!("[Image]\nImage=ghcr.io/me/app:{tag}\n"),
            )
        };
        let found = drift(&[
            side("local", vec![web.clone(), image("1")]),
            side("pi", vec![web, image("2")]),
        ]);
        assert_eq!(
            found["web.container"].describe(),
            "local: ghcr.io/me/app:1 · pi: ghcr.io/me/app:2"
        );
    }
}
