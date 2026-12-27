//! Versions in image tags, and which of a registry's tags are newer.
//!
//! Two tags are compared only if they have the same *shape*: the same letters
//! in front (`v`, `version-`), the same number of dotted parts, and the same
//! suffix apart from its digits. So `16.4-alpine3.20` can move to
//! `16.5-alpine3.21` but not to `17-bookworm`, and `2026.10.2` not to the
//! floating `2026.10`. Prereleases (`1.2.0-rc1`, `2026.11.0b3`) don't count as
//! versions, so they are never offered.
//!
//! `16` can be a version of its own, or a *series*: a tag that moves on to each new
//! 16.x. Only the other tags of the registry tell which, so [`is_series`], [`series`] and
//! [`upgrades`] want them all.

use std::cmp::Ordering;
use std::collections::BTreeMap;

/// The version in a tag. The module docs say what counts as one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    prefix: String,
    parts: Vec<u64>,
    /// The suffix with every run of digits replaced by `#`.
    shape: String,
    /// The suffix's digit runs, in order -- a build or base-image number
    /// (`-ls245`, `-alpine3.20`), compared after `parts`.
    suffix_nums: Vec<u64>,
}

/// Letter runs that mark a prerelease, matched case-insensitively against
/// each run of letters in a tag's suffix (`b` is Home Assistant's `0b3`).
const PRERELEASE: &[&str] = &[
    "a",
    "alpha",
    "b",
    "beta",
    "canary",
    "dev",
    "experimental",
    "nightly",
    "pre",
    "preview",
    "rc",
    "snapshot",
    "test",
    "unstable",
];

impl Version {
    pub fn parse(tag: &str) -> Option<Self> {
        let start = tag.find(|c: char| c.is_ascii_digit())?;
        let (prefix, rest) = tag.split_at(start);
        if !valid_prefix(prefix) {
            return None;
        }
        let mut parts = Vec::new();
        let mut i = 0;
        loop {
            let run = rest[i..]
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len() - i);
            parts.push(rest[i..i + run].parse().ok()?);
            i += run;
            let more = rest[i..].strip_prefix('.');
            if more.is_some_and(|m| m.starts_with(|c: char| c.is_ascii_digit())) {
                i += 1;
            } else {
                break;
            }
        }
        let suffix = &rest[i..];
        if !suffix
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
            || is_prerelease(suffix)
        {
            return None;
        }
        let (shape, suffix_nums) = split_digits(suffix)?;
        Some(Self {
            prefix: prefix.to_string(),
            parts,
            shape,
            suffix_nums,
        })
    }

    fn same_shape(&self, other: &Self) -> bool {
        self.prefix == other.prefix
            && self.parts.len() == other.parts.len()
            && self.shape == other.shape
    }

    /// Orders two tags of the same shape.
    fn cmp_key(&self, other: &Self) -> Ordering {
        (&self.parts, &self.suffix_nums).cmp(&(&other.parts, &other.suffix_nums))
    }
}

/// Nothing, or a few letters optionally ending in `-`/`_` (`v`,
/// `version-`, `release_`).
fn valid_prefix(prefix: &str) -> bool {
    let letters = prefix.trim_end_matches(['-', '_']);
    prefix.len() <= 16
        && prefix.len() - letters.len() <= 1
        && letters.chars().all(|c| c.is_ascii_alphabetic())
        && (letters.is_empty() || !PRERELEASE.contains(&letters.to_ascii_lowercase().as_str()))
}

fn is_prerelease(suffix: &str) -> bool {
    suffix
        .split(|c: char| !c.is_ascii_alphabetic())
        .any(|run| PRERELEASE.contains(&run.to_ascii_lowercase().as_str()))
}

/// `suffix` with its digit runs replaced by `#`, plus those runs parsed --
/// `None` if one overflows.
fn split_digits(suffix: &str) -> Option<(String, Vec<u64>)> {
    let mut shape = String::new();
    let mut nums = Vec::new();
    let mut digits = String::new();
    for c in suffix.chars().chain(std::iter::once('\0')) {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        if !digits.is_empty() {
            nums.push(digits.parse().ok()?);
            digits.clear();
            shape.push('#');
        }
        if c != '\0' {
            shape.push(c);
        }
    }
    Some((shape, nums))
}

/// A tag that moves on to new versions by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Series {
    pub tag: String,
    /// The newest version it covers, which it should be the same image as.
    pub newest: String,
}

/// A newer version that a tag doesn't bring by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upgrade {
    pub tag: String,
    /// The version it is now: the tag itself, unless it's a series.
    pub newest: String,
    /// Whether it moves on to new versions.
    pub moves: bool,
}

/// Some projects have hundreds of them.
const MOST: usize = 12;

/// A tag taken apart where its version ends and at each dot in it.
struct Cut<'a> {
    tag: &'a str,
    /// Where each part of the version ends.
    ends: Vec<usize>,
}

impl<'a> Cut<'a> {
    /// Only for a tag that has a [`Version`].
    fn new(tag: &'a str) -> Option<Self> {
        let parts = Version::parse(tag)?.parts.len();
        let mut at = tag.find(|c: char| c.is_ascii_digit())?;
        let mut ends = Vec::new();
        for _ in 0..parts {
            at += tag[at..]
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(tag.len() - at);
            ends.push(at);
            at += 1;
        }
        Some(Self { tag, ends })
    }

    /// Up to this part, as it's written: `2024.01`.
    fn up_to(&self, parts: usize) -> &'a str {
        &self.tag[..self.ends[parts - 1]]
    }

    fn suffix(&self) -> &'a str {
        &self.tag[self.ends.last().copied().unwrap_or_default()..]
    }

    /// The suffix without a version at its end: `-alpine` for `-alpine3.20`.
    fn plain_suffix(&self) -> &'a str {
        let is_version = |c: char| c.is_ascii_digit() || c == '.';
        self.suffix().trim_end_matches(is_version)
    }
}

/// Whether this tag moves on to new versions: the registry has more exact ones that
/// it covers.
pub fn is_series(tag: &str, tags: &[String]) -> bool {
    let Some(cut) = Cut::new(tag) else {
        return false;
    };
    let parts = cut.ends.len();
    tags.iter().filter_map(|t| Cut::new(t)).any(|other| {
        other.ends.len() > parts
            && other.up_to(parts) == cut.up_to(parts)
            && [other.suffix(), other.plain_suffix()].contains(&cut.suffix())
    })
}

/// The series this version could follow, of those the registry has, narrowest first:
/// `1.25-alpine` and `1-alpine` for `1.25.3-alpine3.20`.
pub fn series(current: &str, tags: &[String]) -> Vec<Series> {
    let (Some(cut), Some(version)) = (Cut::new(current), Version::parse(current)) else {
        return Vec::new();
    };
    let versions: Vec<(Version, &str)> = tags
        .iter()
        .filter_map(|tag| Some((Version::parse(tag)?, tag.as_str())))
        .collect();
    let found = (1..cut.ends.len()).rev().filter_map(|parts| {
        // `16-alpine3.20` gets no more updates once there is a newer Alpine.
        let names = [cut.plain_suffix(), cut.suffix()].map(|s| format!("{}{s}", cut.up_to(parts)));
        let tag = names.into_iter().find(|name| tags.contains(name))?;
        let suffix = &tag[cut.up_to(parts).len()..];
        let covered = versions.iter().filter(|(other, _)| {
            other.prefix == version.prefix
                && other.parts.len() == version.parts.len()
                && other.parts[..parts] == version.parts[..parts]
        });
        // Best one that is built the same way as the series: `16.10-alpine` for
        // `16-alpine`, as nobody knows which Alpine that has.
        let alike = |other: &str| Cut::new(other).is_some_and(|c| c.suffix() == suffix);
        let newest = |tags: &mut dyn Iterator<Item = &(Version, &str)>| {
            tags.max_by(|(a, _), (b, _)| a.cmp_key(b))
                .map(|(_, tag)| tag.to_string())
        };
        let newest = newest(&mut covered.clone().filter(|(_, tag)| alike(tag)))
            .or_else(|| newest(&mut covered.filter(|(other, _)| other.shape == version.shape)))
            .unwrap_or_else(|| current.to_string());
        Some(Series { tag, newest })
    });
    found.collect()
}

/// The versions `current` could be switched to: the newest of each later major version,
/// and of its own if it's stuck on one that no series goes on from. The latest comes
/// first. Each has the same shape as `current`, or is a series of such: whoever has
/// `16.4` may want `17` rather than `17.2`, so then that comes before it.
///
/// What a series brings that `current` could follow is left out, because [`series`]
/// offers that.
pub fn upgrades(current: &str, tags: &[String]) -> Vec<Upgrade> {
    let Some(version) = Version::parse(current) else {
        return Vec::new();
    };
    let moves = is_series(current, tags);
    let covering = match moves {
        true => None,
        false => series(current, tags).pop(),
    };
    let covered = covering.and_then(|series| Some(Cut::new(&series.tag)?.ends.len()));
    let mut majors: BTreeMap<u64, (Version, &str)> = BTreeMap::new();
    for tag in tags {
        let Some(other) = Version::parse(tag) else {
            continue;
        };
        let is_later = other.same_shape(&version)
            && other.cmp_key(&version) == Ordering::Greater
            && !(is_date(&other) && !is_date(&version))
            && covered.is_none_or(|parts| other.parts[..parts] != version.parts[..parts]);
        let best = majors.get(&other.parts[0]);
        if is_later && best.is_none_or(|(best, _)| other.cmp_key(best) == Ordering::Greater) {
            majors.insert(other.parts[0], (other, tag));
        }
    }
    // The next one stays, as some apps have to go through all of them.
    let next = majors.pop_first();
    let latest = majors.into_iter().rev().take(MOST - 1);
    let found = latest.chain(next).flat_map(|(_, (_, tag))| {
        let itself = Upgrade {
            tag: tag.to_string(),
            newest: newest_of(tag, tags).unwrap_or_else(|| tag.to_string()),
            moves: is_series(tag, tags),
        };
        let widest = series(tag, tags).pop().map(|series| Upgrade {
            newest: newest_of(&series.tag, tags).unwrap_or(series.newest),
            tag: series.tag,
            moves: true,
        });
        let both = [widest, Some(itself)];
        let [a, b] = if moves { [1, 0] } else { [0, 1] };
        [both[a].clone(), both[b].clone()]
    });
    found.flatten().collect()
}

/// The newest version a series covers now. `None` if it's none.
fn newest_of(tag: &str, tags: &[String]) -> Option<String> {
    covered(tag, tags).into_iter().next()
}

/// The versions a series covers, the newest first. Those that are built the same way
/// come before all others: `16.4-alpine` before `16.10-alpine3.22` for `16-alpine`.
pub fn covered(tag: &str, tags: &[String]) -> Vec<String> {
    let Some(cut) = Cut::new(tag) else {
        return Vec::new();
    };
    let parts = cut.ends.len();
    let covered = tags.iter().filter_map(|other| {
        let found = Cut::new(other)?;
        let is_covered = found.ends.len() > parts
            && found.up_to(parts) == cut.up_to(parts)
            && [found.suffix(), found.plain_suffix()].contains(&cut.suffix());
        let alike = found.suffix() == cut.suffix();
        is_covered.then_some((alike, Version::parse(other)?, other))
    });
    let mut covered: Vec<_> = covered.collect();
    covered.sort_by(|(alike, a, _), (other, b, _)| other.cmp(alike).then_with(|| b.cmp_key(a)));
    covered.into_iter().map(|(.., tag)| tag.clone()).collect()
}

/// Whether `version`, such as an image says it has, can be what `tag` stands for:
/// `v2.11.9` for `2`. `None` if there is no version in the tag to compare with.
pub fn agrees(tag: &str, version: &str) -> Option<bool> {
    let tag = Version::parse(tag)?;
    let version = Version::parse(version);
    Some(version.is_some_and(|version| version.parts.starts_with(&tag.parts)))
}

/// Many projects also have tags such as `20261227`, which come after no version.
fn is_date(version: &Version) -> bool {
    version.parts.len() == 1 && version.parts[0] >= 1000
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_version(image: &str) -> bool {
        crate::image::ImageRef::parse(image).is_some_and(|i| i.version().is_some())
    }

    fn tags(t: &[&str]) -> Vec<String> {
        t.iter().map(|s| s.to_string()).collect()
    }

    /// Those that move on are marked with what they are now.
    fn found(current: &str, all: &[&str]) -> Vec<String> {
        let found = upgrades(current, &tags(all)).into_iter();
        found
            .map(|u| match u.moves {
                true => format!("{} ({})", u.tag, u.newest),
                false => u.tag,
            })
            .collect()
    }

    #[test]
    fn recognises_versions() {
        for image in [
            "nginx:1.25.3",
            "ghcr.io/home-assistant/home-assistant:2026.10.2",
            "postgres:16-alpine",
            "app:v2.1",
            "lscr.io/linuxserver/sonarr:4.0.9.2244-ls257",
            "app:version-1.2.3",
        ] {
            assert!(is_version(image), "{image}");
        }
        for image in [
            "nginx",
            "nginx:latest",
            "nginx:alpine",
            "ghcr.io/home-assistant/home-assistant:stable",
            "ghcr.io/home-assistant/home-assistant:2026.11.0b3",
            "ghcr.io/home-assistant/home-assistant:2026.11.0.dev20261020",
            "app:1.0.0-rc1",
            "app:2.0-beta.2",
        ] {
            assert!(!is_version(image), "{image}");
        }
    }

    #[test]
    fn major_versions_of_a_series() {
        let postgres = [
            "9.6",
            "15",
            "16",
            "16.4",
            "16.10",
            "17",
            "17.1",
            "17.6",
            "18",
            "18.1",
            "19beta1",
            "18-alpine",
            "18.1-alpine3.22",
            "20261227",
            "latest",
        ];
        assert_eq!(found("16", &postgres), ["18 (18.1)", "17 (17.6)"]);
        // It could follow 16, so 16.10 isn't mentioned.
        assert_eq!(
            found("16.4", &postgres),
            ["18 (18.1)", "18.1", "17 (17.6)", "17.6"]
        );
        assert_eq!(
            found("16-alpine", &postgres),
            ["18-alpine (18.1-alpine3.22)"]
        );
        assert_eq!(found("18", &postgres), [""; 0]);
        assert_eq!(found("20260101", &postgres), ["20261227"]);
    }

    #[test]
    fn versions_of_a_narrow_series() {
        let all = ["1", "1.25", "1.25.4", "1.27", "1.27.3", "2", "2.0", "2.0.1"];
        assert_eq!(
            found("1.25", &all),
            ["2.0 (2.0.1)", "2 (2.0.1)", "1.27 (1.27.3)", "1 (1.27.3)"]
        );
        // Here it's only a matter of following 1.
        assert_eq!(found("1.25.4", &all), ["2 (2.0.1)", "2.0.1"]);
    }

    #[test]
    fn versions_without_a_series() {
        let all = ["1.2.3", "1.2.9", "1.4.0", "2.0.1", "3.1.0"];
        assert_eq!(found("1.2.3", &all), ["3.1.0", "2.0.1", "1.4.0"]);
        assert_eq!(found("3.0.0", &["3.0.1"]), ["3.0.1"]);
        let calver = [
            "2026.9.1",
            "2026.9.4",
            "2026.10.0",
            "2026.10.2",
            "2026.10",
            "2026.11.0b3",
            "2026.11.0.dev20261020",
            "stable",
            "sha256-ff875078181a0383bf3fca9f061be12d61.sig",
        ];
        // Numeric, not lexical: 2026.10 is newer than 2026.9.
        assert_eq!(
            found("2026.9.1", &calver),
            ["2026.10 (2026.10.2)", "2026.10.2"]
        );
        assert_eq!(found("2026.10.2", &calver), [""; 0]);
    }

    #[test]
    fn only_so_many_and_the_next_one() {
        let all: Vec<String> = (1..200).map(|major| major.to_string()).collect();
        let all: Vec<&str> = all.iter().map(String::as_str).collect();
        let found = found("100", &all);
        assert_eq!(found.len(), MOST);
        assert_eq!(
            [&found[0], &found[1], &found[MOST - 1]],
            ["199", "198", "101"]
        );
    }

    #[test]
    fn only_compares_the_same_shape() {
        let all = [
            "16.4-alpine3.20",
            "16.5-alpine3.21",
            "16.5-bookworm",
            "17-alpine",
            "17.0",
            "v16.9-alpine3.21",
        ];
        assert_eq!(found("16.4-alpine3.20", &all), ["16.5-alpine3.21"]);
        assert_eq!(found("v1.2", &["1.9", "v1.3", "v2.0"]), ["v2.0", "v1.3"]);
    }

    #[test]
    fn suffix_build_numbers_count_after_the_version() {
        let all = [
            "4.0.9.2244-ls257",
            "4.0.9.2244-ls260",
            "4.0.10.2544-ls261",
            "4.0.9.2244",
        ];
        assert_eq!(found("4.0.9.2244-ls257", &all), ["4.0.10.2544-ls261"]);
        assert_eq!(found("4.0.9.2244-ls257", &all[..2]), ["4.0.9.2244-ls260"]);
    }

    #[test]
    fn series_to_follow() {
        let found = |current: &str, all: &[&str]| -> Vec<(String, String)> {
            let found = series(current, &tags(all)).into_iter();
            found.map(|s| (s.tag, s.newest)).collect()
        };
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        let postgres = [
            "16",
            "16-alpine",
            "16-alpine3.20",
            "16.4",
            "16.4-alpine3.20",
            "16.10",
            "16.10-alpine3.22",
            "17",
            "17.1",
            "18-rc1",
            "latest",
        ];
        assert_eq!(found("16.4", &postgres), [pair("16", "16.10")]);
        assert_eq!(
            found("16.4-alpine3.20", &postgres),
            [pair("16-alpine", "16.10-alpine3.22")]
        );
        assert_eq!(
            found(
                "16.4-alpine3.20",
                &["16-alpine", "16.9-alpine", "16.9-alpine3.23"]
            ),
            [pair("16-alpine", "16.9-alpine")]
        );
        assert_eq!(
            found("16.4-alpine3.20", &["16-alpine3.20"]),
            [pair("16-alpine3.20", "16.4-alpine3.20")]
        );
        assert_eq!(
            found("v1.25.3", &["v1", "v1.25", "v1.25.4", "v1.30.0", "1"]),
            [pair("v1.25", "v1.25.4"), pair("v1", "v1.30.0")]
        );
        // As the tag writes it, not as a number.
        assert_eq!(
            found("2024.01.5", &["2024.1", "2024.01"]),
            [pair("2024.01", "2024.01.5")]
        );
        for none in ["16", "17.1-bookworm", "latest", "18-rc1"] {
            assert_eq!(found(none, &postgres), [], "{none}");
        }
        assert_eq!(found("4.0.9.2244-ls257", &["latest", "4"]), []);
    }

    #[test]
    fn what_a_series_covers() {
        let all = tags(&["2", "2.9", "2.10", "2.10.1", "2.10.1-alpine", "20.1", "3.0"]);
        assert_eq!(covered("2", &all), ["2.10.1", "2.10", "2.9"]);
        assert_eq!(covered("3.0", &all), [""; 0]);
        let mixed = tags(&["16-alpine", "16.4-alpine", "16.10-alpine3.22"]);
        assert_eq!(
            covered("16-alpine", &mixed),
            ["16.4-alpine", "16.10-alpine3.22"]
        );
    }

    #[test]
    fn a_version_that_fits_the_tag() {
        assert_eq!(agrees("2", "v2.11.9"), Some(true));
        assert_eq!(agrees("2.11.9-alpine", "2.11.9"), Some(true));
        // That's what it is built on.
        assert_eq!(agrees("16", "24.04"), Some(false));
        assert_eq!(agrees("2", "main"), Some(false));
        assert_eq!(agrees("latest", "2.1"), None);
    }

    #[test]
    fn a_series_or_a_version() {
        let all = tags(&[
            "16",
            "16-alpine",
            "16.4",
            "16.4-alpine3.20",
            "17",
            "17-bookworm",
            "17-rc1",
            "v3",
            "v3.1",
        ]);
        for yes in ["16", "16-alpine", "v3"] {
            assert!(is_series(yes, &all), "{yes}");
        }
        for no in ["16.4", "17", "17-bookworm", "16-bookworm", "3", "latest"] {
            assert!(!is_series(no, &all), "{no}");
        }
    }

    #[test]
    fn nothing_for_floating_or_prerelease_tags() {
        assert_eq!(found("latest", &["1.0", "2.0"]), [""; 0]);
        assert_eq!(found("1.0.0-rc1", &["1.0.0-rc2", "1.0.1-rc1"]), [""; 0]);
        assert_eq!(found("1.0", &["1.1-rc1", "1.1b1"]), [""; 0]);
    }
}
