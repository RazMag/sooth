//! An agent's key, and how a hub has it replaced without losing the
//! machine if the connection drops halfway.
//!
//! Rotation takes two calls from a hub with Full access, both over the
//! link as it stands (so both are authenticated by the old keys):
//!
//! 1. `POST /api/v1/key` -- [`AgentKey::begin`] makes the next key, saves
//!    it beside the current one (`next-cert.pem`, `next-key.pem`) and
//!    answers its fingerprint. Nothing changes for callers yet, and asking
//!    again answers the same next key.
//! 2. `POST /api/v1/key/commit` with that fingerprint --
//!    [`AgentKey::commit`] makes it the key: saved over `cert.pem` and
//!    `key.pem`, and served from the next handshake on (open connections
//!    keep the old one until they close). Committing the key already in use
//!    is a no-op, so a hub that lost the answer can simply ask again.
//!
//! Between the two the hub accepts either fingerprint, so whichever way a
//! dropped connection falls, it can still reach the machine and finish.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use rustls::ServerConfig;
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;

use super::{CERT_FILE, Fingerprint, Identity, KEY_FILE, provider, verify};

const NEXT_CERT_FILE: &str = "next-cert.pem";
const NEXT_KEY_FILE: &str = "next-key.pem";

/// The certificate the agent's TLS listener serves, replaceable while it
/// runs.
#[derive(Debug)]
struct LiveCert(RwLock<Arc<CertifiedKey>>);

impl LiveCert {
    fn set(&self, key: Arc<CertifiedKey>) {
        *self.0.write().unwrap_or_else(|e| e.into_inner()) = key;
    }
}

impl ResolvesServerCert for LiveCert {
    fn resolve(&self, _hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(self.0.read().unwrap_or_else(|e| e.into_inner()).clone())
    }
}

/// Why a commit was refused.
#[derive(Debug, PartialEq, Eq)]
pub enum CommitRefused {
    /// The fingerprint is neither the key in use nor the next one.
    Unknown,
    /// The next key couldn't be saved; the old one stays.
    Failed(String),
}

struct KeyState {
    current: Fingerprint,
    next: Option<Identity>,
}

pub struct AgentKey {
    dir: PathBuf,
    live: Arc<LiveCert>,
    state: Mutex<KeyState>,
}

impl AgentKey {
    /// This machine's key from `dir` (made if missing), and a next key left
    /// there by a rotation that wasn't committed.
    pub fn load(dir: &Path) -> anyhow::Result<Self> {
        let identity = Identity::load_or_create(dir)?;
        let next = Identity::read(dir, NEXT_CERT_FILE, NEXT_KEY_FILE)?;
        Ok(Self {
            dir: dir.to_path_buf(),
            live: Arc::new(LiveCert(RwLock::new(identity.certified_key()?))),
            state: Mutex::new(KeyState {
                current: identity.fingerprint,
                next,
            }),
        })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, KeyState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The key in use.
    pub fn fingerprint(&self) -> Fingerprint {
        self.state().current
    }

    /// The listener's TLS config: whichever key is in use at each
    /// handshake, and a client certificate required from every caller
    /// (which one is the API's business).
    pub fn server_config(&self) -> anyhow::Result<ServerConfig> {
        let provider = provider();
        let verifier = Arc::new(verify::AnyClient::new(provider.clone()));
        Ok(ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()?
            .with_client_cert_verifier(verifier)
            .with_cert_resolver(self.live.clone()))
    }

    /// Makes and saves the next key, or answers the one already waiting.
    pub fn begin(&self) -> anyhow::Result<Fingerprint> {
        let mut state = self.state();
        if let Some(next) = &state.next {
            return Ok(next.fingerprint);
        }
        let next = Identity::generate()?;
        next.write(&self.dir, NEXT_CERT_FILE, NEXT_KEY_FILE)?;
        let fingerprint = next.fingerprint;
        state.next = Some(next);
        tracing::info!(next = %fingerprint, "made a next link key, waiting for the hub to commit it");
        Ok(fingerprint)
    }

    /// Makes the next key `fingerprint` the one in use.
    pub fn commit(&self, fingerprint: &Fingerprint) -> Result<(), CommitRefused> {
        let mut state = self.state();
        if state.current == *fingerprint {
            return Ok(());
        }
        let Some(next) = state.next.take_if(|n| n.fingerprint == *fingerprint) else {
            return Err(CommitRefused::Unknown);
        };
        let swapped = next
            .certified_key()
            .and_then(|key| next.write(&self.dir, CERT_FILE, KEY_FILE).map(|()| key));
        match swapped {
            Ok(key) => {
                self.live.set(key);
                let old = std::mem::replace(&mut state.current, *fingerprint);
                for f in [NEXT_CERT_FILE, NEXT_KEY_FILE] {
                    let _ = std::fs::remove_file(self.dir.join(f));
                }
                tracing::info!(%old, new = %fingerprint, "link key rotated");
                Ok(())
            }
            Err(e) => {
                let why = format!("{e:#}");
                state.next = Some(next);
                Err(CommitRefused::Failed(why))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rotation_is_made_then_committed_and_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let key = AgentKey::load(dir.path()).unwrap();
        let first = key.fingerprint();

        let next = key.begin().unwrap();
        assert_ne!(next, first);
        assert_eq!(
            key.begin().unwrap(),
            next,
            "asking again answers the same key"
        );
        assert_eq!(
            key.fingerprint(),
            first,
            "nothing changes before the commit"
        );

        // An agent restarted between the two calls still has the next key.
        let key = AgentKey::load(dir.path()).unwrap();
        assert_eq!(key.fingerprint(), first);
        assert_eq!(
            key.commit(&Identity::generate().unwrap().fingerprint),
            Err(CommitRefused::Unknown)
        );
        key.commit(&next).unwrap();
        assert_eq!(key.fingerprint(), next);
        key.commit(&next).unwrap();
        assert!(!dir.path().join(NEXT_CERT_FILE).exists());

        let key = AgentKey::load(dir.path()).unwrap();
        assert_eq!(key.fingerprint(), next, "the new key is the saved one");
        assert!(key.server_config().is_ok());
    }
}
