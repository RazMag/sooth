//! Env files: `NAME=value` lines for `EnvironmentFile=`.

use crate::{EditError, Problem, ProblemKind, QuadletFile, Unit, UnitKind};

const KEY: &str = "EnvironmentFile";
const SECTION: &str = "Container";

/// The lines podman can't read. The container doesn't start with one of them.
///
/// Podman takes everything else as it is: quotes and `\` are part of a value,
/// spaces around `=` too, and only `#` begins a comment.
pub fn problems(text: &str) -> Vec<Problem> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim_start().starts_with('=') {
            out.push(Problem {
                line: i + 1,
                kind: ProblemKind::NoName,
            });
        }
    }
    out
}

/// The env files a container is given, as they are written there. Those that
/// don't begin with a `/` or a `%` are relative to the container's folder.
pub fn files(unit: &Unit) -> Vec<String> {
    if unit.kind() != UnitKind::Container {
        return Vec::new();
    }
    let mut out = Vec::new();
    for file in unit.get_all(KEY).into_iter().flat_map(words) {
        if !out.contains(&file) {
            out.push(file);
        }
    }
    out
}

impl QuadletFile {
    /// `file` as podman should understand it, such as `./web.env`.
    pub fn add_env_file(&mut self, file: &str) -> Result<(), EditError> {
        let file = file.replace('%', "%%");
        match file.contains(char::is_whitespace) {
            true => self.add(SECTION, KEY, &format!("\"{file}\"")),
            false => self.add(SECTION, KEY, &file),
        }
    }

    /// False if this file doesn't name it, or only in a line with others that
    /// can't be taken apart.
    pub fn remove_env_file(&mut self, file: &str) -> Result<bool, EditError> {
        let before = self.clone();
        let lines: Vec<String> = self
            .get_all(SECTION, KEY)
            .into_iter()
            .map(str::to_string)
            .collect();
        for line in lines {
            let words = words(&line);
            if words.iter().all(|w| w == file) {
                self.remove_value(SECTION, KEY, &line)?;
            } else if words.iter().any(|w| w == file) && line.split_whitespace().eq(&words) {
                let rest: Vec<_> = words.into_iter().filter(|w| w != file).collect();
                self.replace(SECTION, KEY, &line, &rest.join(" "))?;
            }
        }
        Ok(*self != before)
    }
}

/// Splits as systemd does: at spaces, unless they are quoted.
fn words(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match (c, quote) {
            ('\\', _) => word.get_or_insert_default().extend(chars.next()),
            (c, Some(q)) if c == q => quote = None,
            ('"' | '\'', None) => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (c, None) if c.is_whitespace() => out.extend(word.take()),
            (c, _) => word.get_or_insert_default().push(c),
        }
    }
    out.extend(word);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unit::testing::unit;

    #[test]
    fn only_a_missing_name_is_wrong() {
        let good = "A=1\n# = c\n\n  B= 2 \nexport C=\"x y\"\nJUST_A_NAME\nD=1\\\n; x\n";
        assert_eq!(problems(good), []);
        let lines: Vec<_> = problems("=x\nA=1\n  =\n").iter().map(|p| p.line).collect();
        assert_eq!(lines, [1, 3]);
    }

    #[test]
    fn files_of_a_container() {
        let text = "[Container]\nEnvironmentFile=lost.env\nEnvironmentFile=\n\
                    EnvironmentFile=./a.env  b.env\nEnvironmentFile=\"with space.env\"\n\
                    EnvironmentFile=%h/c.env\nEnvironmentFile=b.env\n";
        assert_eq!(
            files(&unit("web.container", text)),
            ["./a.env", "b.env", "with space.env", "%h/c.env"]
        );
        assert!(files(&unit("web.pod", text)).is_empty());
    }

    #[test]
    fn adding_one() {
        let mut quadlet = QuadletFile::parse("[Container]\nImage=x\n");
        quadlet.add_env_file("./web.env").unwrap();
        quadlet.add_env_file("./100% x.env").unwrap();
        let files = files(&unit("web.container", &quadlet.to_string()));
        assert_eq!(files, ["./web.env", "./100%% x.env"]);
    }

    #[test]
    fn removing_one() {
        let removed = |text: &str, file: &str| {
            let mut quadlet = QuadletFile::parse(text);
            let found = quadlet.remove_env_file(file).unwrap();
            found.then(|| quadlet.to_string())
        };
        let text = "[Container]\nImage=x\nEnvironmentFile=a.env\n";
        let without = "[Container]\nImage=x\n";
        assert_eq!(removed(text, "a.env").as_deref(), Some(without));
        assert_eq!(removed(text, "b.env"), None);
        let quoted = "[Container]\nImage=x\nEnvironmentFile=\"a b.env\"\n";
        assert_eq!(removed(quoted, "a b.env").as_deref(), Some(without));
        let two = "[Container]\nEnvironmentFile=a.env b.env\n";
        assert_eq!(
            removed(two, "a.env").as_deref(),
            Some("[Container]\nEnvironmentFile=b.env\n")
        );
        assert_eq!(
            removed("[Container]\nEnvironmentFile='a.env' b.env\n", "a.env"),
            None
        );
    }
}
