//! A machine reached over its agent's API (see [`super::api`]): HTTPS with
//! mutual TLS, this hub presenting its own link certificate and accepting
//! only the agent certificate it pinned at pairing (`link::verify`).
//!
//! [`probe`] and [`pair`] are the two calls made before a machine is linked:
//! the first learns the agent's fingerprint for the person to confirm, the
//! second sends the pairing code over a connection pinned to it.

use std::sync::Arc;
use std::time::Duration;

use reqwest::{Method, StatusCode, Url};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::api::{
    ApiErrorBody, GroupChoice, Hello, HostVarApplied, HostVarValue, KeyChoice, NewUnit, NextKey,
    PREFIX, PairRequest, Paired, RegistryChoice, RegistryCredentials, SecretRestarts, SecretValue,
    UnitContents, UnitEnv, UpdateDone,
};
use super::{Action, Facts, UnitRecord};
use crate::error::AppError;
use crate::events::MachineChange;
use crate::journal::LogLine;
use crate::link::verify::PinnedServer;
use crate::link::{Fingerprint, Identity};
use crate::quadlet::{QuadletError, UnitKind};
use crate::systemd::UnitStatus;

#[derive(Clone)]
pub struct RemoteMachine {
    agent: Agent,
}

/// An HTTPS client for one agent address.
#[derive(Clone)]
struct Agent {
    base: Url,
    http: reqwest::Client,
}

/// `https://host:port` with nothing odd in it. Plain `http` is refused: the
/// pinning lives in TLS.
fn parse_base(base: &str) -> Result<Url, AppError> {
    let bad = |why: &str| AppError::Remote(format!("bad machine address '{base}': {why}"));
    let url = Url::parse(base.trim()).map_err(|e| bad(&e.to_string()))?;
    if url.scheme() != "https" {
        return Err(bad("it must start with https://"));
    }
    if url.cannot_be_a_base() || url.host_str().is_none() {
        return Err(bad("it needs a host"));
    }
    Ok(url)
}

impl Agent {
    fn new(base: &str, identity: &Identity, server: Arc<PinnedServer>) -> Result<Self, AppError> {
        let base = parse_base(base)?;
        let tls = identity
            .client_config(server)
            .map_err(|e| AppError::Remote(format!("couldn't set up TLS: {e}")))?;
        let http = reqwest::Client::builder()
            .tls_backend_preconfigured(tls)
            .connect_timeout(Duration::from_secs(5))
            // A stop can take as long as the container's stop timeout.
            .timeout(Duration::from_secs(120))
            .build()
            .map_err(|e| AppError::Remote(format!("couldn't set up the HTTP client: {e}")))?;
        Ok(Self { base, http })
    }

    /// `PREFIX` + `segments`, each one percent-encoded as a single segment.
    fn url(&self, segments: &[&str]) -> Url {
        let mut url = self.base.clone();
        if let Ok(mut path) = url.path_segments_mut() {
            path.pop_if_empty();
            path.extend(PREFIX.trim_start_matches('/').split('/'));
            path.extend(segments);
        }
        url
    }

    async fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        url: Url,
        body: Option<&impl Serialize>,
        subject: &str,
    ) -> Result<T, AppError> {
        let mut req = self.http.request(method, url);
        if let Some(body) = body {
            req = req.json(body);
        }
        let res = req.send().await.map_err(|e| {
            AppError::Remote(format!("couldn't reach {}: {}", self.base, error_chain(&e)))
        })?;
        let status = res.status();
        if status.is_success() {
            if status == StatusCode::NO_CONTENT {
                return serde_json::from_str("null")
                    .map_err(|e| AppError::Remote(format!("unexpected empty answer: {e}")));
            }
            return res
                .json()
                .await
                .map_err(|e| AppError::Remote(format!("unreadable answer from the agent: {e}")));
        }
        let message = res
            .json::<ApiErrorBody>()
            .await
            .map(|b| b.error)
            .unwrap_or_else(|_| status.to_string());
        Err(match status {
            StatusCode::NOT_FOUND => AppError::NotFound(subject.to_string()),
            StatusCode::UNPROCESSABLE_ENTITY => QuadletError::Validation(message).into(),
            _ => AppError::Remote(message),
        })
    }
}

/// What [`RemoteMachine::watch`] hands its caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Watched {
    /// The stream is open: the agent answered and is pinned.
    Open,
    Change(MachineChange),
}

/// How long the event stream may stay silent: the agent sends a keep-alive
/// every `EVENTS_KEEP_ALIVE`, so three missed means the link is gone.
pub const WATCH_IDLE: Duration = Duration::from_secs(45);

/// Splits complete Server-Sent Events off the front of `buf` and returns
/// each one's data (its `data:` lines joined). Comments, other fields and
/// events without data are dropped.
fn take_events(buf: &mut Vec<u8>) -> Vec<String> {
    let mut out = Vec::new();
    while let Some(end) = buf.windows(2).position(|w| w == b"\n\n") {
        let block: Vec<u8> = buf.drain(..end + 2).collect();
        let text = String::from_utf8_lossy(&block);
        let data: Vec<&str> = text
            .lines()
            .filter_map(|l| l.strip_prefix("data:"))
            .map(|d| d.strip_prefix(' ').unwrap_or(d))
            .collect();
        if !data.is_empty() {
            out.push(data.join("\n"));
        }
    }
    out
}

/// The innermost cause too: reqwest's own message for a refused handshake
/// is just "error sending request".
fn error_chain(e: &dyn std::error::Error) -> String {
    let mut out = e.to_string();
    let mut source = e.source();
    while let Some(s) = source {
        out.push_str(": ");
        out.push_str(&s.to_string());
        source = s.source();
    }
    out
}

/// Connects to a machine being added without knowing its key yet, and
/// returns the key's fingerprint (for the person to compare with the one the
/// agent printed) and what the agent says about itself.
pub async fn probe(base: &str, identity: &Identity) -> Result<(Fingerprint, Hello), AppError> {
    let server = PinnedServer::learning(&crate::link::provider());
    let agent = Agent::new(base, identity, server.clone())?;
    let hello: Hello = agent
        .call(Method::GET, agent.url(&["hello"]), None::<&()>, "hello")
        .await?;
    let fingerprint = server
        .seen()
        .ok_or_else(|| AppError::Remote("the machine showed no certificate".into()))?;
    Ok((fingerprint, hello))
}

/// Pairs with the agent at `base`, whose key must be `pin`, using the code
/// the agent printed. On success the agent has pinned this hub's key.
pub async fn pair(
    base: &str,
    identity: &Identity,
    pin: Fingerprint,
    code: &str,
    hub_name: &str,
) -> Result<Paired, AppError> {
    let server = PinnedServer::pinned(pin, &crate::link::provider());
    let agent = Agent::new(base, identity, server)?;
    let body = PairRequest {
        code: code.to_string(),
        hub_name: hub_name.to_string(),
    };
    agent
        .call(Method::POST, agent.url(&["pair"]), Some(&body), "pair")
        .await
}

impl RemoteMachine {
    /// A linked machine: the agent at `base`, whose key must be `pin`.
    pub fn new(base: &str, identity: &Identity, pin: Fingerprint) -> Result<Self, AppError> {
        Self::accepting(base, identity, vec![pin])
    }

    /// A linked machine whose key may be any of `pins` (two while its key is
    /// being rotated).
    pub fn accepting(
        base: &str,
        identity: &Identity,
        pins: Vec<Fingerprint>,
    ) -> Result<Self, AppError> {
        let server = PinnedServer::pinned_any(pins, &crate::link::provider());
        Ok(Self {
            agent: Agent::new(base, identity, server)?,
        })
    }

    /// Has the agent make its next key (see `link::rotate`).
    pub async fn next_key(&self) -> Result<NextKey, AppError> {
        self.agent
            .call(Method::POST, self.agent.url(&["key"]), None::<&()>, "key")
            .await
    }

    /// Has the agent install the latest sooth release and restart into it.
    /// An agent too old to have the call says so as `AppError::NotFound`.
    pub async fn update(&self) -> Result<UpdateDone, AppError> {
        self.agent
            .call(
                Method::POST,
                self.agent.url(&["update"]),
                None::<&()>,
                "update",
            )
            .await
    }

    /// Changes the agent's self-update mode.
    pub async fn set_update_mode(
        &self,
        mode: crate::selfupdate::UpdateMode,
    ) -> Result<crate::selfupdate::UpdatePolicy, AppError> {
        self.agent
            .call(
                Method::PUT,
                self.agent.url(&["update"]),
                Some(&crate::machine::api::UpdateModeChoice { mode }),
                "update",
            )
            .await
    }

    /// Tells the agent to switch to the key `fingerprint`.
    pub async fn commit_key(&self, fingerprint: Fingerprint) -> Result<(), AppError> {
        self.agent
            .call(
                Method::POST,
                self.agent.url(&["key", "commit"]),
                Some(&KeyChoice { fingerprint }),
                "key",
            )
            .await
    }

    /// Follows the agent's event stream, handing each change to `on`, until
    /// the stream ends (`Ok`) or fails. `on` gets [`Watched::Open`] first,
    /// once the agent has answered.
    pub async fn watch(&self, mut on: impl FnMut(Watched)) -> Result<(), AppError> {
        let lost = |e: &dyn std::error::Error| {
            AppError::Remote(format!("lost {}: {}", self.agent.base, error_chain(e)))
        };
        let mut res = self
            .agent
            .http
            .get(self.agent.url(&["events"]))
            // The stream is meant to stay open; silence is caught below.
            .timeout(Duration::from_secs(24 * 60 * 60))
            .send()
            .await
            .map_err(|e| {
                AppError::Remote(format!(
                    "couldn't reach {}: {}",
                    self.agent.base,
                    error_chain(&e)
                ))
            })?;
        if !res.status().is_success() {
            let status = res.status();
            let message = res
                .json::<ApiErrorBody>()
                .await
                .map(|b| b.error)
                .unwrap_or_else(|_| status.to_string());
            return Err(AppError::Remote(message));
        }
        on(Watched::Open);
        let mut buf = Vec::new();
        loop {
            let chunk = match tokio::time::timeout(WATCH_IDLE, res.chunk()).await {
                Ok(Ok(Some(chunk))) => chunk,
                Ok(Ok(None)) => return Ok(()),
                Ok(Err(e)) => return Err(lost(&e)),
                Err(_) => {
                    return Err(AppError::Remote(format!(
                        "{} went quiet for {} seconds",
                        self.agent.base,
                        WATCH_IDLE.as_secs()
                    )));
                }
            };
            buf.extend_from_slice(&chunk);
            for data in take_events(&mut buf) {
                match serde_json::from_str(&data) {
                    Ok(change) => on(Watched::Change(change)),
                    // A newer agent's kind of change: skip it.
                    Err(e) => tracing::debug!(error = %e, "skipped an unknown agent event"),
                }
            }
        }
    }

    async fn get<T: DeserializeOwned>(&self, url: Url, subject: &str) -> Result<T, AppError> {
        self.agent
            .call(Method::GET, url, None::<&()>, subject)
            .await
    }

    pub async fn facts(&self) -> Result<Facts, AppError> {
        self.get(self.agent.url(&["info"]), "info").await
    }

    pub async fn records(&self, kinds: &[UnitKind]) -> Result<Vec<UnitRecord>, AppError> {
        let mut url = self.agent.url(&["units"]);
        let kinds: Vec<&str> = kinds.iter().map(|k| k.extension()).collect();
        url.query_pairs_mut().append_pair("kinds", &kinds.join(","));
        self.get(url, "units").await
    }

    pub async fn status(&self, file_name: &str) -> Result<UnitStatus, AppError> {
        let url = self.agent.url(&["units", file_name, "status"]);
        self.get(url, file_name).await
    }

    pub async fn act(&self, file_name: &str, action: Action) -> Result<UnitStatus, AppError> {
        let url = self.agent.url(&["units", file_name, action.as_str()]);
        self.agent
            .call(Method::POST, url, None::<&()>, file_name)
            .await
    }

    pub async fn logs(&self, file_name: &str, lines: u32) -> Result<Vec<LogLine>, AppError> {
        let mut url = self.agent.url(&["units", file_name, "logs"]);
        url.query_pairs_mut()
            .append_pair("lines", &lines.to_string());
        self.get(url, file_name).await
    }

    pub async fn create_unit(
        &self,
        file_name: &str,
        group: &str,
        contents: &str,
        env: &[(String, String)],
    ) -> Result<(), AppError> {
        let body = NewUnit {
            file_name: file_name.to_string(),
            group: group.to_string(),
            contents: contents.to_string(),
            env: env.to_vec(),
        };
        self.agent
            .call(
                Method::POST,
                self.agent.url(&["units"]),
                Some(&body),
                file_name,
            )
            .await
    }

    pub async fn write_unit(&self, file_name: &str, contents: &str) -> Result<(), AppError> {
        let body = UnitContents {
            contents: contents.to_string(),
        };
        let url = self.agent.url(&["units", file_name]);
        self.agent
            .call(Method::PUT, url, Some(&body), file_name)
            .await
    }

    pub async fn move_unit(&self, file_name: &str, group: &str) -> Result<(), AppError> {
        let body = GroupChoice {
            group: group.to_string(),
        };
        let url = self.agent.url(&["units", file_name, "move"]);
        self.agent
            .call(Method::POST, url, Some(&body), file_name)
            .await
    }

    pub async fn unit_env(&self, file_name: &str) -> Result<UnitEnv, AppError> {
        let url = self.agent.url(&["units", file_name, "env"]);
        self.get(url, file_name).await
    }

    pub async fn secrets(&self) -> Result<Vec<crate::secrets::SecretInfo>, AppError> {
        self.get(self.agent.url(&["secrets"]), "secrets").await
    }

    pub async fn set_secret(
        &self,
        name: &str,
        value: &str,
        replace: bool,
        restart: bool,
    ) -> Result<SecretRestarts, AppError> {
        let body = SecretValue {
            value: value.to_string(),
            replace,
            restart,
        };
        let url = self.agent.url(&["secrets", name]);
        self.agent.call(Method::PUT, url, Some(&body), name).await
    }

    pub async fn host_vars(&self) -> Result<Vec<crate::hostenv::HostVar>, AppError> {
        self.get(self.agent.url(&["hostenv"]), "hostenv").await
    }

    pub async fn set_host_var(&self, name: &str, value: &str) -> Result<bool, AppError> {
        let body = HostVarValue {
            value: value.to_string(),
        };
        let url = self.agent.url(&["hostenv", name]);
        let done: HostVarApplied = self.agent.call(Method::PUT, url, Some(&body), name).await?;
        Ok(done.live)
    }

    pub async fn unset_host_var(&self, name: &str) -> Result<bool, AppError> {
        let url = self.agent.url(&["hostenv", name]);
        let done: HostVarApplied = self
            .agent
            .call(Method::DELETE, url, None::<&()>, name)
            .await?;
        Ok(done.live)
    }

    pub async fn registries(&self) -> Result<Vec<crate::registries::RegistryLogin>, AppError> {
        self.get(self.agent.url(&["registries"]), "registries")
            .await
    }

    pub async fn registry_login(
        &self,
        registry: &str,
        username: &str,
        password: &str,
    ) -> Result<crate::registries::LoginOutcome, AppError> {
        let body = RegistryCredentials {
            registry: registry.to_string(),
            username: username.to_string(),
            password: password.to_string(),
        };
        let url = self.agent.url(&["registries"]);
        self.agent
            .call(Method::POST, url, Some(&body), registry)
            .await
    }

    pub async fn registry_logout(&self, registry: &str) -> Result<(), AppError> {
        let body = RegistryChoice {
            registry: registry.to_string(),
        };
        let url = self.agent.url(&["registries", "logout"]);
        self.agent
            .call(Method::POST, url, Some(&body), registry)
            .await
    }

    pub async fn registry_make_permanent(&self, registry: &str) -> Result<(), AppError> {
        let body = RegistryChoice {
            registry: registry.to_string(),
        };
        let url = self.agent.url(&["registries", "permanent"]);
        self.agent
            .call(Method::POST, url, Some(&body), registry)
            .await
    }

    pub async fn delete_unit(&self, file_name: &str) -> Result<(), AppError> {
        let url = self.agent.url(&["units", file_name]);
        self.agent
            .call(Method::DELETE, url, None::<&()>, file_name)
            .await
    }

    /// Tells the agent the key this hub will call with from now on.
    pub async fn announce_hub_key(&self, fingerprint: Fingerprint) -> Result<(), AppError> {
        self.agent
            .call(
                Method::POST,
                self.agent.url(&["pair", "key"]),
                Some(&KeyChoice { fingerprint }),
                "pair",
            )
            .await
    }

    /// Asks the agent to forget this hub.
    pub async fn unpair(&self) -> Result<(), AppError> {
        self.agent
            .call(
                Method::DELETE,
                self.agent.url(&["pair"]),
                None::<&()>,
                "pair",
            )
            .await
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::link::listener::TlsListener;
    use crate::link::rotate::AgentKey;
    use crate::link::trust::{HubStore, Permission};
    use crate::machine::Machine;
    use crate::machine::api::{ApiState, router};
    use crate::machine::fake::FakeMachine;

    /// An agent serving the real API over mutual TLS on a loopback port.
    pub struct TestAgent {
        pub url: String,
        pub key: Arc<AgentKey>,
        pub hubs: Arc<HubStore>,
        /// The agent's own event channel: what's sent here reaches `/events`.
        pub events: crate::events::EventSender,
        /// How many times a hub asked it to update.
        pub updates: Arc<std::sync::atomic::AtomicUsize>,
        /// Its self-update mode, as a hub set it.
        pub update_mode: Arc<std::sync::Mutex<crate::selfupdate::UpdateMode>>,
        _shutdown: tokio::sync::watch::Sender<bool>,
        _dir: tempfile::TempDir,
    }

    pub async fn spawn_agent(fake: FakeMachine) -> TestAgent {
        spawn_agent_updating_to(fake, None).await
    }

    /// [`spawn_agent`] whose update call answers `to`.
    pub async fn spawn_agent_updating_to(fake: FakeMachine, to: Option<&str>) -> TestAgent {
        let dir = tempfile::tempdir().unwrap();
        let key = Arc::new(AgentKey::load(dir.path()).unwrap());
        let hubs = Arc::new(HubStore::load(dir.path()).unwrap());
        let (events, _) = tokio::sync::broadcast::channel(16);
        let (shutdown, shutdown_rx) = tokio::sync::watch::channel(false);
        let updates = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let update_mode = Arc::new(std::sync::Mutex::new(crate::selfupdate::UpdateMode::Off));
        let app = router(ApiState {
            machine: Machine::Fake(fake),
            hubs: hubs.clone(),
            key: key.clone(),
            events: events.clone(),
            shutdown: shutdown_rx,
            updater: crate::machine::api::Updater::Fake {
                to: to.map(str::to_string),
                asked: updates.clone(),
                mode: update_mode.clone(),
            },
        });
        let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = tcp.local_addr().unwrap();
        let listener = TlsListener::new(tcp, key.server_config().unwrap()).unwrap();
        tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<crate::link::listener::Peer>(),
            )
            .await
            .unwrap()
        });
        TestAgent {
            url: format!("https://{addr}"),
            key,
            hubs,
            events,
            updates,
            update_mode,
            _shutdown: shutdown,
            _dir: dir,
        }
    }

    pub fn fake() -> FakeMachine {
        FakeMachine::with_units(&[
            ("", "web.container", "[Container]\nImage=nginx\n"),
            ("media", "data.volume", "[Volume]\n"),
        ])
    }

    /// Pairs a fresh hub identity with `agent` and returns it linked.
    async fn linked(agent: &TestAgent, permission: Permission) -> (Identity, Machine) {
        let hub = Identity::generate().unwrap();
        let code = agent.hubs.issue_code(permission).unwrap();
        let (fp, hello) = probe(&agent.url, &hub).await.unwrap();
        assert_eq!(fp, agent.key.fingerprint());
        assert_eq!(hello.hostname, "fake01");
        let paired = pair(&agent.url, &hub, fp, &code, "hub01").await.unwrap();
        assert_eq!(paired.permission, permission);
        let remote = RemoteMachine::new(&agent.url, &hub, fp).unwrap();
        (hub, Machine::Remote(remote))
    }

    #[tokio::test]
    async fn a_paired_hub_lists_parses_and_drives_the_agents_units() {
        let fake = fake();
        let agent = spawn_agent(fake.clone()).await;
        let (_hub, remote) = linked(&agent, Permission::Full).await;

        assert_eq!(remote.facts().await.unwrap().hostname, "fake01");

        let (with_status, all) = remote.units(&[UnitKind::Container]).await.unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[1].rel_path(), "media/data.volume");
        assert_eq!(with_status.len(), 1);
        let (web, status) = &with_status[0];
        assert_eq!(
            web.section("Container").unwrap().get("Image"),
            Some("nginx")
        );
        assert!(!status.is_active());

        let after = remote.act("web.container", Action::Start).await.unwrap();
        assert!(after.is_active());
        assert!(remote.status("web.container").await.unwrap().is_active());
        assert_eq!(
            fake.actions(),
            vec![("web.container".to_string(), Action::Start)]
        );

        let logs = remote.logs("web.container", 50).await.unwrap();
        assert_eq!(logs[0].message, "hello from web.container");

        assert!(matches!(
            remote.status("nope.container").await,
            Err(AppError::NotFound(f)) if f == "nope.container"
        ));
    }

    #[tokio::test]
    async fn a_full_access_hub_edits_moves_and_deletes_the_agents_units() {
        let fake = fake();
        let agent = spawn_agent(fake.clone()).await;
        let (_hub, remote) = linked(&agent, Permission::Full).await;

        remote
            .create_unit("new.container", "apps", "[Container]\nImage=x\n", &[])
            .await
            .unwrap();
        assert_eq!(fake.unit("new.container").unwrap().0, "apps");
        assert!(matches!(
            remote.create_unit("web.container", "", "[Container]\nImage=x\n", &[]).await,
            Err(AppError::Quadlet(QuadletError::Validation(m))) if m.contains("already exists")
        ));

        let text = "[Container]\nImage=caddy\n";
        remote.write_unit("web.container", text).await.unwrap();
        assert_eq!(fake.unit("web.container").unwrap().1, text);

        // A bad file is refused with the agent's reason, and nothing changes.
        match remote.write_unit("web.container", "[Volume]\n").await {
            Err(AppError::Quadlet(QuadletError::Validation(m))) => {
                assert!(m.contains("[Container]"), "{m}");
                assert!(!m.contains("not valid"), "no doubled heading: {m}");
            }
            other => panic!("expected a validation error, got {other:?}"),
        }
        assert_eq!(fake.unit("web.container").unwrap().1, text);

        remote.move_unit("web.container", "media").await.unwrap();
        assert_eq!(fake.unit("web.container").unwrap().0, "media");
        assert!(matches!(
            remote.move_unit("web.container", "../etc").await,
            Err(AppError::Quadlet(QuadletError::Validation(_)))
        ));

        remote.delete_unit("data.volume").await.unwrap();
        assert!(fake.unit("data.volume").is_none());
        assert!(matches!(
            remote.delete_unit("data.volume").await,
            Err(AppError::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn a_full_access_hub_asks_the_agent_to_update() {
        use std::sync::atomic::Ordering;
        let agent = spawn_agent_updating_to(fake(), Some("9.9.9")).await;
        let (_hub, remote) = linked(&agent, Permission::Full).await;
        let Machine::Remote(r) = &remote else {
            unreachable!()
        };
        let done = r.update().await.unwrap();
        assert_eq!(done.from, env!("CARGO_PKG_VERSION"));
        assert_eq!(done.to.as_deref(), Some("9.9.9"));
        assert_eq!(agent.updates.load(Ordering::SeqCst), 1);

        let agent = spawn_agent(fake()).await;
        let (_hub, read_only) = linked(&agent, Permission::ReadOnly).await;
        let Machine::Remote(r) = &read_only else {
            unreachable!()
        };
        assert!(matches!(r.update().await, Err(AppError::Remote(m)) if m.contains("read-only")));
        assert_eq!(agent.updates.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn a_read_only_hub_can_look_but_not_act() {
        let fake = fake();
        let agent = spawn_agent(fake.clone()).await;
        let (_hub, remote) = linked(&agent, Permission::ReadOnly).await;
        assert!(remote.status("web.container").await.is_ok());
        assert!(matches!(
            remote.act("web.container", Action::Start).await,
            Err(AppError::Remote(m)) if m.contains("read-only")
        ));
        assert!(fake.actions().is_empty());
        for refused in [
            remote
                .create_unit("new.container", "", "[Container]\nImage=x\n", &[])
                .await,
            remote
                .write_unit("web.container", "[Container]\nImage=x\n")
                .await,
            remote.move_unit("web.container", "media").await,
            remote.delete_unit("web.container").await,
        ] {
            assert!(matches!(refused, Err(AppError::Remote(m)) if m.contains("read-only")));
        }
        assert_eq!(fake.unit("web.container").unwrap().0, "");
        assert!(matches!(
            remote.unit_env("web.container").await,
            Err(AppError::Remote(m)) if m.contains("read-only")
        ));
    }

    #[tokio::test]
    async fn a_hub_lists_and_sets_secrets_but_never_reads_one_back() {
        let fake = FakeMachine::with_units(&[(
            "",
            "db.container",
            "[Container]\nImage=postgres\nSecret=db-pass,type=env,target=PGPASSWORD\n",
        )]);
        let agent = spawn_agent(fake.clone()).await;
        let (_hub, remote) = linked(&agent, Permission::Full).await;
        assert!(remote.secrets().await.unwrap().is_empty());

        let restarts = remote
            .set_secret("db-pass", "hunter2", false, true)
            .await
            .unwrap();
        assert_eq!(restarts.restarted, vec!["db.container"]);
        assert_eq!(fake.secret("db-pass").as_deref(), Some("hunter2"));
        let listed = remote.secrets().await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "db-pass");

        // Without replace an existing name is refused, as on this hub.
        assert!(matches!(
            remote.set_secret("db-pass", "other", false, false).await,
            Err(AppError::Quadlet(QuadletError::Validation(m))) if m.contains("already exists")
        ));
        remote
            .set_secret("db-pass", "other", true, false)
            .await
            .unwrap();
        assert_eq!(fake.secret("db-pass").as_deref(), Some("other"));

        let (_hub, read_only) = linked(&agent, Permission::ReadOnly).await;
        assert_eq!(read_only.secrets().await.unwrap().len(), 1);
        assert!(matches!(
            read_only.set_secret("db-pass", "x", true, false).await,
            Err(AppError::Remote(m)) if m.contains("read-only")
        ));
        assert_eq!(fake.secret("db-pass").as_deref(), Some("other"));
    }

    #[tokio::test]
    async fn a_hub_logs_in_out_and_makes_a_registry_login_permanent() {
        let fake = fake();
        fake.session_login("ghcr.io/acme", "bot");
        let agent = spawn_agent(fake.clone()).await;
        let (_hub, remote) = linked(&agent, Permission::Full).await;

        let listed = remote.registries().await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].registry, "ghcr.io/acme");
        assert!(listed[0].session && !listed[0].saved);

        // A name with a slash travels in the body.
        remote
            .registry_make_permanent("ghcr.io/acme")
            .await
            .unwrap();
        let listed = remote.registries().await.unwrap();
        assert!(listed[0].saved && !listed[0].session);
        assert!(matches!(
            remote.registry_make_permanent("ghcr.io/acme").await,
            Err(AppError::Quadlet(QuadletError::Validation(m))) if m.contains("no session-only")
        ));

        // A turned-down login comes back as the registry's reason.
        assert!(matches!(
            remote.registry_login("quay.io", "me", "wrong").await,
            Err(AppError::Quadlet(QuadletError::Validation(m))) if m.contains("unauthorized")
        ));
        let outcome = remote
            .registry_login("quay.io", "me", "pa55")
            .await
            .unwrap();
        assert!(!outcome.cleared_session);
        assert_eq!(fake.registry_password("quay.io").as_deref(), Some("pa55"));
        // Only names and users come back, never the password.
        let listed = serde_json::to_string(&remote.registries().await.unwrap()).unwrap();
        assert!(!listed.contains("pa55"));

        remote.registry_logout("quay.io").await.unwrap();
        assert_eq!(fake.registry_password("quay.io"), None);

        let (_hub, read_only) = linked(&agent, Permission::ReadOnly).await;
        assert_eq!(read_only.registries().await.unwrap().len(), 1);
        for refused in [
            read_only
                .registry_login("quay.io", "me", "pa55")
                .await
                .map(drop),
            read_only.registry_logout("ghcr.io/acme").await,
            read_only.registry_make_permanent("ghcr.io/acme").await,
        ] {
            assert!(matches!(refused, Err(AppError::Remote(m)) if m.contains("read-only")));
        }
        assert_eq!(fake.registries().len(), 1);
    }

    #[tokio::test]
    async fn a_hub_reads_sets_and_removes_host_variables() {
        let fake = FakeMachine::with_units(&[(
            "",
            "web.container",
            "[Container]\nImage=app:${TAG}\nVolume=${DATA}:/data\n",
        )]);
        let agent = spawn_agent(fake.clone()).await;
        let (_hub, remote) = linked(&agent, Permission::Full).await;

        // Only names in use come back: nothing set yet, both missing.
        let vars = remote.host_vars().await.unwrap();
        let names: Vec<&str> = vars.iter().map(|v| v.name.as_str()).collect();
        assert_eq!(names, ["DATA", "TAG"]);
        assert!(vars.iter().all(|v| v.effective().is_none()));
        assert_eq!(vars[1].used_by, ["web.container"]);

        assert!(remote.set_host_var("TAG", "1.2").await.unwrap());
        let vars = remote.host_vars().await.unwrap();
        let tag = vars.iter().find(|v| v.name == "TAG").unwrap();
        assert_eq!(tag.effective(), Some("1.2"));
        assert!(tag.managed);

        assert!(matches!(
            remote.set_host_var("1BAD", "x").await,
            Err(AppError::Quadlet(QuadletError::Validation(m))) if m.starts_with("Name must")
        ));
        assert!(remote.unset_host_var("TAG").await.unwrap());
        assert!(matches!(
            remote.unset_host_var("TAG").await,
            Err(AppError::Quadlet(QuadletError::Validation(m))) if m.contains("isn't one sooth set")
        ));

        let (_hub, read_only) = linked(&agent, Permission::ReadOnly).await;
        assert_eq!(read_only.host_vars().await.unwrap().len(), 2);
        for refused in [
            read_only.set_host_var("TAG", "x").await,
            read_only.unset_host_var("TAG").await,
        ] {
            assert!(matches!(refused, Err(AppError::Remote(m)) if m.contains("read-only")));
        }
    }

    #[test]
    fn a_registry_password_never_shows_in_debug_output() {
        let c = RegistryCredentials {
            registry: "ghcr.io".into(),
            username: "me".into(),
            password: "hunter2".into(),
        };
        assert!(!format!("{c:?}").contains("hunter2"));
    }

    #[test]
    fn a_secret_value_never_shows_in_debug_output() {
        let v = SecretValue {
            value: "hunter2".into(),
            replace: true,
            restart: false,
        };
        assert!(!format!("{v:?}").contains("hunter2"));
    }

    #[tokio::test]
    async fn a_units_environment_is_read_for_a_copy_and_given_to_a_new_one() {
        let fake = fake();
        fake.set_env("web.container", &[("TZ", "UTC"), ("PASS", "s3cret")]);
        let agent = spawn_agent(fake.clone()).await;
        let (_hub, remote) = linked(&agent, Permission::Full).await;
        let env = remote.unit_env("web.container").await.unwrap();
        assert_eq!(
            env.vars,
            vec![
                ("TZ".into(), "UTC".into()),
                ("PASS".into(), "s3cret".into())
            ]
        );
        assert_eq!(env.reference.as_deref(), Some("%h/fake/env/web.env"));
        assert!(matches!(
            remote.unit_env("gone.container").await,
            Err(AppError::NotFound(_))
        ));

        remote
            .create_unit(
                "copy.container",
                "apps",
                "[Container]\nImage=nginx\n",
                &env.vars,
            )
            .await
            .unwrap();
        assert_eq!(
            remote.unit_env("copy.container").await.unwrap().vars,
            env.vars
        );
    }

    #[tokio::test]
    async fn strangers_wrong_codes_and_changed_keys_are_refused() {
        let agent = spawn_agent(fake()).await;

        // A hub that never paired can say hello but nothing else.
        let stranger = Identity::generate().unwrap();
        let unpaired = RemoteMachine::new(&agent.url, &stranger, agent.key.fingerprint()).unwrap();
        assert!(matches!(
            unpaired.facts().await,
            Err(AppError::Remote(m)) if m.contains("isn't paired")
        ));

        // A wrong code pairs nothing.
        agent.hubs.issue_code(Permission::Full).unwrap();
        let fp = agent.key.fingerprint();
        assert!(matches!(
            pair(&agent.url, &stranger, fp, "AAAA-BBBB-CCCC", "x").await,
            Err(AppError::Remote(m)) if m.contains("wrong")
        ));

        // Pinned to some other key, the hub won't talk to this agent at all.
        let other = Identity::generate().unwrap().fingerprint;
        let (_hub, _) = linked(&agent, Permission::Full).await;
        let impostor = RemoteMachine::new(&agent.url, &stranger, other).unwrap();
        assert!(matches!(
            impostor.facts().await,
            Err(AppError::Remote(m)) if m.contains("key changed")
        ));

        // Plain http is refused before any connection.
        assert!(RemoteMachine::new("http://127.0.0.1:1", &stranger, fp).is_err());
    }

    #[tokio::test]
    async fn a_paired_hub_follows_the_agents_changes() {
        use crate::events::DashboardEvent;
        let agent = spawn_agent(fake()).await;
        let (_hub, remote) = linked(&agent, Permission::ReadOnly).await;
        let Machine::Remote(r) = remote else {
            unreachable!()
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let watching = tokio::spawn(async move { r.watch(|w| tx.send(w).unwrap()).await });
        assert_eq!(rx.recv().await, Some(Watched::Open));

        let status = UnitStatus::not_found();
        agent
            .events
            .send(DashboardEvent::Status {
                service: "web.service".into(),
                status: status.clone(),
            })
            .unwrap();
        // Only changes to its units travel; this hub's own kinds don't.
        agent.events.send(DashboardEvent::GitSyncChanged).unwrap();
        agent.events.send(DashboardEvent::UnitsChanged).unwrap();
        assert_eq!(
            rx.recv().await,
            Some(Watched::Change(MachineChange::Status {
                service: "web.service".into(),
                status
            }))
        );
        assert_eq!(
            rx.recv().await,
            Some(Watched::Change(MachineChange::UnitsChanged))
        );
        watching.abort();
    }

    #[tokio::test]
    async fn a_stranger_gets_no_events() {
        let agent = spawn_agent(fake()).await;
        let stranger = Identity::generate().unwrap();
        let r = RemoteMachine::new(&agent.url, &stranger, agent.key.fingerprint()).unwrap();
        let mut opened = false;
        let res = r.watch(|_| opened = true).await;
        assert!(matches!(res, Err(AppError::Remote(m)) if m.contains("isn't paired")));
        assert!(!opened);
    }

    #[test]
    fn events_are_split_off_as_they_complete() {
        let mut buf =
            b": keep-alive\n\ndata: {\"a\":1}\n\ndata: one\ndata: two\n\ndata: par".to_vec();
        assert_eq!(take_events(&mut buf), vec!["{\"a\":1}", "one\ntwo"]);
        assert_eq!(buf, b"data: par");
        buf.extend_from_slice(b"tial\n\n");
        assert_eq!(take_events(&mut buf), vec!["partial"]);
        assert!(buf.is_empty());
    }

    #[tokio::test]
    async fn unpairing_makes_the_agent_forget_the_hub() {
        let agent = spawn_agent(fake()).await;
        let (_hub, remote) = linked(&agent, Permission::Full).await;
        let Machine::Remote(r) = &remote else {
            unreachable!()
        };
        r.unpair().await.unwrap();
        assert!(agent.hubs.hubs().is_empty());
        assert!(remote.facts().await.is_err());
    }

    #[test]
    fn urls_keep_the_base_path_and_encode_each_segment() {
        let id = Identity::generate().unwrap();
        let m = RemoteMachine::new("https://h:1/agent/", &id, id.fingerprint).unwrap();
        assert_eq!(
            m.agent.url(&["units", "a b.container", "status"]).as_str(),
            "https://h:1/agent/api/v1/units/a%20b.container/status"
        );
        assert!(RemoteMachine::new("not a url", &id, id.fingerprint).is_err());
    }
}
