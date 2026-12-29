//! The password, who is logged in, and how often one may guess.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use argon2::{Argon2, PasswordHash};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

pub fn hash_password(password: &str) -> anyhow::Result<String> {
    let hash = Argon2::default()
        .hash_password(password.as_bytes())
        .map_err(|e| anyhow::anyhow!("can't hash the password: {e}"))?;
    Ok(hash.to_string())
}

/// Slow on purpose, so not for async code.
pub(crate) fn is_password(hash: &str, password: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|hash| {
        Argon2::default()
            .verify_password(password.as_bytes(), &hash)
            .is_ok()
    })
}

/// Nothing here can be left half done by a panic.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One browser that is logged in.
#[derive(Debug)]
pub(crate) struct Session {
    idle: Duration,
    used: Mutex<Instant>,
    ended: CancellationToken,
}

impl Session {
    fn expires(&self) -> Instant {
        *lock(&self.used) + self.idle
    }

    fn is_over(&self) -> bool {
        self.ended.is_cancelled() || self.expires() <= Instant::now()
    }

    /// Waits until it's logged out or was idle for too long. For what outlives
    /// the request that was allowed.
    pub(crate) async fn over(&self) {
        while !self.is_over() {
            tokio::select! {
                () = self.ended.cancelled() => {}
                // It may have been used again by then.
                () = tokio::time::sleep_until(self.expires()) => {}
            }
        }
    }
}

/// Everyone who is logged in, by the secret in their cookie. Kept in memory
/// only: a restart logs everyone out.
#[derive(Debug)]
pub(crate) struct Sessions {
    idle: Duration,
    all: Mutex<HashMap<String, Arc<Session>>>,
}

impl Sessions {
    pub(crate) fn new(idle: Duration) -> Self {
        Self {
            idle,
            all: Mutex::default(),
        }
    }

    /// Returns the secret.
    pub(crate) fn begin(&self) -> String {
        let bytes: [u8; 32] = rand::random();
        let secret: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let session = Session {
            idle: self.idle,
            used: Mutex::new(Instant::now()),
            ended: CancellationToken::new(),
        };
        let mut all = lock(&self.all);
        all.retain(|_, s| !s.is_over());
        all.insert(secret.clone(), Arc::new(session));
        secret
    }

    /// The session, which counts as used by this.
    pub(crate) fn find(&self, secret: &str) -> Option<Arc<Session>> {
        let session = lock(&self.all).get(secret).cloned()?;
        if session.is_over() {
            return None;
        }
        *lock(&session.used) = Instant::now();
        Some(session)
    }

    /// Logs out everyone but this one.
    pub(crate) fn end_others(&self, secret: &str) {
        lock(&self.all).retain(|other, session| {
            let stays = other == secret;
            if !stays {
                session.ended.cancel();
            }
            stays
        });
    }

    pub(crate) fn end(&self, secret: &str) {
        if let Some(session) = lock(&self.all).remove(secret) {
            session.ended.cancel();
        }
    }
}

/// How many wrong passwords are fine before each further one costs time.
const FREE: u32 = 5;
const LONGEST: Duration = Duration::from_secs(60);
const FORGET: Duration = Duration::from_secs(15 * 60);

/// Slows down guessing, for each address by itself so that a stranger can't
/// keep the owner out. Behind a proxy everyone has the same address, and waits
/// a minute at most.
#[derive(Debug, Default)]
pub(crate) struct Attempts(Mutex<HashMap<IpAddr, (u32, Instant)>>);

impl Attempts {
    /// Call before checking a password. It counts as wrong until
    /// [`succeeded`](Self::succeeded), so many at once don't get around it.
    /// The error is how long to wait.
    pub(crate) fn begin(&self, from: IpAddr) -> Result<(), Duration> {
        let now = Instant::now();
        let mut all = lock(&self.0);
        all.retain(|_, (_, last)| now - *last < FORGET);
        let (count, last) = all.entry(network(from)).or_insert((0, now));
        if let Some(over) = count.checked_sub(FREE) {
            let wait = Duration::from_secs(2 << over.min(5)).min(LONGEST);
            let until = *last + wait;
            if until > now {
                return Err(until - now);
            }
        }
        *count += 1;
        *last = now;
        Ok(())
    }

    pub(crate) fn succeeded(&self, from: IpAddr) {
        lock(&self.0).remove(&network(from));
    }
}

/// Whoever has one IPv6 address usually has 2^64 of them.
fn network(from: IpAddr) -> IpAddr {
    match from.to_canonical() {
        IpAddr::V6(v6) => IpAddr::V6((v6.to_bits() >> 64 << 64).into()),
        v4 => v4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn pass(secs: u64) {
        tokio::time::sleep(Duration::from_secs(secs)).await;
    }

    #[test]
    fn passwords() {
        let hash = hash_password("hunter2").unwrap();
        assert!(is_password(&hash, "hunter2"));
        assert!(!is_password(&hash, "hunter3"));
        assert!(!is_password("nonsense", "hunter2"));
    }

    #[tokio::test(start_paused = true)]
    async fn sessions_end_when_idle_or_logged_out() {
        let sessions = Sessions::new(Duration::from_secs(100));
        let (a, b) = (sessions.begin(), sessions.begin());
        assert_ne!(a, b);
        assert!(sessions.find("guess").is_none());
        pass(60).await;
        let session = sessions.find(&a).unwrap();
        pass(60).await;
        assert!(sessions.find(&b).is_none());

        // Being used while someone waits for its end puts that off.
        let began = Instant::now();
        let over = tokio::spawn(async move { session.over().await });
        pass(30).await;
        assert!(sessions.find(&a).is_some());
        over.await.unwrap();
        assert_eq!(began.elapsed().as_secs(), 130);

        let c = sessions.begin();
        let session = sessions.find(&c).unwrap();
        sessions.end(&c);
        let now = Instant::now();
        session.over().await;
        assert_eq!(now, Instant::now());
        assert!(sessions.find(&c).is_none());
        let mine = sessions.begin();
        assert_eq!(lock(&sessions.all).len(), 1);
        let other = sessions.find(&sessions.begin()).unwrap();
        sessions.end_others(&mine);
        assert!(other.is_over() && sessions.find(&mine).is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn guessing_gets_slow() {
        let attempts = Attempts::default();
        let (bad, good): (IpAddr, IpAddr) = ([10, 0, 0, 1].into(), [10, 0, 0, 2].into());
        let mut waits = Vec::new();
        for _ in 0..12 {
            while let Err(wait) = attempts.begin(bad) {
                waits.push(wait.as_secs());
                tokio::time::sleep(wait).await;
            }
        }
        assert_eq!(waits, [2, 4, 8, 16, 32, 60, 60]);
        assert!(attempts.begin(good).is_ok());

        attempts.succeeded(bad);
        for _ in 0..FREE {
            attempts.begin(bad).unwrap();
        }
        assert!(attempts.begin(bad).is_err());
        pass(FORGET.as_secs()).await;
        assert!(attempts.begin(bad).is_ok());
    }

    #[test]
    fn neighbours_in_ipv6_are_one() {
        let ip = |s: &str| network(s.parse().unwrap());
        assert_eq!(ip("2001:db8::1"), ip("2001:db8::ffff:2"));
        assert_ne!(ip("2001:db8::1"), ip("2001:db8:0:1::1"));
        assert_eq!(ip("::ffff:10.0.0.1"), ip("10.0.0.1"));
    }
}
