//! `~/.config/environment.d`: the variables a user's systemd gives to all of its
//! services. Sooth writes one file there, and only reads the others.

/// The one sooth writes. Another one that comes later wins over it.
pub const FILE: &str = "50-sooth.conf";

const HEADER: &str = "\
# Written by sooth. Systemd gives these variables to all services of this user,
# and quadlets can use them as ${NAME}.
";

/// The names a file sets.
pub(crate) fn names(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter_map(name)
}

fn name(line: &str) -> Option<&str> {
    let (name, _) = line.split_once('=')?;
    let name = name.trim();
    quadlet::refs::is_variable_name(name).then_some(name)
}

/// The text with the variable set to exactly this value, which can't have line
/// breaks. The other lines stay as they are.
pub(crate) fn with(text: &str, variable: &str, value: &str) -> String {
    let line = format!("{variable}={}\n", quote(value));
    if text.trim().is_empty() {
        return format!("{HEADER}{line}");
    }
    let mut line = Some(line);
    let mut new = String::with_capacity(text.len() + value.len());
    for old in text.lines() {
        if name(old) != Some(variable) {
            new.push_str(old);
            new.push('\n');
        } else if let Some(line) = line.take() {
            new.push_str(&line);
        }
    }
    new + &line.unwrap_or_default()
}

pub(crate) fn without(text: &str, variable: &str) -> String {
    let left = text.lines().filter(|line| name(line) != Some(variable));
    left.flat_map(|line| [line, "\n"]).collect()
}

/// The way systemd reads it back as it was: it takes quotes off first, and then
/// puts in variables, where `$$` is a plain `$`.
fn quote(value: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_-./:,@%+=".contains(c);
    if value.chars().all(plain) {
        return value.to_string();
    }
    let mut quoted = String::from("\"");
    for c in value.chars() {
        match c {
            '\\' | '"' | '`' => quoted.extend(['\\', c]),
            '$' => quoted.push_str("$$"),
            c => quoted.push(c),
        }
    }
    quoted + "\""
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_its_line_changes() {
        let first = with("", "TAG", "1.2");
        assert_eq!(first, format!("{HEADER}TAG=1.2\n"));
        let old = "# mine\nA=1\n\n TAG = x\nB=2\nTAG=y";
        assert_eq!(with(old, "TAG", "z"), "# mine\nA=1\n\nTAG=z\nB=2\n");
        assert_eq!(with(old, "C", "3"), format!("{old}\nC=3\n"));
        assert_eq!(without(old, "TAG"), "# mine\nA=1\n\nB=2\n");
        assert_eq!(names(old).collect::<Vec<_>>(), ["A", "TAG", "B", "TAG"]);
        assert_eq!(names("# A=1\n;B=2\nno\n1C=2\n").count(), 0);
    }

    #[test]
    fn values_that_need_quotes() {
        assert_eq!(quote("/srv/a-b:1,x"), "/srv/a-b:1,x");
        assert_eq!(quote(""), "");
        assert_eq!(quote("a b"), "\"a b\"");
        assert_eq!(quote(r#"$HOME "x" \ `"#), r#""$$HOME \"x\" \\ \`""#);
    }
}
