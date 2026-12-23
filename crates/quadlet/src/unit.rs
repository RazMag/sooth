//! One quadlet with its name and place.

use crate::{FileName, FolderPath, QuadletFile, ServiceName};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UnitKind {
    Container,
    Volume,
    Network,
    Pod,
    Kube,
    Build,
    Image,
}

impl UnitKind {
    pub const ALL: [Self; 7] = [
        Self::Container,
        Self::Volume,
        Self::Network,
        Self::Pod,
        Self::Kube,
        Self::Build,
        Self::Image,
    ];

    pub fn from_extension(ext: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.extension() == ext)
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Container => "container",
            Self::Volume => "volume",
            Self::Network => "network",
            Self::Pod => "pod",
            Self::Kube => "kube",
            Self::Build => "build",
            Self::Image => "image",
        }
    }

    /// The section the file has to have.
    pub fn section(self) -> &'static str {
        match self {
            Self::Container => "Container",
            Self::Volume => "Volume",
            Self::Network => "Network",
            Self::Pod => "Pod",
            Self::Kube => "Kube",
            Self::Build => "Build",
            Self::Image => "Image",
        }
    }

    /// What podman adds to the file's name to get the service's.
    fn service_suffix(self) -> &'static str {
        match self {
            Self::Container | Self::Kube => "",
            Self::Volume => "-volume",
            Self::Network => "-network",
            Self::Pod => "-pod",
            Self::Build => "-build",
            Self::Image => "-image",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    pub name: FileName,
    pub folder: FolderPath,
    pub file: QuadletFile,
}

impl Unit {
    pub fn kind(&self) -> UnitKind {
        self.name.kind()
    }

    /// A single-valued key in the unit's own section, such as `[Container]`.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.file.get(self.kind().section(), key)
    }

    /// A repeatable key in the unit's own section.
    pub fn get_all(&self, key: &str) -> Vec<&str> {
        self.file.get_all(self.kind().section(), key)
    }

    /// The service podman generates: `ServiceName=`, or else the file's name.
    pub fn service(&self) -> ServiceName {
        match self.get("ServiceName") {
            Some(name) => ServiceName::new(name),
            None => ServiceName::new(&format!(
                "{}{}",
                self.name.stem(),
                self.kind().service_suffix()
            )),
        }
    }

    /// What podman calls the container, pod, volume or network. `None` for
    /// the other kinds, for a template, and for a name only systemd can work
    /// out (`ContainerName=%p`).
    pub fn podman_name(&self) -> Option<String> {
        let key = match self.kind() {
            UnitKind::Container => "ContainerName",
            UnitKind::Pod => "PodName",
            UnitKind::Volume => "VolumeName",
            UnitKind::Network => "NetworkName",
            UnitKind::Kube | UnitKind::Build | UnitKind::Image => return None,
        };
        if let Some(name) = self.get(key) {
            return (!name.contains('%')).then(|| name.to_string());
        }
        if self.name.is_template() {
            return None;
        }
        let service = self.service();
        let base = match self.kind() {
            // Containers are named after the service, the rest after the file.
            UnitKind::Container => service.base(),
            _ => self.name.stem(),
        };
        Some(format!("systemd-{}", base.replacen('@', "_", 1)))
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    pub(crate) fn unit(name: &str, text: &str) -> Unit {
        let file = QuadletFile::parse(text);
        assert_eq!(file.problems(), []);
        Unit {
            name: FileName::parse(name).unwrap(),
            folder: FolderPath::default(),
            file,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::unit;

    #[test]
    fn service_follows_the_file_name() {
        for (file, service) in [
            ("myapp.container", "myapp.service"),
            ("data.volume", "data-volume.service"),
            ("mynet.network", "mynet-network.service"),
            ("mypod.pod", "mypod-pod.service"),
            ("app.kube", "app.service"),
            ("img.build", "img-build.service"),
            ("img.image", "img-image.service"),
            ("foo@.container", "foo@.service"),
            ("foo@bar.container", "foo@bar.service"),
        ] {
            assert_eq!(unit(file, "").service().as_str(), service);
        }
    }

    #[test]
    fn the_file_can_choose_its_service() {
        let u = unit("data.volume", "[Volume]\nServiceName=custom\n");
        assert_eq!(u.service().as_str(), "custom.service");
        assert_eq!(u.podman_name().as_deref(), Some("systemd-data"));
        let u = unit("web.container", "[Container]\nServiceName=custom\n");
        assert_eq!(u.podman_name().as_deref(), Some("systemd-custom"));
    }

    #[test]
    fn podman_names() {
        let name = |file: &str, text: &str| unit(file, text).podman_name();
        assert_eq!(name("a.pod", "").as_deref(), Some("systemd-a"));
        assert_eq!(name("a.pod", "[Pod]\nPodName=b\n").as_deref(), Some("b"));
        assert_eq!(name("f@x.container", "").as_deref(), Some("systemd-f_x"));
        assert_eq!(name("f@.container", ""), None);
        assert_eq!(name("a.container", "[Container]\nContainerName=%p\n"), None);
        assert_eq!(name("a.image", ""), None);
    }
}
