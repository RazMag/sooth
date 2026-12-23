//! Before and after for the edits sooth makes. Most cases come from v1's
//! patchers (`iniedit`, `containerref`, `autoupdate`, `install`, `envfile`).
//! v1 also matched `[container]` and `autoupdate=`; podman rejects both, so
//! here they are just other names.

#![allow(clippy::unwrap_used)]

use quadlet::{AutoUpdate, EditError, QuadletFile};

#[track_caller]
fn check(before: &str, after: &str, edit: impl Fn(&mut QuadletFile) -> Result<(), EditError>) {
    let mut file = QuadletFile::parse(before);
    edit(&mut file).unwrap();
    assert_eq!(file.to_string(), after);
    // A second time changes nothing.
    edit(&mut file).unwrap();
    assert_eq!(file.to_string(), after, "not idempotent");
}

#[test]
fn add_goes_at_the_end_of_the_section() {
    let network = |f: &mut QuadletFile| f.add("Pod", "Network", "b.network");
    check(
        "[Unit]\nDescription=x\n\n[Pod]\nPublishPort=80:80\n",
        "[Unit]\nDescription=x\n\n[Pod]\nPublishPort=80:80\nNetwork=b.network\n",
        network,
    );
    check(
        "[Pod]\nPublishPort=80:80\n\n\n",
        "[Pod]\nPublishPort=80:80\nNetwork=b.network\n\n\n",
        network,
    );
    check("[Pod]\n", "[Pod]\nNetwork=b.network\n", network);
}

#[test]
fn add_leaves_other_values_alone() {
    check(
        "[Pod]\nNetwork=a.network\n",
        "[Pod]\nNetwork=a.network\nNetwork=b.network\n",
        |f| f.add("Pod", "Network", "b.network"),
    );
    check(
        "[Container]\nImage=alpine\nEnvironmentFile=/etc/other.env\n",
        "[Container]\nImage=alpine\nEnvironmentFile=/etc/other.env\nEnvironmentFile=./web.env\n",
        |f| f.add("Container", "EnvironmentFile", "./web.env"),
    );
}

#[test]
fn add_creates_a_missing_section() {
    check(
        "[Unit]\nDescription=x\n",
        "[Unit]\nDescription=x\n\n[Pod]\nNetwork=a.network\n",
        |f| f.add("Pod", "Network", "a.network"),
    );
    check("", "[Pod]\nNetwork=a.network\n", |f| {
        f.add("Pod", "Network", "a.network")
    });
}

#[test]
fn remove_value_takes_only_the_exact_match() {
    check(
        "[Pod]\nVolume=a.volume:/a\nVolume=b.volume:/b\n",
        "[Pod]\nVolume=b.volume:/b\n",
        |f| f.remove_value("Pod", "Volume", "a.volume:/a"),
    );
    check(
        "[Container]\nImage=alpine\nEnvironmentFile=x.env\n\n[Install]\nWantedBy=default.target\n",
        "[Container]\nImage=alpine\n\n[Install]\nWantedBy=default.target\n",
        |f| f.remove_value("Container", "EnvironmentFile", "x.env"),
    );
}

#[test]
fn replace_keeps_the_rest_of_the_line() {
    let mut file = QuadletFile::parse(
        "# keep\n[Container]\nImage = nginx:1.25 \r\nPod=a.pod\n[Image]\nImage=nginx:1.25\n",
    );
    let replaced = file.replace("Container", "Image", "nginx:1.25", "nginx:1.27");
    assert_eq!(replaced, Ok(true));
    assert_eq!(
        file.to_string(),
        "# keep\n[Container]\nImage = nginx:1.27 \r\nPod=a.pod\n[Image]\nImage=nginx:1.25\n"
    );
}

#[test]
fn pod_is_set_in_its_own_section() {
    let pod = |f: &mut QuadletFile| f.set("Container", "Pod", "app.pod");
    check(
        "[Unit]\nPod=not-this-one\n\n[Container]\nImage=alpine\n\n[Install]\nWantedBy=default.target\n",
        "[Unit]\nPod=not-this-one\n\n[Container]\nImage=alpine\nPod=app.pod\n\n[Install]\nWantedBy=default.target\n",
        pod,
    );
    check(
        "[Container]\nImage=alpine\nPod=old.pod\nEnvironmentFile=x.env\n",
        "[Container]\nImage=alpine\nPod=app.pod\nEnvironmentFile=x.env\n",
        pod,
    );
    check(
        "[Container]\nImage=alpine\nPod=app.pod\n\n[Install]\nWantedBy=default.target\n",
        "[Container]\nImage=alpine\n\n[Install]\nWantedBy=default.target\n",
        |f| f.remove("Container", "Pod"),
    );
}

#[test]
fn auto_update_on() {
    let on = |f: &mut QuadletFile| f.set_auto_update(Some(AutoUpdate::Registry));
    check(
        "[Container]\n# keep me\nImage=alpine\n\n[Install]\nWantedBy=default.target\n",
        "[Container]\n# keep me\nImage=alpine\nAutoUpdate=registry\n\n[Install]\nWantedBy=default.target\n",
        on,
    );
    check(
        "[Container]\nImage=alpine\nAutoUpdate=local\nLabel=x=y\n",
        "[Container]\nImage=alpine\nAutoUpdate=registry\nLabel=x=y\n",
        on,
    );
    check(
        "[Service]\nAutoUpdate=nonsense\n\n[Container]\nImage=alpine\n",
        "[Service]\nAutoUpdate=nonsense\n\n[Container]\nImage=alpine\nAutoUpdate=registry\n",
        on,
    );
    check(
        "[Container]\nImage=alpine",
        "[Container]\nImage=alpine\nAutoUpdate=registry",
        on,
    );
}

#[test]
fn auto_update_off() {
    let off = |f: &mut QuadletFile| f.set_auto_update(None);
    check(
        "[Container]\nAutoUpdate=local\nImage=alpine\nAutoUpdate=registry\n",
        "[Container]\nImage=alpine\n",
        off,
    );
    check(
        "[Volume]\nVolumeName=data\n",
        "[Volume]\nVolumeName=data\n",
        off,
    );
}

#[test]
fn auto_update_is_read_as_podman_does() {
    let policy =
        |v: &str| QuadletFile::parse(&format!("[Container]\nAutoUpdate={v}\n")).auto_update();
    assert_eq!(policy("registry"), Some(AutoUpdate::Registry));
    assert_eq!(policy("LOCAL"), Some(AutoUpdate::Local));
    assert_eq!(policy("disabled"), None);
    assert_eq!(policy(""), None);
}

#[test]
fn start_at_boot_on() {
    let on = |f: &mut QuadletFile| f.set_starts_at_boot(true);
    check(
        "[Container]\nImage=alpine\n",
        "[Container]\nImage=alpine\n\n[Install]\nWantedBy=default.target\n",
        on,
    );
    check(
        "[Container]\nImage=alpine",
        "[Container]\nImage=alpine\n\n[Install]\nWantedBy=default.target",
        on,
    );
    check(
        "[Container]\nImage=alpine\n\n[Install]\nWantedBy=multi-user.target\nAlias=web.service\n",
        "[Container]\nImage=alpine\n\n[Install]\nWantedBy=multi-user.target\nAlias=web.service\nWantedBy=default.target\n",
        on,
    );
    let shared = "[Container]\nImage=alpine\n\n[Install]\nWantedBy=other.target default.target\n";
    check(shared, shared, on);
}

#[test]
fn start_at_boot_off() {
    let off = |f: &mut QuadletFile| f.set_starts_at_boot(false);
    check(
        "[Container]\nImage=alpine\n\n[Install]\nWantedBy=default.target\n\n[Service]\nRestart=always\n",
        "[Container]\nImage=alpine\n\n[Service]\nRestart=always\n",
        off,
    );
    check(
        "[Container]\nImage=alpine\n\n[Install]\nWantedBy=default.target\n",
        "[Container]\nImage=alpine\n",
        off,
    );
    check(
        "[Install]\nWantedBy=default.target other.target\nRequiredBy=default.target\nAlias=web.service\n",
        "[Install]\nWantedBy=other.target\nAlias=web.service\n",
        off,
    );
    // Not ours to tidy up.
    for same in [
        "[Container]\nImage=alpine\n",
        "[Container]\nImage=alpine\n\n[Install]\nWantedBy=multi-user.target\n",
        "[Container]\nImage=alpine\n\n[Install]\n",
    ] {
        check(same, same, off);
    }
    // v1 dropped the comment along with the section.
    check(
        "[Container]\nImage=alpine\n\n[Install]\n# at boot\nWantedBy=default.target\n",
        "[Container]\nImage=alpine\n\n[Install]\n# at boot\n",
        off,
    );
}
