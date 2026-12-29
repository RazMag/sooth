//! What a sync asks of the machine it's for.

use std::collections::BTreeMap;

use host::check::Check;
use host::files::{FilePath, Files};
use host::systemd::{Action, Outcome, Systemd, UnitState};
use host::{Result, Transport};
use quadlet::ServiceName;

use crate::settings::Settings;

#[allow(async_fn_in_trait)]
pub trait Machine {
    /// What podman says to these changes of the quadlet folder.
    async fn check(&self, changes: &[(FilePath, Option<String>)]) -> Result<Check>;
    async fn missing_images(&self, images: &[String]) -> Result<Vec<String>>;
    async fn pull(&self, image: &str) -> Result<()>;
    async fn variables(&self) -> Result<BTreeMap<String, String>>;
    async fn states(&self, services: &[ServiceName]) -> Result<BTreeMap<ServiceName, UnitState>>;
    async fn starts_at_boot(&self, service: &ServiceName) -> Result<bool>;
    async fn act(&self, service: &ServiceName, action: Action) -> Result<Outcome>;
    async fn reload(&self) -> Result<()>;
}

/// The one this program runs on, in a container.
#[derive(Debug)]
pub struct ThisMachine {
    systemd: Systemd,
    outside: Transport,
    files: Files,
}

impl ThisMachine {
    pub async fn connect(settings: &Settings) -> Result<Self> {
        let outside = Transport::outside(settings.own_state().join("run")).await?;
        Ok(Self {
            systemd: Systemd::connect(&outside).await?,
            files: Files::at(outside.clone(), &settings.quadlets.to_string_lossy()),
            outside,
        })
    }
}

impl Machine for ThisMachine {
    async fn check(&self, changes: &[(FilePath, Option<String>)]) -> Result<Check> {
        self.files.check(changes).await
    }

    async fn missing_images(&self, images: &[String]) -> Result<Vec<String>> {
        self.outside.missing_images(images).await
    }

    async fn pull(&self, image: &str) -> Result<()> {
        self.outside.pull(image).await.map(|_| ())
    }

    async fn variables(&self) -> Result<BTreeMap<String, String>> {
        self.systemd.environment().await
    }

    async fn states(&self, services: &[ServiceName]) -> Result<BTreeMap<ServiceName, UnitState>> {
        self.systemd.states(services).await
    }

    async fn starts_at_boot(&self, service: &ServiceName) -> Result<bool> {
        Ok(self.systemd.details(service).await?.starts_at_boot)
    }

    async fn act(&self, service: &ServiceName, action: Action) -> Result<Outcome> {
        self.systemd.act(service, action).await
    }

    async fn reload(&self) -> Result<()> {
        self.systemd.reload().await
    }
}
