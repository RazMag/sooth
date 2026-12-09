use super::QuadletError;
use super::model::Section;

/// Parses a quadlet/systemd-unit-style INI file into ordered sections,
/// preserving duplicate keys. Comments (`#`/`;`) and blank lines are dropped
/// from the structural model -- the original text is kept separately
/// (`QuadletUnit::raw`) as the basis for any rewrite, so this parser only has
/// to answer "what keys/values does this file declare", never "reproduce
/// this file byte for byte".
///
/// A line ending in `\` continues on the next one, as in systemd: see
/// [`logical_lines`].
pub fn parse(text: &str) -> Result<Vec<Section>, QuadletError> {
    let mut sections: Vec<Section> = Vec::new();
    let mut current: Option<Section> = None;

    for (lineno, line) in logical_lines(text) {
        let line = line.as_str();
        if let Some(header) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            if let Some(section) = current.take() {
                sections.push(section);
            }
            current = Some(Section {
                name: header.trim().to_string(),
                entries: Vec::new(),
            });
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(QuadletError::Validation(format!(
                "line {}: expected `Key=Value` or `[Section]`, found: {line}",
                lineno + 1
            )));
        };
        let Some(section) = current.as_mut() else {
            return Err(QuadletError::Validation(format!(
                "line {}: key `{key}` appears before any `[Section]` header",
                lineno + 1
            )));
        };
        section
            .entries
            .push((key.trim().to_string(), value.trim().to_string()));
    }
    if let Some(section) = current.take() {
        sections.push(section);
    }
    Ok(sections)
}

/// The file's non-blank, non-comment lines, trimmed, each with the 0-based
/// number of the physical line it starts on, after joining continuations the
/// way systemd (and podman's quadlet generator) do: a line ending in `\`
/// carries on in the next one, the backslash becoming a single space.
/// Comment lines inside a continuation are skipped without ending it; a blank
/// line, or the end of the file, ends it.
fn logical_lines(text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut pending: Option<(usize, String)> = None;

    for (lineno, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        let is_comment = line.starts_with('#') || line.starts_with(';');
        let (piece, continues) = match line.strip_suffix('\\') {
            Some(head) => (head.trim_end(), true),
            None => (line, false),
        };
        match pending.as_mut() {
            Some(_) if is_comment => {}
            Some(_) if line.is_empty() => out.extend(pending.take()),
            Some((_, joined)) => {
                if !piece.is_empty() {
                    if !joined.is_empty() {
                        joined.push(' ');
                    }
                    joined.push_str(piece);
                }
                if !continues {
                    out.extend(pending.take());
                }
            }
            None if line.is_empty() || is_comment => {}
            None if continues => pending = Some((lineno, piece.to_string())),
            None => out.push((lineno, line.to_string())),
        }
    }
    out.extend(pending);
    // A continuation of nothing but backslashes joins to an empty line.
    out.retain(|(_, line)| !line.is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sections_and_preserves_duplicates() {
        let text = "\
[Unit]
Description=demo

[Container]
Image=docker.io/library/alpine
Volume=/a:/a
Volume=/b:/b
Environment=FOO=bar
";
        let sections = parse(text).unwrap();
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].name, "Unit");
        assert_eq!(sections[1].name, "Container");
        let volumes: Vec<_> = sections[1]
            .entries
            .iter()
            .filter(|(k, _)| k == "Volume")
            .map(|(_, v)| v.as_str())
            .collect();
        assert_eq!(volumes, vec!["/a:/a", "/b:/b"]);
    }

    #[test]
    fn ignores_comments_and_blank_lines() {
        let text = "\
# a comment
; another comment

[Container]
Image=alpine
";
        let sections = parse(text).unwrap();
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].get("Image"), Some("alpine"));
    }

    #[test]
    fn rejects_key_before_any_section() {
        let text = "Image=alpine\n[Container]\n";
        assert!(parse(text).is_err());
    }

    #[test]
    fn rejects_malformed_line() {
        let text = "[Container]\nnot-a-key-value-line\n";
        assert!(parse(text).is_err());
    }

    #[test]
    fn joins_backslash_continuations() {
        // The shape that hid a real container from the dashboard.
        let text = "\
[Container]
Image=ghcr.io/kozea/radicale:3.9.3
Exec=--hosts 0.0.0.0:5232 \\
     --auth-type htpasswd \\
     --auth-htpasswd-filename /etc/radicale/users \\
     --auth-htpasswd-encryption bcrypt
HealthCmd=curl -fsS http://127.0.0.1:5232/
";
        let sections = parse(text).unwrap();
        let container = &sections[0];
        assert_eq!(
            container.get("Exec"),
            Some(
                "--hosts 0.0.0.0:5232 --auth-type htpasswd \
                 --auth-htpasswd-filename /etc/radicale/users \
                 --auth-htpasswd-encryption bcrypt"
            )
        );
        assert_eq!(
            container.get("HealthCmd"),
            Some("curl -fsS http://127.0.0.1:5232/")
        );
        assert_eq!(container.entries.len(), 3);
    }

    #[test]
    fn comments_inside_a_continuation_are_skipped() {
        let text = "[Container]\nExec=a \\\n# why b\n; and c\n  b \\\n  c\nImage=x\n";
        let sections = parse(text).unwrap();
        assert_eq!(sections[0].get("Exec"), Some("a b c"));
        assert_eq!(sections[0].get("Image"), Some("x"));
    }

    #[test]
    fn a_blank_line_or_the_end_of_file_ends_a_continuation() {
        let text = "[Container]\nExec=a \\\n\nImage=x\nPodmanArgs=--b \\";
        let sections = parse(text).unwrap();
        assert_eq!(sections[0].get("Exec"), Some("a"));
        assert_eq!(sections[0].get("Image"), Some("x"));
        assert_eq!(sections[0].get("PodmanArgs"), Some("--b"));
    }

    #[test]
    fn a_continued_line_keeps_its_starting_line_number_in_errors() {
        let text = "[Container]\nImage=x\nnot-a-key \\\n  still-not\n";
        let err = parse(text).unwrap_err().to_string();
        assert!(err.contains("line 3"), "{err}");
        assert!(err.contains("not-a-key still-not"), "{err}");
    }

    #[test]
    fn crlf_continuations_join_too() {
        let text = "[Container]\r\nExec=a \\\r\n  b\r\n";
        assert_eq!(parse(text).unwrap()[0].get("Exec"), Some("a b"));
    }
}
