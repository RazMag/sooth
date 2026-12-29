//! What a release of sooth 2 is called, against the updater of sooth 1.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use self_update::update::{Release, ReleaseAsset};

const WORKFLOW: &str = include_str!("../../../.github/workflows/release.yml");
const TARGETS: [&str; 2] = ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"];

/// Whether sooth 1 finds something for itself among these files.
fn is_taken(names: &[&str], target: &str) -> bool {
    let assets = names
        .iter()
        .map(|name| ReleaseAsset::new(*name, "https://example.org"));
    let release = Release::builder()
        .version("2.0.0-beta.1")
        .assets(assets)
        .build()
        .unwrap();
    release.asset_for(target, None).is_some()
}

#[test]
fn sooth_1_takes_nothing_of_sooth_2() {
    let assets = WORKFLOW
        .lines()
        .filter_map(|line| line.trim().strip_prefix("- asset: "));
    let mut names: Vec<_> = assets.collect();
    // `install.sh` asks for these.
    assert_eq!(names, ["sooth2-amd64", "sooth2-arm64"]);
    names.push("SHA256SUMS");
    for target in TARGETS {
        assert!(!is_taken(&names, target), "{target}");
        // That it's able to find something at all.
        assert!(is_taken(&[&format!("sooth-{target}")], target));
        assert!(is_taken(&[&target.replace("-unknown", "")], target));
    }
}
