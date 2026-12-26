//! The lossless quadlet file.

use std::fmt;

/// A quadlet file, or a drop-in for one: every byte of the text, split into
/// lines that know what they mean.
///
/// Any text can be parsed. Lines podman can't read are kept and reported by
/// [`problems`](Self::problems), so a broken file can still be shown and fixed.
///
/// Reading follows podman's rules:
///
/// - Section and key names are case-sensitive.
/// - Sections with the same name are one section.
/// - For a key with one value the last line wins.
/// - An empty value (`Volume=`) discards the lines before it.
/// - A line ending in `\` continues on the next line that isn't blank or a
///   comment. Nothing is put between the two.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuadletFile {
    items: Vec<Item>,
}

/// One logical line: a physical line, plus any that continue it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Item {
    /// The exact text, line endings included.
    text: String,
    kind: ItemKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ItemKind {
    Blank,
    Comment,
    Section(String),
    Entry { key: String, value: String },
    Broken(ProblemKind),
}

/// A `Key=Value` line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry<'a> {
    pub section: &'a str,
    pub key: &'a str,
    pub value: &'a str,
    /// The line it starts on, counted from 1.
    pub line: usize,
}

/// A line podman can't read. One of these makes podman ignore every quadlet
/// in the same folder, not just this file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("line {line}: {kind}")]
pub struct Problem {
    /// Counted from 1.
    pub line: usize,
    pub kind: ProblemKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ProblemKind {
    #[error("expected Key=Value, [Section] or a comment")]
    Unreadable,
    #[error("a key needs a [Section] above it")]
    BeforeSection,
    #[error("this is not a valid section name")]
    BadSection,
    /// Only in an env file.
    #[error("a variable needs a name before the =")]
    NoName,
}

/// Why an edit was refused. The file is unchanged.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    #[error("the file has to be fixed first: {0}")]
    Broken(Problem),
    #[error("{key}= can't hold the value {value:?}")]
    BadValue { key: String, value: String },
}

impl QuadletFile {
    pub fn parse(text: &str) -> Self {
        let mut items = Vec::new();
        let mut in_section = false;
        let mut lines = text.split_inclusive('\n');
        while let Some(first) = lines.next() {
            let mut text = first.to_string();
            let mut rest = first.trim();
            let kind = if rest.is_empty() {
                ItemKind::Blank
            } else if is_comment(rest) {
                ItemKind::Comment
            } else {
                let mut logical = String::new();
                while let Some(head) = rest.strip_suffix('\\') {
                    logical.push_str(head);
                    rest = "";
                    for line in lines.by_ref() {
                        text.push_str(line);
                        let line = line.trim();
                        if !line.is_empty() && !is_comment(line) {
                            rest = line;
                            break;
                        }
                    }
                }
                logical.push_str(rest);
                classify(&logical, in_section)
            };
            in_section |= matches!(kind, ItemKind::Section(_));
            items.push(Item { text, kind });
        }
        Self { items }
    }

    /// Every line podman can't read, in order.
    pub fn problems(&self) -> Vec<Problem> {
        self.walk()
            .filter_map(|(line, _, item)| match item.kind {
                ItemKind::Broken(kind) => Some(Problem { line, kind }),
                _ => None,
            })
            .collect()
    }

    /// Every `Key=Value` line as written, including those a later line
    /// overrides.
    pub fn entries(&self) -> impl Iterator<Item = Entry<'_>> {
        self.walk()
            .filter_map(|(line, section, item)| match &item.kind {
                ItemKind::Entry { key, value } => Some(Entry {
                    section,
                    key,
                    value,
                    line,
                }),
                _ => None,
            })
    }

    pub fn has_section(&self, section: &str) -> bool {
        self.items.iter().any(|i| i.opens(section))
    }

    /// The value of a key that has only one, such as `Image=`.
    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.entries()
            .filter(|e| e.section == section && e.key == key)
            .last()
            .map(|e| e.value)
            .filter(|v| !v.is_empty())
    }

    /// The values of a key that can be repeated, such as `Volume=`.
    pub fn get_all(&self, section: &str, key: &str) -> Vec<&str> {
        let mut out = Vec::new();
        for e in self.entries() {
            if e.section != section || e.key != key {
                continue;
            }
            if e.value.is_empty() {
                out.clear();
            } else {
                out.push(e.value);
            }
        }
        out
    }

    /// Gives a key that has only one value this one: on the line that counts
    /// now, or else on a new line at the end of the section.
    pub fn set(&mut self, section: &str, key: &str, value: &str) -> Result<(), EditError> {
        self.check()?;
        match self.positions(section, key).last() {
            Some(&at) => self.rewrite(at, value),
            None => self.insert(section, key, value),
        }
    }

    /// Adds a value to a key that can be repeated, unless it is there already.
    pub fn add(&mut self, section: &str, key: &str, value: &str) -> Result<(), EditError> {
        self.check()?;
        if self.get_all(section, key).contains(&value) {
            return Ok(());
        }
        self.insert(section, key, value)
    }

    /// Changes one value of a key that can be repeated. False if `old` isn't
    /// there.
    pub fn replace(
        &mut self,
        section: &str,
        key: &str,
        old: &str,
        new: &str,
    ) -> Result<bool, EditError> {
        self.check()?;
        let found = self
            .positions(section, key)
            .into_iter()
            .rfind(|&i| self.items[i].value() == Some(old));
        match found {
            Some(at) => self.rewrite(at, new).map(|()| true),
            None => Ok(false),
        }
    }

    /// Removes every line of a key.
    pub fn remove(&mut self, section: &str, key: &str) -> Result<(), EditError> {
        self.check()?;
        self.remove_where(section, key, |_| true);
        Ok(())
    }

    /// Removes one value of a key that can be repeated, wherever it's written.
    pub fn remove_value(&mut self, section: &str, key: &str, value: &str) -> Result<(), EditError> {
        self.check()?;
        self.remove_where(section, key, |v| v == value);
        Ok(())
    }

    /// Removes `word` from the space-separated lists in a key such as
    /// `WantedBy=`, along with any line that leaves empty: an empty value
    /// would discard the lines above it.
    pub(crate) fn remove_word(
        &mut self,
        section: &str,
        key: &str,
        word: &str,
    ) -> Result<(), EditError> {
        self.check()?;
        for at in self.positions(section, key).into_iter().rev() {
            let words: Vec<&str> = self.items[at]
                .value()
                .unwrap_or_default()
                .split_whitespace()
                .collect();
            if !words.contains(&word) {
                continue;
            }
            let rest: Vec<&str> = words.into_iter().filter(|w| *w != word).collect();
            if rest.is_empty() {
                self.items.remove(at);
            } else {
                let rest = rest.join(" ");
                self.rewrite(at, &rest)?;
            }
        }
        Ok(())
    }

    /// Removes the headers of a section with nothing in it, and the blank
    /// lines that set it apart. A comment counts as something.
    pub(crate) fn remove_section_if_empty(&mut self, section: &str) {
        while let Some(at) = self.items.iter().position(|i| i.opens(section)) {
            let end = self.section_end(at);
            if self.items[at + 1..end]
                .iter()
                .any(|i| i.kind != ItemKind::Blank)
            {
                return;
            }
            self.items.drain(at..end);
            if at == self.items.len() {
                while self.items.last().is_some_and(|i| i.kind == ItemKind::Blank) {
                    self.items.pop();
                }
            }
        }
    }

    pub(crate) fn append(&mut self, other: &Self) {
        self.items.extend(other.items.iter().cloned());
    }

    /// Each item with the line it starts on and the section it is in. A
    /// header is in its own section.
    fn walk(&self) -> impl Iterator<Item = (usize, &str, &Item)> {
        let mut next_line = 1;
        let mut section = "";
        self.items.iter().map(move |item| {
            let line = next_line;
            next_line += item.text.matches('\n').count();
            if let ItemKind::Section(name) = &item.kind {
                section = name;
            }
            (line, section, item)
        })
    }

    fn check(&self) -> Result<(), EditError> {
        match self.problems().into_iter().next() {
            Some(p) => Err(EditError::Broken(p)),
            None => Ok(()),
        }
    }

    /// Where `key` is set in `section`.
    fn positions(&self, section: &str, key: &str) -> Vec<usize> {
        self.walk()
            .enumerate()
            .filter(|(_, (_, s, item))| {
                *s == section && matches!(&item.kind, ItemKind::Entry { key: k, .. } if k == key)
            })
            .map(|(i, _)| i)
            .collect()
    }

    fn remove_where(&mut self, section: &str, key: &str, matches: impl Fn(&str) -> bool) {
        for at in self.positions(section, key).into_iter().rev() {
            if self.items[at].value().is_some_and(&matches) {
                self.items.remove(at);
            }
        }
    }

    /// One past the last item of the section whose header is at `header`.
    fn section_end(&self, header: usize) -> usize {
        self.items[header + 1..]
            .iter()
            .position(|i| matches!(i.kind, ItemKind::Section(_)))
            .map_or(self.items.len(), |n| header + 1 + n)
    }

    /// Changes the value on one line, keeping its indentation, the spaces
    /// around `=` and its line ending. A continued line becomes a single one.
    fn rewrite(&mut self, at: usize, value: &str) -> Result<(), EditError> {
        let item = &self.items[at];
        let ItemKind::Entry { key, value: now } = &item.kind else {
            return Ok(());
        };
        if now == value && !item.is_open() {
            return Ok(());
        }
        let first = item.text.lines().next().unwrap_or_default();
        let before = match first.split_once('=') {
            Some((k, v)) => {
                let spaces = v.len() - v.trim_start().len();
                &first[..k.len() + 1 + spaces]
            }
            // The key itself is continued onto the next line.
            None => &format!("{key}="),
        };
        let last = item.text.split_inclusive('\n').next_back().unwrap_or("");
        let after = &last[last.trim_end().len()..];
        self.items[at] = Item::entry(before, key, value, after)?;
        Ok(())
    }

    /// Adds a line at the end of `section`, creating the section if needed.
    fn insert(&mut self, section: &str, key: &str, value: &str) -> Result<(), EditError> {
        // Built first, so that a refused value leaves the file alone.
        let entry = Item::entry(&format!("{key}="), key, value, "")?;
        // The last section of that name, so that no later `Key=` discards it.
        let Some(header) = self.items.iter().rposition(|i| i.opens(section)) else {
            self.close_last()?;
            let blank = self.items.last().is_none_or(|i| i.kind == ItemKind::Blank);
            if !blank {
                self.insert_line(self.items.len(), Item::new("", ItemKind::Blank));
            }
            let header = Item::new(
                &format!("[{section}]"),
                ItemKind::Section(section.to_string()),
            );
            self.insert_line(self.items.len(), header);
            self.insert_line(self.items.len(), entry);
            return Ok(());
        };
        let end = self.section_end(header);
        let mut at = self.items[header..end]
            .iter()
            .rposition(|i| matches!(i.kind, ItemKind::Entry { .. }))
            .map_or(header + 1, |n| header + n + 1);
        // Stay below comments that follow the last key, unless they lead
        // straight into the next section and so are about that.
        let comments = self.items[at..end]
            .iter()
            .take_while(|i| i.kind == ItemKind::Comment)
            .count();
        if at + comments < end || end == self.items.len() {
            at += comments;
        }
        if at == self.items.len() {
            self.close_last()?;
        }
        self.insert_line(at, entry);
        Ok(())
    }

    /// Removes a `\` that ends the file: it would swallow a line added below.
    fn close_last(&mut self) -> Result<(), EditError> {
        let Some(last) = self.items.last_mut().filter(|i| i.is_open()) else {
            return Ok(());
        };
        if let ItemKind::Section(name) = &last.kind {
            last.text = format!("[{name}]");
            return Ok(());
        }
        let value = last.value().unwrap_or_default().trim_end().to_string();
        self.rewrite(self.items.len() - 1, &value)
    }

    /// Inserts an item that has no line ending yet. A file without one at the
    /// end stays that way.
    fn insert_line(&mut self, at: usize, mut item: Item) {
        let eol = self.line_ending();
        match at.checked_sub(1).map(|i| &mut self.items[i]) {
            Some(previous) if !previous.text.ends_with('\n') => previous.text.push_str(eol),
            _ => item.text.push_str(eol),
        }
        self.items.insert(at, item);
    }

    fn line_ending(&self) -> &'static str {
        let first = self.items.iter().find(|i| i.text.contains('\n'));
        match first {
            Some(i) if i.text.contains("\r\n") => "\r\n",
            _ => "\n",
        }
    }
}

impl fmt::Display for QuadletFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.items.iter().try_for_each(|i| f.write_str(&i.text))
    }
}

impl Item {
    fn new(text: &str, kind: ItemKind) -> Self {
        Self {
            text: text.to_string(),
            kind,
        }
    }

    /// `before` + `value` + `after`, provided that reads back as `key=value`.
    /// That refuses anything the format can't hold: a line break, spaces at
    /// the ends, a `\` at the end.
    fn entry(before: &str, key: &str, value: &str, after: &str) -> Result<Self, EditError> {
        let item = Self {
            text: format!("{before}{value}{after}"),
            kind: ItemKind::Entry {
                key: key.to_string(),
                value: value.to_string(),
            },
        };
        let read = QuadletFile::parse(&format!("[S]\n{}", item.text));
        let same = matches!(&read.items[..], [_, only] if *only == item);
        if !same || item.is_open() || value.contains(|c: char| c.is_control() && c != '\t') {
            return Err(EditError::BadValue {
                key: key.to_string(),
                value: value.to_string(),
            });
        }
        Ok(item)
    }

    fn value(&self) -> Option<&str> {
        match &self.kind {
            ItemKind::Entry { value, .. } => Some(value),
            _ => None,
        }
    }

    fn opens(&self, section: &str) -> bool {
        matches!(&self.kind, ItemKind::Section(name) if name == section)
    }

    /// Whether it ends in a `\` with nothing after it. Only possible at the
    /// end of the file.
    fn is_open(&self) -> bool {
        matches!(self.kind, ItemKind::Entry { .. } | ItemKind::Section(_))
            && self
                .text
                .lines()
                .map(str::trim)
                .rfind(|l| !l.is_empty() && !is_comment(l))
                .is_some_and(|l| l.ends_with('\\'))
    }
}

fn is_comment(line: &str) -> bool {
    line.starts_with(['#', ';'])
}

fn classify(line: &str, in_section: bool) -> ItemKind {
    if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']'))
        && !name.contains(']')
    {
        return if name.is_empty() || name.contains(|c: char| c == '[' || c.is_control()) {
            ItemKind::Broken(ProblemKind::BadSection)
        } else {
            ItemKind::Section(name.to_string())
        };
    }
    match line.split_once('=') {
        Some(("", _)) => ItemKind::Broken(ProblemKind::Unreadable),
        Some(_) if !in_section => ItemKind::Broken(ProblemKind::BeforeSection),
        Some((key, value)) => ItemKind::Entry {
            key: key.trim_end().to_string(),
            value: value.trim_start().to_string(),
        },
        None => ItemKind::Broken(ProblemKind::Unreadable),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edited(text: &str, edit: impl FnOnce(&mut QuadletFile) -> Result<(), EditError>) -> String {
        let mut file = QuadletFile::parse(text);
        edit(&mut file).unwrap();
        file.to_string()
    }

    #[test]
    fn reads_sections_and_repeated_keys() {
        let file = QuadletFile::parse(
            "# c\n; c\n\n[Unit]\nDescription=demo\n\n[Container]\nImage=alpine\nVolume=/a:/a\nVolume=/b:/b\n",
        );
        assert_eq!(file.get("Unit", "Description"), Some("demo"));
        assert_eq!(file.get_all("Container", "Volume"), ["/a:/a", "/b:/b"]);
        assert_eq!(file.get("Container", "Description"), None);
        assert!(file.has_section("Unit") && !file.has_section("Install"));
        let last = file.entries().last().unwrap();
        assert_eq!((last.section, last.line), ("Container", 10));
    }

    #[test]
    fn last_line_wins_and_an_empty_one_resets() {
        let file = QuadletFile::parse(
            "[Container]\nImage=first\nImage=last\nVolume=/a:/a\nVolume=\nVolume=/b:/b\nPod=x.pod\nPod=\n",
        );
        assert_eq!(file.get("Container", "Image"), Some("last"));
        assert_eq!(file.get_all("Container", "Volume"), ["/b:/b"]);
        assert_eq!(file.get("Container", "Pod"), None);
    }

    #[test]
    fn repeated_sections_are_one() {
        let file = QuadletFile::parse(
            "[Container]\nImage=x\nVolume=/a:/a\n[Service]\nRestart=no\n[Container]\nVolume=/b:/b\n",
        );
        assert_eq!(file.get_all("Container", "Volume"), ["/a:/a", "/b:/b"]);
    }

    #[test]
    fn problems_name_the_line_and_keep_the_text() {
        let text = "Early=1\n[Container]\nImage=x\njunk \\\n  more\n=v\n[]\n[Service] # c\n";
        let file = QuadletFile::parse(text);
        let problems: Vec<_> = file.problems().iter().map(|p| (p.line, p.kind)).collect();
        assert_eq!(
            problems,
            [
                (1, ProblemKind::BeforeSection),
                (4, ProblemKind::Unreadable),
                (6, ProblemKind::Unreadable),
                (7, ProblemKind::BadSection),
                (8, ProblemKind::Unreadable),
            ]
        );
        assert_eq!(file.to_string(), text);
        assert_eq!(file.get("Container", "Image"), Some("x"));
    }

    #[test]
    fn a_broken_file_is_not_edited() {
        let mut file = QuadletFile::parse("[Container]\njunk\n");
        assert!(matches!(
            file.set("Container", "Image", "x"),
            Err(EditError::Broken(Problem { line: 2, .. }))
        ));
    }

    #[test]
    fn values_the_format_cannot_hold_are_refused() {
        let text = "[Container]\nImage=x\n";
        let mut file = QuadletFile::parse(text);
        for bad in ["a\nExec=rm", "a\r", " a", "a ", "a\\", "a\0"] {
            assert!(file.set("Container", "Image", bad).is_err(), "{bad:?}");
            assert!(file.add("Container", "Volume", bad).is_err(), "{bad:?}");
            assert!(file.add("New", "Key", bad).is_err(), "{bad:?}");
        }
        assert!(file.add("Container", "Bad\nKey", "v").is_err());
        assert!(file.add("Container", "#Key", "v").is_err());
        assert_eq!(file.to_string(), text);
    }

    #[test]
    fn set_changes_only_the_line_that_counts() {
        assert_eq!(
            edited(
                "[Container]\nImage=old\n# c\n  Image = now  \nPod=a.pod\n",
                |f| f.set("Container", "Image", "new")
            ),
            "[Container]\nImage=old\n# c\n  Image = new  \nPod=a.pod\n"
        );
    }

    #[test]
    fn set_joins_a_continued_line() {
        assert_eq!(
            edited("[Container]\nExec=a \\\n  # why\n  b\nImage=x\n", |f| f
                .set("Container", "Exec", "c")),
            "[Container]\nExec=c\nImage=x\n"
        );
        assert_eq!(
            edited("[Container]\nEx\\\nec=a\n", |f| f.set(
                "Container",
                "Exec",
                "c"
            )),
            "[Container]\nExec=c\n"
        );
    }

    #[test]
    fn crlf_files_stay_crlf() {
        assert_eq!(
            edited("[Container]\r\nImage=x\r\n", |f| {
                f.set("Container", "Image", "y")?;
                f.add("Container", "Volume", "/a:/a")?;
                f.add("Install", "WantedBy", "default.target")
            }),
            "[Container]\r\nImage=y\r\nVolume=/a:/a\r\n\r\n[Install]\r\nWantedBy=default.target\r\n"
        );
    }

    #[test]
    fn new_lines_leave_the_next_sections_comment_alone() {
        assert_eq!(
            edited(
                "[Container]\nImage=x\n# about the service\n[Service]\n",
                |f| f.add("Container", "Volume", "/a:/a")
            ),
            "[Container]\nImage=x\nVolume=/a:/a\n# about the service\n[Service]\n"
        );
        assert_eq!(
            edited("[Container]\nImage=x\n# Volume=/old\n\n[Service]\n", |f| f
                .add("Container", "Volume", "/a:/a")),
            "[Container]\nImage=x\n# Volume=/old\nVolume=/a:/a\n\n[Service]\n"
        );
    }

    #[test]
    fn add_lands_after_a_reset_in_a_later_section() {
        let text = "[Container]\nVolume=/a:/a\n[Service]\n[Container]\nVolume=\n";
        let mut file = QuadletFile::parse(text);
        file.add("Container", "Volume", "/a:/a").unwrap();
        assert_eq!(file.get_all("Container", "Volume"), ["/a:/a"]);
    }

    #[test]
    fn a_trailing_backslash_does_not_swallow_a_new_line() {
        for end in ["", "\n", "\n# c\n\n"] {
            let mut file = QuadletFile::parse(&format!("[Container]\nImage=x\nExec=a \\{end}"));
            file.add("Container", "Volume", "/a:/a").unwrap();
            let again = QuadletFile::parse(&file.to_string());
            assert_eq!(again.get("Container", "Exec"), Some("a"), "{file}");
            assert_eq!(again.get_all("Container", "Volume"), ["/a:/a"], "{file}");
        }
        let add = |f: &mut QuadletFile| f.add("Container", "Volume", "/a:/a");
        assert_eq!(edited("[Container]\\", add), "[Container]\nVolume=/a:/a");
    }

    #[test]
    fn replace_and_remove_pick_one_value() {
        let text = "[Container]\nVolume=/a:/a\nVolume=/b:/b\n";
        assert_eq!(
            edited(text, |f| {
                assert!(f.replace("Container", "Volume", "/a:/a", "/c:/c")?);
                assert!(!f.replace("Container", "Volume", "/x:/x", "/y:/y")?);
                f.remove_value("Container", "Volume", "/b:/b")
            }),
            "[Container]\nVolume=/c:/c\n"
        );
        assert_eq!(
            edited(text, |f| f.remove("Container", "Volume")),
            "[Container]\n"
        );
    }
}
