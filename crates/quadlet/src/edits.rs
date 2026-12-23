//! Edits that take more than setting one key.

use crate::{EditError, QuadletFile};

const LOGIN: &str = "default.target";

/// What `podman auto-update` does with a container.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoUpdate {
    /// Pull when the registry has a new build of the tag.
    Registry,
    /// Only use a new build that is already on the machine.
    Local,
}

impl AutoUpdate {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Registry => "registry",
            Self::Local => "local",
        }
    }

    /// `None` is off, which is also what `disabled` means.
    fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            // `image` is podman's older name for it.
            "registry" | "image" => Some(Self::Registry),
            "local" => Some(Self::Local),
            _ => None,
        }
    }
}

impl QuadletFile {
    /// The policy in `[Container] AutoUpdate=`.
    pub fn auto_update(&self) -> Option<AutoUpdate> {
        self.get("Container", "AutoUpdate")
            .and_then(AutoUpdate::parse)
    }

    pub fn set_auto_update(&mut self, policy: Option<AutoUpdate>) -> Result<(), EditError> {
        match policy {
            Some(p) => self.set("Container", "AutoUpdate", p.as_str()),
            None => self.remove("Container", "AutoUpdate"),
        }
    }

    /// Whether the file asks to be started at boot. systemd has the final
    /// word: ask it for the unit's `WantedBy`.
    pub fn starts_at_boot(&self) -> bool {
        ["WantedBy", "RequiredBy"].iter().any(|key| {
            self.get_all("Install", key)
                .iter()
                .any(|v| v.split_whitespace().any(|target| target == LOGIN))
        })
    }

    /// Adds or removes `default.target`, which a user's systemd starts at boot
    /// when linger is on. Other targets are left alone. Generated units can't
    /// be enabled through systemd itself; podman reads `[Install]` instead.
    pub fn set_starts_at_boot(&mut self, on: bool) -> Result<(), EditError> {
        if on {
            return if self.starts_at_boot() {
                Ok(())
            } else {
                self.add("Install", "WantedBy", LOGIN)
            };
        }
        if self.starts_at_boot() {
            self.remove_word("Install", "WantedBy", LOGIN)?;
            self.remove_word("Install", "RequiredBy", LOGIN)?;
            self.remove_section_if_empty("Install");
        }
        Ok(())
    }
}
