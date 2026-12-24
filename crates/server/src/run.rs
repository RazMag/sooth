//! The program from start to end.

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Context;
use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;
use tracing_subscriber::EnvFilter;

use crate::{App, Config, Machines, config, router};

/// Runs until it's asked to stop.
pub async fn run() -> anyhow::Result<()> {
    let path = std::env::var_os("SOOTH_CONFIG").map_or_else(config::default_path, Into::into);
    let config = Config::load(&path)?;
    // zbus warns about each connection over SSH, which can't pass open files.
    let filter = config
        .log_filter
        .clone()
        .or_else(|| std::env::var("RUST_LOG").ok())
        .unwrap_or_else(|| "server=info,tower_http=info,zbus=error".to_string());
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::new(filter))
        .init();
    if !config.bind_addr.ip().is_loopback() && !config.cookie_secure {
        tracing::warn!(
            "others can reach sooth at {}, and passwords are sent unencrypted. \
             Put a proxy with TLS in front and set cookie_secure",
            config.bind_addr
        );
    }

    let shutdown = CancellationToken::new();
    let listener = tokio::net::TcpListener::bind(config.bind_addr)
        .await
        .with_context(|| format!("can't listen on {}", config.bind_addr))?;
    let app = Arc::new(App::new(
        &config,
        Machines::start(&config)?,
        shutdown.clone(),
    ));
    tracing::info!("listening on http://{}", listener.local_addr()?);

    let service = router(app.clone()).into_make_service_with_connect_info::<SocketAddr>();
    let mut terminate = signal(SignalKind::terminate())?;
    let stop = async move {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
        tracing::info!("stopping");
        shutdown.cancel();
    };
    axum::serve(listener, service)
        .with_graceful_shutdown(stop)
        .await?;
    if let Some(app) = Arc::into_inner(app) {
        app.stop().await;
    }
    Ok(())
}
