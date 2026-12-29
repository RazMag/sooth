//! Trying out a change with podman's own generator before making it.

use std::collections::BTreeMap;

use quadlet::{FileName, ServiceName};

use crate::files::{FilePath, Files};
use crate::{Error, Result};

/// Where podman puts its generator, depending on the distribution.
pub(crate) const GENERATOR: &str = r#"
g=
for p in /usr/lib/systemd/user-generators/podman-user-generator \
         /usr/libexec/podman/quadlet /usr/lib/podman/quadlet; do
  if [ -x "$p" ]; then g=$p; break; fi
done
"#;

const NO_GENERATOR: i32 = 5;
const NOT_LOADED: i32 = 4;

/// What a change would do. Only what is new: complaints podman already has
/// about other files are left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Check {
    /// Why podman rejects something.
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    /// Services that exist now and wouldn't after the change. Besides units
    /// that are removed or renamed, that's everything in the same folder as a
    /// file podman can't read.
    pub lost: Vec<ServiceName>,
    /// Services that would do something else than now. A file that only moves
    /// changes its service if it has paths that are relative to its folder.
    pub changed: Vec<ServiceName>,
    /// The service podman makes of each quadlet.
    pub generated: BTreeMap<ServiceName, String>,
    /// The same as it is now.
    pub before: BTreeMap<ServiceName, String>,
    place: Place,
}

/// What podman's generator makes of a folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Generated {
    pub services: BTreeMap<ServiceName, String>,
    /// Its complaints. Those that begin with `Warning: ` aren't errors.
    pub said: Vec<String>,
}

/// Where a machine has its quadlets.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Place {
    pub folder: String,
    pub home: String,
}

impl Place {
    /// `text` with the paths systemd would fill in.
    fn filled_in(&self, text: &str) -> String {
        let text = text.replace("%h/", &format!("{}/", self.home));
        match self.folder.strip_suffix("/containers/systemd") {
            Some(config) => text.replace("%E/", &format!("{config}/")),
            None => text,
        }
    }
}

impl Check {
    pub fn compare(
        place: Place,
        old: Generated,
        new: Generated,
        moved: &[(String, String)],
    ) -> Self {
        let (warnings, errors) = new
            .said
            .into_iter()
            .filter(|m| !old.said.contains(m))
            .partition(|m| m.starts_with("Warning: "));
        let (before, generated) = (old.services, new.services);
        let elsewhere = |text: String| {
            moved.iter().fold(text, |text, (from, to)| {
                let folder = &place.folder;
                let (from, to) = (format!("{folder}/{from}"), format!("{folder}/{to}"));
                with_path(&text, &from, &to)
            })
        };
        let changed = before.keys().filter(|service| {
            let new = what_it_does(service, &generated, |line| place.filled_in(line));
            let old = what_it_does(service, &before, |line| elsewhere(place.filled_in(line)));
            new.is_some() && new != old
        });
        Self {
            changed: changed.cloned().collect(),
            errors,
            warnings,
            lost: before
                .keys()
                .filter(|s| !generated.contains_key(s))
                .cloned()
                .collect(),
            generated,
            before,
            place,
        }
    }

    /// The services whose commands name one of these files or folders. Each is a
    /// full path on the machine.
    pub fn naming(&self, paths: &[String]) -> Vec<ServiceName> {
        let names_one = |text: &str| {
            let lines = text.lines().filter(|line| line.starts_with("Exec"));
            let text = self.place.filled_in(&lines.collect::<Vec<_>>().join("\n"));
            paths.iter().any(|path| names(&text, path))
        };
        let services = self.generated.iter().filter(|(_, text)| names_one(text));
        services.map(|(service, _)| service.clone()).collect()
    }

    /// The quadlet a service comes from, now or after the change.
    pub fn quadlet(&self, service: &ServiceName) -> Option<FileName> {
        let text = self.generated.get(service);
        let text = text.or_else(|| self.before.get(service))?;
        let path = values(text, "SourcePath").next()?;
        FileName::parse(path.rsplit('/').next()?).ok()
    }

    /// The service of the pod that starts this one after the change.
    pub fn pod_of(&self, service: &ServiceName) -> Option<ServiceName> {
        let text = self.generated.get(service)?;
        let mut pods = values(text, "BindsTo").filter_map(ServiceName::parse);
        pods.find(|pod| {
            let pod = self.generated.get(pod);
            pod.is_some_and(|text| values(text, "Wants").any(|w| w == service.as_str()))
        })
    }

    /// Whether it does something and ends, rather than staying up.
    pub fn is_oneshot(&self, service: &ServiceName) -> bool {
        let text = self.generated.get(service);
        text.is_some_and(|text| values(text, "Type").last() == Some("oneshot"))
    }
}

/// The values of each `key=` line.
fn values<'a>(text: &'a str, key: &'a str) -> impl Iterator<Item = &'a str> {
    text.lines()
        .filter_map(move |line| line.strip_prefix(key)?.strip_prefix('='))
}

/// What has to be different for a service to need a restart. Neither where its
/// file is, nor a comment, nor who else is in a pod: a new member is started
/// without the pod.
///
/// Podman puts some options in another order each time, such as labels. So the
/// words of its commands are sorted. An order that matters is also in the
/// quadlet's own lines, which are here too, as `[X-Container]`.
fn what_it_does(
    service: &ServiceName,
    all: &BTreeMap<ServiceName, String>,
    with_paths: impl Fn(&str) -> String,
) -> Option<Vec<String>> {
    let is_member = |name: &str| {
        let member = ServiceName::parse(name).and_then(|name| all.get(&name));
        member.is_some_and(|text| values(text, "BindsTo").any(|pod| pod == service.as_str()))
    };
    let matters = |line: &&str| {
        !line.is_empty()
            && !line.starts_with(['#', ';'])
            && !line.starts_with("SourcePath=")
            && !["Wants=", "Before="]
                .iter()
                .any(|key| line.strip_prefix(key).is_some_and(is_member))
    };
    let lines = all.get(service)?.lines().filter(matters).map(|line| {
        let line = with_paths(line);
        if !line.starts_with("Exec") {
            return line;
        }
        let mut words: Vec<_> = line.split_whitespace().collect();
        words.sort_unstable();
        words.join(" ")
    });
    Some(lines.collect())
}

/// What systemd goes by for one service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loaded {
    /// As `systemctl cat` shows it: each file it's made of, below its path.
    Service(String),
    /// There is no such service. This is all podman says about its quadlets, which can
    /// be nothing.
    Missing(Vec<String>),
}

impl Files {
    /// The service podman made of a quadlet the last time systemd read its units.
    pub async fn loaded(&self, service: &ServiceName) -> Result<Loaded> {
        let script = r#"
systemctl --user --no-pager cat -- "$1" 2>/dev/null && exit
[ -n "$g" ] || exit 5
if [ -d "$q" ]; then QUADLET_UNIT_DIRS=$q "$g" -dryrun -user 2>&1 >/dev/null; fi
exit 4
"#;
        let what = "reading the service";
        let cmd = self.script(what, &format!("{GENERATOR}{script}"));
        let out = self.transport().output(cmd.arg(service.as_str())).await?;
        match out.code {
            0 => Ok(Loaded::Service(out.text())),
            NOT_LOADED => Ok(Loaded::Missing(messages(&out.text()))),
            NO_GENERATOR => Err(Error::Missing("podman's quadlet generator".to_string())),
            code => Err(Error::Failed {
                what: what.to_string(),
                code,
                message: out.stderr.trim().to_string(),
            }),
        }
    }

    /// Tries a change on a copy: each path with its new text, or `None` to
    /// remove it. Nothing on the machine changes.
    pub async fn check(&self, changes: &[(FilePath, Option<String>)]) -> Result<Check> {
        self.check_moved(changes, &[]).await
    }

    /// The same if these files or folders get another path, each with the new
    /// one. That a service then uses the new path isn't a change.
    pub async fn check_moved(
        &self,
        changes: &[(FilePath, Option<String>)],
        moved: &[(String, String)],
    ) -> Result<Check> {
        let script = r#"
[ -n "$g" ] || exit 5
w=$(mktemp -d -- "$XDG_RUNTIME_DIR/sooth-check-XXXXXX") || exit 1
trap 'rm -rf -- "$w"' EXIT
# The generator says where a link leads.
w=$(cd -- "$w" && pwd -P) || exit 1
# Under their full paths, because a quadlet can name files outside the folder,
# such as `../../shared.env`.
mkdir -p -- "$w/old$q" "$w/new$q" || exit 1
if [ -d "$q" ]; then
  (cd "$q" && pack) > "$w/tar"
  for v in old new; do tar -xf "$w/tar" -C "$w/$v$q" || exit 1; done
fi
while [ $# -gt 0 ]; do
  f=$w/new$q/$2
  if [ "$1" = write ]; then
    mkdir -p -- "$(dirname -- "$f")" && printf %s "$3" > "$f" || exit 1
  else
    rm -f -- "$f"
  fi
  shift 3
done
for v in old new; do
  QUADLET_UNIT_DIRS=$w/$v$q "$g" -dryrun -user > "$w/$v.out" 2> "$w/$v.err"
done
printf '%s\0%s\0%s\0' "$w" "$q" "$HOME"
for p in old.out old.err new.out new.err; do cat "$w/$p"; printf '\0'; done
"#;
        let what = "checking the change";
        let mut cmd = self.script(what, &format!("{GENERATOR}{script}"));
        for (path, text) in changes {
            let action = if text.is_some() { "write" } else { "remove" };
            cmd = cmd
                .arg(action)
                .arg(path.as_str())
                .arg(text.as_deref().unwrap_or_default());
        }
        let out = self.transport().output(cmd).await?;
        match out.code {
            0 => read(&out.text(), moved).ok_or_else(|| Error::Unexpected {
                what: "podman's generator".to_string(),
                detail: "its answer is cut off".to_string(),
            }),
            NO_GENERATOR => Err(Error::Missing("podman's quadlet generator".to_string())),
            code => Err(Error::Failed {
                what: what.to_string(),
                code,
                message: out.stderr.trim().to_string(),
            }),
        }
    }
}

fn read(output: &str, moved: &[(String, String)]) -> Option<Check> {
    let mut parts = output.split('\0');
    let mut next = || parts.next();
    let (work, folder, home) = (next()?, next()?, next()?);
    let mut run = |name: &str| -> Option<Generated> {
        let copy = format!("{work}/{name}");
        Some(Generated {
            services: services(&next()?.replace(&copy, "")),
            said: messages(&next()?.replace(&format!("{copy}{folder}/"), "")),
        })
    };
    let (old, new) = (run("old")?, run("new")?);
    let place = Place {
        folder: folder.to_string(),
        home: home.to_string(),
    };
    Some(Check::compare(place, old, new, moved))
}

/// Whether a character belongs to the same name as the one before.
fn goes_on(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '@' | '\\')
}

/// Whether `text` has this path, and not only a longer one that begins with it.
fn names(text: &str, path: &str) -> bool {
    text.match_indices(path).any(|(at, _)| {
        let rest = &text[at + path.len()..];
        let rest = rest.strip_prefix('/').unwrap_or(rest);
        !text[..at].ends_with(goes_on) && !rest.starts_with(|c| goes_on(c) || c == '/')
    })
}

/// `text` with one path in place of another, also at the beginning of longer
/// ones: `/q/a/x` begins with `/q/a`, but `/q/ab` doesn't.
fn with_path(text: &str, from: &str, to: &str) -> String {
    let mut out = String::new();
    let mut parts = text.split(from);
    out.push_str(parts.next().unwrap_or_default());
    for part in parts {
        out.push_str(if part.starts_with(goes_on) { from } else { to });
        out.push_str(part);
    }
    out
}

/// `---web.service---`, then its text, and so on.
fn services(output: &str) -> BTreeMap<ServiceName, String> {
    let mut out = BTreeMap::new();
    let mut current: Option<&mut String> = None;
    for line in output.lines() {
        let name = line
            .strip_prefix("---")
            .and_then(|l| l.strip_suffix("---"))
            .and_then(ServiceName::parse);
        if let Some(name) = name {
            current = Some(out.entry(name).or_default());
        } else if let Some(text) = current.as_mut() {
            text.push_str(line);
            text.push('\n');
        }
    }
    out
}

/// What the generator says about files, one message each, without the parts
/// that differ from run to run.
fn messages(stderr: &str) -> Vec<String> {
    stderr
        .lines()
        .map(|line| match line.split_once("]: ") {
            Some((name, rest)) if name.starts_with("quadlet-generator[") => rest,
            _ => line,
        })
        .map(str::trim)
        .filter(|m| {
            !m.is_empty()
                && !m.starts_with("Loading source ")
                && !m.starts_with("No files parsed from")
                && *m != "processing encountered some errors"
        })
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_only_what_is_new() {
        let old_out =
            "---a.service---\n[Unit]\nSourcePath=/w/old/q/a.container\n---b.service---\nx\n";
        let old_err = "quadlet-generator[1]: Loading source unit file /w/old/q/a.container\nquadlet-generator[1]: converting \"c.container\": bad in /w/old/q/c.container\n";
        let new_out = "---a.service---\n[Unit]\nSourcePath=/w/new/q/a.container\n";
        let new_err = "quadlet-generator[2]: Loading source drop-in file /w/new/q/a.container.d/x.conf\nquadlet-generator[2]: Warning: a.container specifies x\nquadlet-generator[2]: converting \"c.container\": bad in /w/new/q/c.container\nerror loading \"/w/new/q/b.container\", line 1\nquadlet-generator[2]: processing encountered some errors\n";
        let text = format!("/w\0/q\0/h\0{old_out}\0{old_err}\0{new_out}\0{new_err}\0");
        let service = |n: &str| ServiceName::parse(n).unwrap();
        assert_eq!(
            read(&text, &[]),
            Some(Check {
                errors: vec!["error loading \"b.container\", line 1".into()],
                warnings: vec!["Warning: a.container specifies x".into()],
                lost: vec![service("b.service")],
                // It's only in another place.
                changed: vec![],
                generated: BTreeMap::from([(
                    service("a.service"),
                    "[Unit]\nSourcePath=/q/a.container\n".into()
                )]),
                before: BTreeMap::from([
                    (
                        service("a.service"),
                        "[Unit]\nSourcePath=/q/a.container\n".into()
                    ),
                    (service("b.service"), "x\n".into()),
                ]),
                place: Place {
                    folder: "/q".into(),
                    home: "/h".into(),
                },
            })
        );
        assert_eq!(read("/w\0/q\0/h\0cut", &[]), None);
    }

    #[test]
    fn a_path_that_moves_along_is_no_change() {
        let run = |folder: &str, copy: &str| {
            format!(
                "---a.service---\nExecStart=podman --env-file {copy}/{folder}/a.env -v {copy}/ab:/x\n\0\0"
            )
        };
        let text = format!(
            "/w\0/h/q\0/h\0{}{}",
            run("a", "/w/old/h/q"),
            run("b", "/w/new/h/q")
        );
        let changed = |moved: &[(String, String)]| read(&text, moved).unwrap().changed.len();
        assert_eq!(changed(&[]), 1);
        assert_eq!(changed(&[("a".into(), "b".into())]), 0);
        assert_eq!(changed(&[("a/a.env".into(), "b/a.env".into())]), 0);
        // Something else that leads there isn't changed with it.
        let same = "---a.service---\nExecStart=podman --env-file %h/q/a/a.env\n\0\0";
        let text = format!("/w\0/h/q\0/h\0{same}{same}");
        let changed = read(&text, &[("a".into(), "b".into())]).unwrap().changed;
        assert_eq!(changed.len(), 1);
        assert_eq!(with_path("/q/ab /q/a", "/q/a", "/q/c"), "/q/ab /q/c");
    }

    fn generated(services: &[(&str, &str)]) -> Generated {
        let services = services.iter().map(|(name, text)| {
            let name = ServiceName::parse(&format!("{name}.service")).unwrap();
            (name, text.to_string())
        });
        Generated {
            services: services.collect(),
            said: Vec::new(),
        }
    }

    fn compare(old: &[(&str, &str)], new: &[(&str, &str)]) -> Check {
        let place = Place {
            folder: "/h/.config/containers/systemd".into(),
            home: "/h".into(),
        };
        Check::compare(place, generated(old), generated(new), &[])
    }

    fn strings(services: &[ServiceName]) -> Vec<&str> {
        services.iter().map(ServiceName::base).collect()
    }

    #[test]
    fn another_member_is_no_change_to_a_pod() {
        let pod = "Wants=a.service\nBefore=a.service\nExecStart=pod";
        let more =
            "Wants=a.service\nBefore=a.service\nWants=b.service\nBefore=b.service\nExecStart=pod";
        let member = "BindsTo=p.service";
        let check = compare(
            &[("p", pod), ("a", member)],
            &[("p", more), ("a", member), ("b", member)],
        );
        assert_eq!(strings(&check.changed), [""; 0]);
        let b = ServiceName::parse("b.service").unwrap();
        assert_eq!(check.pod_of(&b).unwrap().as_str(), "p.service");
        // Something else it wants is one.
        let check = compare(&[("p", pod)], &[("p", more)]);
        assert_eq!(strings(&check.changed), ["p"]);
        assert_eq!(check.pod_of(&b), None);
    }

    #[test]
    fn what_podman_shuffles_is_no_change() {
        let text = |comment: &str, labels: &str, exec: &str| {
            format!(
                "{comment}\n[X-Container]\nExec={exec}\n[Service]\nExecStart=podman run {labels} x {exec}\n"
            )
        };
        let old = text("# Web", "--label a=1 --label b=2", "a b");
        let changed = |new: &str| compare(&[("web", &old)], &[("web", new)]).changed.len();
        assert_eq!(changed(&text("", "--label b=2 --label a=1", "a b")), 0);
        assert_eq!(changed(&text("", "--label a=1 --label b=3", "a b")), 1);
        assert_eq!(changed(&text("", "--label a=1 --label b=2", "b a")), 1);
    }

    #[test]
    fn who_names_a_file() {
        let units = [
            (
                "a",
                "ExecStart=podman --env-file /h/.config/containers/systemd/m/a.env x",
            ),
            (
                "b",
                "ExecStart=podman -v %h/.config/containers/systemd/m/conf:/etc/b x",
            ),
            (
                "c",
                "ExecStart=podman -v %E/containers/systemd/m/conf/:/etc/c x",
            ),
            (
                "d",
                "SourcePath=/h/.config/containers/systemd/m/a.env\nWorkingDirectory=/h/.config/containers/systemd/m/conf",
            ),
            (
                "e",
                "ExecStart=podman --env-file=/h/.config/containers/systemd/m/a.env.old",
            ),
            (
                "f",
                "ExecStart=podman -v /h/.config/containers/systemd/m/conf/b.conf:/x x",
            ),
        ];
        let check = compare(&[], &units);
        let naming = |path: &str| {
            let path = format!("/h/.config/containers/systemd/{path}");
            strings(&check.naming(&[path])).join(" ")
        };
        assert_eq!(naming("m/a.env"), "a");
        assert_eq!(naming("m/conf"), "b c");
        assert_eq!(naming("m/conf/b.conf"), "f");
        assert_eq!(naming("m"), "");
    }
}
