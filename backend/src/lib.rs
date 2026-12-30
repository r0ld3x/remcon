//! The remcon server, shared by the `remcon` command and the desktop window.

use std::{path::PathBuf, sync::Arc, time::Duration};

use anyhow::Result;

pub mod config;
pub mod control;
pub mod input;
mod keys;
pub mod network;
pub mod pairing;
pub mod protocol;
mod security;
pub mod server;
pub mod setup;

use config::{BackendChoice, Config, Paths, State};
use pairing::Pairing;
use server::App;

/// Command line options shared by both programs.
#[derive(Debug, Clone, Default, clap::Args)]
pub struct Options {
    /// Port to listen on
    #[arg(long, global = true)]
    pub port: Option<u16>,
    /// How to perform input
    #[arg(long, value_enum)]
    pub backend: Option<BackendChoice>,
    /// Use this configuration file
    #[arg(long, value_name = "FILE")]
    pub config: Option<PathBuf>,
}

impl Options {
    pub fn load(self) -> Result<(Config, Paths)> {
        let mut paths = Paths::discover()?;
        if let Some(path) = self.config {
            paths.config = path;
        }
        let mut config = Config::load(&paths.config)?;
        config.port = self.port.unwrap_or(config.port);
        config.backend = self.backend.unwrap_or(config.backend);
        Ok((config, paths))
    }
}

/// Log to standard error, as set by `REMCON_LOG`.
pub fn start_logging() {
    let filter = tracing_subscriber::EnvFilter::try_from_env("REMCON_LOG")
        .unwrap_or_else(|_| "remcon=info,remcon_server=info,enigo=error,warn".into());
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_writer(std::io::stderr)
        .init();
}

impl input::TokenStore for Arc<Pairing> {
    fn load(&self) -> Option<String> {
        self.portal_token()
    }
    fn store(&self, token: Option<String>) {
        if let Err(e) = self.set_portal_token(token) {
            tracing::warn!("cannot remember the desktop's permission: {e:#}");
        }
    }
}

/// A running server.
pub struct Service {
    pub app: Arc<App>,
    pub port: u16,
    server: tokio::task::JoinHandle<Result<()>>,
    control: tokio::task::JoinHandle<()>,
    #[cfg(unix)]
    socket: PathBuf,
}

impl Service {
    pub async fn start(config: &Config, paths: &Paths) -> Result<Self> {
        let actions = config.resolve_actions(&input::desktop())?;
        // Bind first: a second instance must stop here, before touching anything.
        let listener = server::bind(config.port).await?;
        let state = State::load(&paths.state)?;
        let pairing = Arc::new(Pairing::new(
            state,
            paths.state.clone(),
            Duration::from_secs(config.pairing_minutes.clamp(1, 60) * 60),
        ));
        let requests = control::listen(&paths.socket)?;
        let input = input::spawn(config.backend, pairing.clone())?;
        let app = Arc::new(App::new(
            config.display_name(),
            pairing,
            input,
            actions,
            config.interface.clone(),
            config.max_events_per_second,
        ));
        tracing::info!("{} is listening on port {}", app.name, config.port);
        Ok(Self {
            port: config.port,
            server: tokio::spawn(server::serve(app.clone(), listener)),
            control: tokio::spawn(control::serve(app.clone(), config.port, requests)),
            app,
            #[cfg(unix)]
            socket: paths.socket.clone(),
        })
    }

    /// Resolves only if the server fails.
    pub async fn failed(&mut self) -> Result<()> {
        (&mut self.server).await?
    }

    /// Disconnect the phone and release everything it held.
    pub async fn stop(&self) {
        self.app.shutdown().await;
        self.server.abort();
        self.control.abort();
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.socket);
    }
}

/// Resolves when the system asks this program to end.
pub async fn stop_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let (Ok(mut term), Ok(mut hangup)) = (
            signal(SignalKind::terminate()),
            signal(SignalKind::hangup()),
        ) else {
            return std::future::pending().await;
        };
        tokio::select! {
            _ = term.recv() => {}
            _ = hangup.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}

/// What the phone's camera or the app scans.
pub fn pairing_url(ip: std::net::Ipv4Addr, port: u16, token: &str) -> String {
    format!("http://{ip}:{port}/#pair={token}")
}
