//! The env files of containers. They aren't in the snapshot: they can hold
//! passwords, and nothing but the container reads them.

use quadlet::FolderPath;

use crate::files::{FilePath, Files};
use crate::{Error, Result};

/// Larger ones aren't for editing by hand.
const LARGEST: usize = 256 * 1024;

/// Where an `EnvironmentFile=` leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvFile {
    /// `None` if it's outside the quadlet folder. Sooth keeps to that one.
    pub path: Option<FilePath>,
    /// The full path on that machine. As it's written if only systemd can say
    /// what it means.
    pub place: String,
    pub content: Content,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// The container can't start then.
    Missing,
    Text(String),
    /// Not a file, not text, too large, not readable, or outside the quadlet
    /// folder and so not read.
    Other,
}

/// `file`, as a container in `folder` names it, if that is certain without
/// asking the machine.
pub fn beside(folder: &FolderPath, file: &str) -> Option<FilePath> {
    if file.starts_with('/') || file.contains('%') {
        return None;
    }
    let mut path = Vec::new();
    for part in folder.as_str().split('/').chain(file.split('/')) {
        match part {
            "" | "." => (),
            // Not where it seems, if the folder is a link.
            ".." => return None,
            part => path.push(part),
        }
    }
    FilePath::parse(&path.join("/"))
}

impl Files {
    /// Looks for env files, each written as in a container in that folder.
    /// The answers are in the same order.
    pub async fn env_files(&self, all: &[(FolderPath, String)]) -> Result<Vec<EnvFile>> {
        // Each comes with what `beside` says, a prefix, and the rest of it.
        let script = r#"
real=$(readlink -f -- "$q") || real=$q
while [ $# -gt 0 ]; do
  case $3 in
    home) t=$HOME/$4 ;;
    full) t=$4 ;;
    *) t=$(cd -P -- "$q/$2" 2>/dev/null && pwd)/$4 ;;
  esac
  t=$(readlink -m -- "$t") c=$1
  shift 4
  if [ -z "$c" ]; then case $t in "$real"/*) c=${t#"$real"/} ;; esac; fi
  printf '%s\0%s\0' "$c" "$t"
  f=$q/$c
  if [ -z "$c" ]; then printf 'other\0\0'
  elif [ -f "$f" ] && [ -r "$f" ] && [ "$(wc -c < "$f")" -le "$largest" ] \
    && [ "$(tr -d '\0' < "$f" | wc -c)" = "$(wc -c < "$f")" ]; then
    printf 'text\0'; cat -- "$f"; printf '\0'
  elif [ -e "$f" ] || [ -L "$f" ]; then printf 'other\0\0'
  else printf 'missing\0\0'
  fi
done
"#;
        let mut cmd = self.script(
            "reading the env files",
            &format!("largest={LARGEST}\n{script}"),
        );
        let mut asked = false;
        let known: Vec<_> = all.iter().map(|(_, file)| locate(file)).collect();
        for ((folder, file), known) in all.iter().zip(&known) {
            let Some((prefix, rest)) = known else {
                continue;
            };
            asked = true;
            let path = beside(folder, file);
            cmd = cmd
                .arg(path.as_ref().map_or("", FilePath::as_str))
                .arg(folder.as_str())
                .arg(*prefix)
                .arg(rest);
        }
        let out = match asked {
            true => self.transport().run(cmd).await?.stdout,
            false => Vec::new(),
        };
        let mut parts = out.split(|b| *b == 0);
        let mut next = || {
            let part = parts.next().ok_or_else(|| Error::Unexpected {
                what: "the list of env files".to_string(),
                detail: "it's cut off".to_string(),
            })?;
            Ok::<_, Error>(part.to_vec())
        };
        let mut found = Vec::with_capacity(all.len());
        for ((_, file), known) in all.iter().zip(known) {
            if known.is_none() {
                found.push(EnvFile {
                    path: None,
                    place: file.clone(),
                    content: Content::Other,
                });
                continue;
            }
            let path = FilePath::parse(&String::from_utf8_lossy(&next()?));
            let place = String::from_utf8_lossy(&next()?).into_owned();
            let (what, text) = (next()?, next()?);
            let content = match (what.as_slice(), String::from_utf8(text)) {
                (b"text", Ok(text)) => Content::Text(text),
                (b"missing", _) => Content::Missing,
                _ => Content::Other,
            };
            found.push(EnvFile {
                path,
                place,
                content,
            });
        }
        Ok(found)
    }
}

/// `%h` is the home folder and `%%` a plain `%`. What else systemd would put in
/// can only be known by running it.
fn locate(file: &str) -> Option<(&'static str, String)> {
    let (prefix, rest) = match file.strip_prefix("%h/") {
        Some(rest) => ("home", rest),
        None if file.starts_with('/') => ("full", file),
        None => ("beside", file),
    };
    let certain = !rest.replace("%%", "").contains('%');
    certain.then(|| (prefix, rest.replace("%%", "%")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beside_the_quadlet() {
        let of = |folder: &str, file: &str| {
            let folder = FolderPath::parse(folder).unwrap();
            beside(&folder, file).map(|p| p.to_string())
        };
        assert_eq!(of("", "./web.env").as_deref(), Some("web.env"));
        assert_eq!(of("a/b", "web.env").as_deref(), Some("a/b/web.env"));
        assert_eq!(of("a", "./env//web.env").as_deref(), Some("a/env/web.env"));
        for file in ["../web.env", "/x/web.env", "%h/web.env", ".", ""] {
            assert_eq!(of("", file), None, "{file:?}");
        }
    }

    #[test]
    fn what_only_systemd_knows() {
        let of = |file: &str| locate(file).map(|(prefix, rest)| format!("{prefix} {rest}"));
        assert_eq!(of("%h/a.env").as_deref(), Some("home a.env"));
        assert_eq!(of("/x/100%%.env").as_deref(), Some("full /x/100%.env"));
        assert_eq!(of("a%i.env"), None);
        assert_eq!(of("%t/a.env"), None);
    }
}
