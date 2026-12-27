//! Changing the list of machines in `config.toml`. The rest of the file, with
//! its comments and the keys only v1 knows, stays as it is.

use std::io::{ErrorKind, Write};
use std::path::Path;

use anyhow::{Context, bail, ensure};
use toml_edit::{DocumentMut, ImDocument, InlineTable, Item, TableLike, Value};

use crate::{MachineConfig, MachineId};

const KEY: &str = "machines";

/// The text with one more machine.
pub(crate) fn with(text: &str, machine: &MachineConfig) -> anyhow::Result<String> {
    let mut document: DocumentMut = text.parse()?;
    let fields = [
        ("name", Value::from(machine.name.as_str())),
        ("ssh", Value::from(machine.ssh.as_str())),
    ];
    match document.get_mut(KEY) {
        // Added to the text itself: a comment at its end would otherwise come
        // after the new table, and with it a setting someone has switched off.
        None | Some(Item::ArrayOfTables(_)) => {
            let end = match text {
                "" => "",
                _ if text.ends_with('\n') => "\n",
                _ => "\n\n",
            };
            let fields = fields.map(|(key, value)| format!("{key} = {value}\n"));
            Ok(format!("{text}{end}[[{KEY}]]\n{}", fields.concat()))
        }
        // `machines = [{ name = "nas", ssh = "nas" }]`
        Some(Item::Value(Value::Array(all))) => {
            all.push(InlineTable::from_iter(fields));
            Ok(document.to_string())
        }
        _ => bail!("{KEY} isn't a list"),
    }
}

/// The text without this machine. It doesn't have to be in there.
pub(crate) fn without(text: &str, name: &MachineId) -> anyhow::Result<String> {
    let is_it = |found: Option<&str>| found == Some(name.as_str());
    let mut document: DocumentMut = text.parse()?;
    if let Some(Item::Value(Value::Array(all))) = document.get_mut(KEY) {
        all.retain(|value| {
            let table = value.as_inline_table();
            !is_it(table.and_then(|t| t.get("name")).and_then(Value::as_str))
        });
        return Ok(document.to_string());
    }
    let document = ImDocument::parse(text)?;
    let all = document.get(KEY).and_then(Item::as_array_of_tables);
    let table = all.and_then(|all| {
        let mut tables = all.iter();
        tables.find(|table| is_it(table.get("name").and_then(Item::as_str)))
    });
    let Some(table) = table else {
        return Ok(text.to_string());
    };
    // From its header to the end of its last value, wherever that is.
    let values = table.iter().filter_map(|(_, value)| value.span());
    let end = values.chain(table.span()).map(|span| span.end).max();
    let (Some(span), Some(end)) = (table.span(), end) else {
        bail!("can't find where {name} is");
    };
    let end = text[end..].find('\n').map_or(text.len(), |at| end + at + 1);
    // And the blank line that `with` has put before it.
    let before = &text[..span.start];
    let before = match before.strip_suffix('\n') {
        Some(shorter) if shorter.ends_with('\n') => shorter,
        _ => before,
    };
    Ok(format!("{before}{}", &text[end..]))
}

/// The text with this folder for a machine's backups, or without any.
pub(crate) fn with_backups(
    text: &str,
    id: &MachineId,
    folder: Option<&str>,
) -> anyhow::Result<String> {
    let mut document: DocumentMut = text.parse()?;
    let is_it = |name: Option<&str>| name == Some(id.as_str());
    let (table, key): (&mut dyn TableLike, _) = if *id == MachineId::local() {
        (document.as_table_mut(), "backup_dir")
    } else {
        let table = match document.get_mut(KEY) {
            Some(Item::ArrayOfTables(all)) => all
                .iter_mut()
                .find(|table| is_it(table.get("name").and_then(Item::as_str)))
                .map(|table| table as &mut dyn TableLike),
            Some(Item::Value(Value::Array(all))) => all
                .iter_mut()
                .filter_map(Value::as_inline_table_mut)
                .find(|table| is_it(table.get("name").and_then(Value::as_str)))
                .map(|table| table as &mut dyn TableLike),
            _ => None,
        };
        (
            table.with_context(|| format!("it has no machine called {id}"))?,
            "backups",
        )
    };
    match folder {
        // What is behind the old one, such as a note, stays.
        Some(folder) => match table.get_mut(key).and_then(Item::as_value_mut) {
            Some(old) => {
                let decor = old.decor().clone();
                *old = Value::from(folder);
                *old.decor_mut() = decor;
            }
            None => {
                table.insert(key, Item::Value(Value::from(folder)));
            }
        },
        None => {
            table.remove(key);
        }
    }
    Ok(document.to_string())
}

/// What it says, or nothing if there is no file: all of it can also come from
/// variables.
pub(crate) fn read(path: &Path) -> anyhow::Result<String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e).with_context(|| format!("can't read {}", path.display())),
    }
}

/// All or nothing: whoever reads it meanwhile gets the old text or the new one.
pub(crate) fn write(path: &Path, text: &str) -> anyhow::Result<()> {
    let write = || {
        // It may be a link into a folder of someone's dotfiles.
        let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let folder = path.parent().context("it has no folder")?;
        ensure!(path.file_name().is_some(), "it has no name");
        std::fs::create_dir_all(folder)?;
        // Only its owner can read it, which is right for a new one: there will
        // be a password in it.
        let mut new = tempfile::NamedTempFile::new_in(folder)?;
        if let Ok(old) = path.metadata() {
            new.as_file().set_permissions(old.permissions())?;
        }
        new.write_all(text.as_bytes())?;
        new.as_file().sync_all()?;
        new.persist(&path)?;
        anyhow::Ok(())
    };
    write().with_context(|| format!("can't write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    fn machine(name: &str, ssh: &str) -> MachineConfig {
        MachineConfig {
            name: MachineId::try_from(name.to_string()).unwrap(),
            ssh: ssh.to_string(),
            backups: None,
        }
    }

    const OLD: &str =
        "# Mine.\nbind_addr = \"127.0.0.1:8420\" # only here\n\n[image_tags]\nenabled = true\n";

    #[test]
    fn a_folder_for_backups() {
        let id = |name: &str| MachineId::try_from(name.to_string()).unwrap();
        let local = with_backups(OLD, &id("local"), Some("/mnt/a")).unwrap();
        assert_eq!(
            local,
            OLD.replace("here\n", "here\nbackup_dir = \"/mnt/a\"\n")
        );
        assert_eq!(with_backups(&local, &id("local"), None).unwrap(), OLD);

        let nas = with(OLD, &machine("nas", "me@nas")).unwrap();
        let two = with(&nas, &machine("box", "box")).unwrap();
        let set = with_backups(&two, &id("nas"), Some("/b")).unwrap();
        let line = "ssh = \"me@nas\"\n";
        assert_eq!(set, two.replace(line, &format!("{line}backups = \"/b\"\n")));
        let noted = set.replace("\"/b\"", "\"/b\" # the big disk");
        let other = with_backups(&noted, &id("nas"), Some("/c")).unwrap();
        assert_eq!(other, noted.replace("/b", "/c"));
        assert_eq!(
            without(&other, &id("box")).unwrap(),
            other.replace("\n[[machines]]\nname = \"box\"\nssh = \"box\"\n", "")
        );
        assert_eq!(with_backups(&set, &id("nas"), None).unwrap(), two);
        assert!(with_backups(&two, &id("gone"), Some("/b")).is_err());

        let inline = "machines = [{ name = \"nas\", ssh = \"nas\" }]\n";
        assert_eq!(
            with_backups(inline, &id("nas"), Some("/b")).unwrap(),
            "machines = [{ name = \"nas\", ssh = \"nas\" , backups = \"/b\" }]\n"
        );
    }

    #[test]
    fn the_rest_of_the_file_stays() {
        let nas = with(OLD, &machine("nas", "me@nas")).unwrap();
        assert_eq!(
            nas,
            format!("{OLD}\n[[machines]]\nname = \"nas\"\nssh = \"me@nas\"\n")
        );
        let both = with(&nas, &machine("pi", "pi")).unwrap();
        assert!(both.starts_with(&nas), "{both}");
        let pi = MachineId::try_from("pi".to_string()).unwrap();
        assert_eq!(without(&both, &pi).unwrap(), nas);
        let id = MachineId::try_from("nas".to_string()).unwrap();
        assert_eq!(without(&nas, &id).unwrap(), OLD);
        // It isn't there any more.
        assert_eq!(without(OLD, &id).unwrap(), OLD);
        // The other one can go first, too.
        assert_eq!(
            without(&both, &id).unwrap(),
            format!("{OLD}\n[[machines]]\nname = \"pi\"\nssh = \"pi\"\n")
        );
    }

    #[test]
    fn a_comment_keeps_its_place() {
        let id = MachineId::try_from("nas".to_string()).unwrap();
        for old in ["a = 1\n# b = 2\n", "a = 1\n# b = 2", ""] {
            let new = with(old, &machine("nas", "nas")).unwrap();
            assert!(new.starts_with(old), "{new}");
            let left = without(&new, &id).unwrap();
            assert_eq!(left.trim_end(), old.trim_end());
        }
        let around = "# The big one.\n[[machines]] # here\nssh = 'nas'\nname = 'nas' # yes\n\n# Others.\n[x]\ny = 1\n";
        assert_eq!(
            without(around, &id).unwrap(),
            "# The big one.\n\n# Others.\n[x]\ny = 1\n"
        );
        // Quotes and the like are written so that they're read back the same.
        let odd = with("", &machine("nas", "a\\b@nas")).unwrap();
        let read: DocumentMut = odd.parse().unwrap();
        assert_eq!(read["machines"][0]["ssh"].as_str(), Some("a\\b@nas"));
    }

    #[test]
    fn a_list_on_one_line_stays_one() {
        let old = "machines = [{ name = \"nas\", ssh = \"nas\" }] # all\n";
        let both = with(old, &machine("pi", "pi")).unwrap();
        assert_eq!(
            both,
            "machines = [{ name = \"nas\", ssh = \"nas\" }, { name = \"pi\", ssh = \"pi\" }] # all\n"
        );
        let nas = MachineId::try_from("nas".to_string()).unwrap();
        let left = without(&both, &nas).unwrap();
        assert!(left.contains("pi") && !left.contains("nas"), "{left}");
        assert!(with("machines = 1\n", &machine("pi", "pi")).is_err());
        assert!(with("machines = [", &machine("pi", "pi")).is_err());
    }

    #[test]
    fn writing_keeps_a_link_and_who_may_read_it() {
        let folder = tempfile::tempdir().unwrap();
        let (real, link) = (folder.path().join("real"), folder.path().join("a/link"));
        let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o777;
        write(&real, "a").unwrap();
        assert_eq!(mode(&real), 0o600);
        std::fs::set_permissions(&real, PermissionsExt::from_mode(0o640)).unwrap();
        std::fs::create_dir(folder.path().join("a")).unwrap();
        symlink(&real, &link).unwrap();
        write(&link, "b").unwrap();
        assert!(link.is_symlink());
        assert_eq!((read(&real).unwrap().as_str(), mode(&real)), ("b", 0o640));

        write(&folder.path().join("new/config.toml"), "c").unwrap();
        assert_eq!(read(&folder.path().join("none")).unwrap(), "");
        let error = write(Path::new(""), "x").unwrap_err();
        assert!(format!("{error:#}").contains("can't write"));
    }
}
