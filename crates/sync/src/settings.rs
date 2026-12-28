//! What to bring up to date, from the environment of the container.

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use quadlet::FolderPath;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotSet {
    #[error("{0} isn't set")]
    Missing(&'static str),
    #[error("{name} can't be {value:?}: {why}")]
    Invalid {
        name: &'static str,
        value: String,
        why: &'static str,
    },
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub remote: String,
    pub branch: String,
    /// The folder in the repository. The whole of it if it's empty.
    pub path: FolderPath,
    /// The folder in the quadlet folder that shows it.
    pub folder: FolderPath,
    /// The quadlet folder. This and `state` have the same path in the container
    /// as on the machine, because links and services name them.
    pub quadlets: PathBuf,
    /// Where the checkout is, and what has to be remembered.
    pub state: PathBuf,
    /// Where podman puts the secrets.
    pub secrets: PathBuf,
}

impl Settings {
    pub fn from_env() -> Result<Self, NotSet> {
        Self::from_variables(|name| env::var(name).ok())
    }

    pub(crate) fn from_variables(get: impl Fn(&str) -> Option<String>) -> Result<Self, NotSet> {
        let get = |name| get(name).filter(|value: &String| !value.is_empty());
        let need = |name| get(name).ok_or(NotSet::Missing(name));
        let folder_named = |name, value: &str| {
            let value = value.trim_end_matches('/');
            FolderPath::parse(if value == "." { "" } else { value }).map_err(|_| NotSet::Invalid {
                name,
                value: value.to_string(),
                why: "it has to be a folder inside",
            })
        };
        let full_path = |name| {
            let value = need(name)?;
            match value.starts_with('/') {
                true => Ok(PathBuf::from(value)),
                false => Err(NotSet::Invalid {
                    name,
                    value,
                    why: "it has to be a full path",
                }),
            }
        };
        let not_an_option = |name| {
            let value = need(name)?;
            match value.starts_with('-') || value.contains(char::is_control) {
                false => Ok(value),
                true => Err(NotSet::Invalid {
                    name,
                    value,
                    why: "git would take it for something else",
                }),
            }
        };
        let folder = need("SYNC_FOLDER")?;
        let folder = match FolderPath::new(&folder) {
            Ok(folder) if !folder.is_root() => folder,
            _ => {
                return Err(NotSet::Invalid {
                    name: "SYNC_FOLDER",
                    value: folder,
                    why: "it has to be the name of a folder for quadlets",
                });
            }
        };
        Ok(Self {
            remote: not_an_option("SYNC_REMOTE")?,
            branch: not_an_option("SYNC_BRANCH")?,
            path: folder_named("SYNC_PATH", &get("SYNC_PATH").unwrap_or_default())?,
            folder,
            quadlets: full_path("SYNC_QUADLETS")?,
            state: full_path("SYNC_STATE")?,
            secrets: get("SYNC_SECRETS").map_or("/run/secrets".into(), PathBuf::from),
        })
    }

    /// Everything about this folder, and nothing about others.
    pub(crate) fn own_state(&self) -> PathBuf {
        self.state.join(self.folder.as_str())
    }

    /// The folder's full path in the quadlet folder.
    pub(crate) fn shown_at(&self) -> PathBuf {
        self.quadlets.join(self.folder.as_str())
    }

    /// The key for `ssh`, if there is one.
    pub(crate) fn key(&self) -> Option<PathBuf> {
        Some(self.secrets.join("git-key")).filter(|path| path.exists())
    }

    /// The password or token for `https`, if there is one.
    pub(crate) fn token(&self) -> Option<PathBuf> {
        Some(self.secrets.join("git-token")).filter(|path| path.exists())
    }

    /// Answers git's question for the user name or the password. The token goes
    /// from its file to git this way without being in an argument or variable.
    pub fn answer(question: &str) -> ExitCode {
        if question.starts_with("Username") {
            // Services that take a token don't look at the name, but want one.
            println!("sooth");
            return ExitCode::SUCCESS;
        }
        let token = env::var_os("SOOTH_SYNC_ASKED").map(std::fs::read_to_string);
        match token {
            Some(Ok(token)) => {
                println!("{}", token.trim());
                ExitCode::SUCCESS
            }
            _ => ExitCode::FAILURE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(changes: &[(&str, &str)]) -> Result<Settings, NotSet> {
        let usual = [
            ("SYNC_REMOTE", "git@example.com:me/homelab.git"),
            ("SYNC_BRANCH", "main"),
            ("SYNC_FOLDER", "media"),
            ("SYNC_QUADLETS", "/home/me/.config/containers/systemd"),
            ("SYNC_STATE", "/home/me/.local/state/sooth-sync"),
        ];
        Settings::from_variables(|name| {
            let all = changes.iter().chain(&usual);
            let mut values = all.filter(|(n, _)| *n == name).map(|(_, v)| v.to_string());
            values.next()
        })
    }

    #[test]
    fn reads_the_variables() {
        let settings = with(&[("SYNC_PATH", "machines/nas/media/")]).unwrap();
        assert_eq!(settings.path.as_str(), "machines/nas/media");
        assert_eq!(settings.secrets, PathBuf::from("/run/secrets"));
        assert!(with(&[]).unwrap().path.is_root());
        assert!(with(&[("SYNC_PATH", ".")]).unwrap().path.is_root());
    }

    #[test]
    fn refuses_what_leads_elsewhere() {
        for (name, value) in [
            ("SYNC_PATH", "../other"),
            ("SYNC_PATH", "/etc"),
            ("SYNC_FOLDER", ".."),
            ("SYNC_FOLDER", "media.d"),
            ("SYNC_REMOTE", "--upload-pack=x"),
            ("SYNC_BRANCH", "-f"),
            ("SYNC_STATE", "state"),
        ] {
            let error = with(&[(name, value)]).unwrap_err();
            assert!(matches!(error, NotSet::Invalid { .. }), "{name}={value}");
        }
        let missing = with(&[("SYNC_REMOTE", "")]).unwrap_err();
        assert_eq!(missing.to_string(), "SYNC_REMOTE isn't set");
    }
}
