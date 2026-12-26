//! Compares this crate with podman's own quadlet generator. Needs podman 5.4 or
//! newer, so it only runs when asked: `cargo test -p quadlet -- --ignored`.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

use quadlet::{FileName, FolderPath, QuadletFile, Unit};

const GENERATOR: &str = "/usr/lib/systemd/user-generators/podman-user-generator";

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("quadlet-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The generated units, or podman's complaint.
fn generate(dir: &Path) -> Result<String, String> {
    let out = Command::new(GENERATOR)
        .args(["-dryrun", "-user"])
        .env("QUADLET_UNIT_DIRS", dir)
        .output()
        .unwrap();
    let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
    let said = text(out.stderr);
    if said.contains("error loading") {
        Err(said)
    } else {
        Ok(text(out.stdout))
    }
}

/// Podman repeats the file's own section as `[X-Container]`, after reading it.
#[test]
#[ignore = "needs podman 5.4 or newer"]
fn values_match() {
    for (i, body) in [
        "Label=a=1\nLabel=b=2",
        "  Label  =  a=1  ",
        "Label=a   \\\n\t  b=1",
        "Label=a=\\\n\n\nb",
        "Label=a=1\\\n#not \\\nb",
        "Label=a=1\\\n   \\\n  b",
        "Label=a=1\\\n[Service]",
        "Label=a=1 \\\r\n  b\r",
        "# comment \\\nLabel=a=1",
        "La\\\nbel=a=1",
        "Label=q\\  \n  r",
        "Label=a=1 #not a comment",
        "Label=a=\u{a0}z\u{a0}",
        "Label=\nLabel=a=1",
        "Label=a=1 \\",
    ]
    .iter()
    .enumerate()
    {
        let text = format!("[Container]\nImage=docker.io/x\n{body}");
        let dir = Dir::new(&format!("values-{i}"));
        std::fs::write(dir.0.join("t.container"), &text).unwrap();
        let podman = QuadletFile::parse(&generate(&dir.0).unwrap());
        let ours = QuadletFile::parse(&text);
        let labels = |file: &QuadletFile, section: &str| -> Vec<String> {
            file.entries()
                .filter(|e| e.section == section && e.key == "Label")
                .map(|e| e.value.trim_end().to_string())
                .collect()
        };
        assert_eq!(
            labels(&ours, "Container"),
            labels(&podman, "X-Container"),
            "{body:?}"
        );
    }
}

#[test]
#[ignore = "needs podman 5.4 or newer"]
fn problems_match() {
    for (i, text) in [
        "[Container]\nImage=docker.io/x\n",
        " [Container] \nImage=docker.io/x\n",
        "",
        "# only a comment\n",
        "[Container]\nImage=docker.io/x\n[X-Sooth]\nIcon=a\n",
        "[Container]\nImage\n",
        "[Container]\nImage=docker.io/x\n=v\n",
        "Early=1\n[Container]\nImage=docker.io/x\n",
        "[Container] \\\nImage=docker.io/x\n",
        "[Container\nImage=docker.io/x\n",
        "[Container] # c\nImage=docker.io/x\n",
        "[Conta]iner]\nImage=docker.io/x\n",
        "[]\n[Container]\nImage=docker.io/x\n",
        "[a[b]\n[Container]\nImage=docker.io/x\n",
        "\u{feff}[Container]\nImage=docker.io/x\n",
    ]
    .iter()
    .enumerate()
    {
        let dir = Dir::new(&format!("problems-{i}"));
        std::fs::write(dir.0.join("t.container"), text).unwrap();
        let podman = generate(&dir.0);
        let ours = QuadletFile::parse(text).problems();
        assert_eq!(
            ours.is_empty(),
            podman.is_ok(),
            "{text:?}\n{ours:?}\n{podman:?}"
        );
    }
}

#[test]
#[ignore = "needs podman 5.4 or newer"]
fn names_match() {
    let files = [
        ("web.container", "[Container]\nImage=docker.io/x\n"),
        (
            "own.container",
            "[Container]\nImage=docker.io/x\nServiceName=custom\n",
        ),
        (
            "named.container",
            "[Container]\nImage=docker.io/x\nContainerName=mine\n",
        ),
        ("data.volume", "[Volume]\nServiceName=other\n"),
        ("net.network", "[Network]\nNetworkName=lan\n"),
        ("base.image", "[Image]\nImage=docker.io/x\n"),
        (
            "app.build",
            "[Build]\nImageTag=localhost/a\nFile=/x/Containerfile\n",
        ),
        ("k.kube", "[Kube]\nYaml=/x.yml\n"),
        ("p.pod", "[Pod]\n"),
    ];
    let dir = Dir::new("names");
    for (name, text) in files {
        std::fs::write(dir.0.join(name), text).unwrap();
    }
    let out = generate(&dir.0).unwrap();
    for (name, text) in files {
        let unit = Unit {
            name: FileName::parse(name).unwrap(),
            folder: FolderPath::default(),
            file: QuadletFile::parse(text),
        };
        let header = format!("---{}---\n", unit.service());
        let Some((_, rest)) = out.split_once(&header) else {
            panic!("podman didn't generate {header}\n{out}");
        };
        let service = rest.split("\n---").next().unwrap();
        if let Some(podman_name) = unit.podman_name() {
            let short = format!("systemd-{}", unit.service().base());
            // %N is the service's name without `.service`.
            let service = service.replace("systemd-%N", &short);
            assert!(service.contains(&podman_name), "{podman_name}\n{service}");
        }
    }
}

/// Each drop-in adds a label with its own path.
#[test]
#[ignore = "needs podman 5.4 or newer"]
fn drop_ins_match() {
    let files = [
        "container.d/10.conf",
        "a-b.container.d/21.conf",
        "a-b@x.container.d/24.conf",
        "m/a-b@x.container.d/10.conf",
        "m/a-b@x.container.d/20.conf",
        "m/a-b@x.container.d/21.conf",
        "m/a-b@.container.d/22.conf",
        "m/a-.container.d/20.conf",
        "m/a-.container.d/22.conf",
        "m/a-.container.d/23.conf",
        "m/a-@.container.d/23.conf",
        "m/s/a-b@x.container.d/20.conf",
        "m/s/a-b@x.container.d/30.conf",
        "m/s/a-b@x.container.d/more/40.conf",
        "m/x.container.d/01.conf",
        "z/container.d/05.conf",
    ];
    let dir = Dir::new("dropins");
    for path in files {
        let file = dir.0.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, format!("[Container]\nLabel={path}=1\n")).unwrap();
    }
    for name in ["a-b@x.container", "a-b.container"] {
        let file = dir.0.join("m").join(name);
        std::fs::write(&file, "[Container]\nImage=docker.io/x\n").unwrap();
        let out = generate(&dir.0).unwrap();
        std::fs::remove_file(file).unwrap();
        let service = out.split("ExecStart=").nth(1).unwrap();
        let ours = quadlet::dropins::applying(&FileName::parse(name).unwrap(), files);
        let mut expected = ours.clone();
        expected.sort_unstable();
        let podman: Vec<_> = service
            .lines()
            .next()
            .unwrap()
            .split(" --label ")
            .skip(1)
            .map(|label| label.split("=1").next().unwrap())
            .collect();
        // Podman sorts the labels.
        assert_eq!(podman, expected, "{name}");
    }
}
