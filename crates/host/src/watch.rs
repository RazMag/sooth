//! Noticing changes to a folder on this machine at once.

use std::path::PathBuf;

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::mpsc;

/// Only a hint to look: it misses folders that are linked in later, and gives
/// up when the folder itself is replaced. So whoever uses it looks by itself
/// from time to time as well.
#[derive(Debug)]
pub(crate) struct FolderWatch {
    touched: mpsc::Receiver<()>,
    /// Stops when dropped.
    _watcher: RecommendedWatcher,
}

impl FolderWatch {
    /// `None` if the folder can't be watched, for instance because there is
    /// none yet.
    pub(crate) async fn start(folder: PathBuf) -> Option<Self> {
        // Room for one: more than "something happened" isn't needed.
        let (send, touched) = mpsc::channel(1);
        let start = move || {
            let mut watcher = notify::recommended_watcher(move |event: notify::Result<_>| {
                // Reading a file is an event too, and we read them ourselves.
                let read = matches!(
                    event,
                    Ok(notify::Event {
                        kind: EventKind::Access(_),
                        ..
                    })
                );
                if !read {
                    // Full: whoever listens is about to look anyway.
                    let _ = send.try_send(());
                }
            })?;
            watcher.watch(&folder, RecursiveMode::Recursive)?;
            Ok::<_, notify::Error>(watcher)
        };
        // It walks through the folder.
        let watcher = tokio::task::spawn_blocking(start).await.ok()?.ok()?;
        Some(Self {
            touched,
            _watcher: watcher,
        })
    }

    /// Waits until something has changed. Safe to use in `select!`.
    pub(crate) async fn touched(&mut self) {
        if self.touched.recv().await.is_none() {
            // The watcher is gone, so nothing will ever happen.
            std::future::pending::<()>().await;
        }
    }

    /// Whether something has changed since the last time.
    pub(crate) fn was_touched(&mut self) -> bool {
        self.touched.try_recv().is_ok()
    }
}
