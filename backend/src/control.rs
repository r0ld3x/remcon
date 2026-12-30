//! Local control socket behind `remcon pair`, `status`, `panic` and friends.
//! Only this user can open it, so it needs no further authentication.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

use crate::{network, protocol::InputState, server::App};

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum Request {
    Pair,
    Status,
    Panic,
    Resume,
    Devices,
    Remove { id: String },
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub paired_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Code {
    pub token: String,
    pub pin: String,
    pub seconds: u64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "reply", rename_all = "snake_case")]
pub enum Reply {
    Pair {
        token: String,
        pin: String,
        minutes: u64,
    },
    Status {
        connected: Option<String>,
        paused: bool,
        input: String,
        addresses: Vec<String>,
        /// The pairing code phones can use now.
        #[serde(default)]
        code: Option<Code>,
        #[serde(default)]
        input_state: Option<InputState>,
        #[serde(default)]
        name: String,
    },
    Devices {
        devices: Vec<DeviceInfo>,
    },
    Done,
    Error {
        message: String,
    },
}

#[cfg(unix)]
mod transport {
    use std::{os::unix::fs::PermissionsExt, path::Path};

    use anyhow::{Context, Result};
    pub use tokio::net::{UnixListener as Listener, UnixStream as Stream};

    pub fn listen(path: &Path) -> Result<Listener> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // The TCP port is already ours, so a leftover socket belongs to a dead server.
        let _ = std::fs::remove_file(path);
        let listener =
            Listener::bind(path).with_context(|| format!("cannot create {}", path.display()))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        Ok(listener)
    }

    pub async fn accept(listener: &mut Listener, _path: &Path) -> std::io::Result<Stream> {
        listener.accept().await.map(|(stream, _)| stream)
    }

    pub async fn connect(path: &Path) -> std::io::Result<Stream> {
        Stream::connect(path).await
    }
}

/// A named pipe. By default Windows lets only this user, administrators and the
/// system write to it, and it refuses other computers.
#[cfg(windows)]
mod transport {
    use std::path::Path;

    use anyhow::{Context, Result};
    pub use tokio::net::windows::named_pipe::NamedPipeServer as Listener;
    use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient, ServerOptions};

    pub fn listen(path: &Path) -> Result<Listener> {
        ServerOptions::new()
            .first_pipe_instance(true)
            .create(path)
            .with_context(|| format!("cannot create {}", path.display()))
    }

    pub async fn accept(listener: &mut Listener, path: &Path) -> std::io::Result<Listener> {
        listener.connect().await?;
        // Each connection uses up one instance of the pipe.
        let next = ServerOptions::new().create(path)?;
        Ok(std::mem::replace(listener, next))
    }

    pub async fn connect(path: &Path) -> std::io::Result<NamedPipeClient> {
        const PIPE_BUSY: i32 = 231;
        for _ in 0..20 {
            match ClientOptions::new().open(path) {
                Err(e) if e.raw_os_error() == Some(PIPE_BUSY) => {
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
                result => return result,
            }
        }
        ClientOptions::new().open(path)
    }
}

pub struct Requests {
    listener: transport::Listener,
    path: PathBuf,
}

pub fn listen(path: &Path) -> Result<Requests> {
    Ok(Requests {
        listener: transport::listen(path)?,
        path: path.to_owned(),
    })
}

pub async fn serve(app: Arc<App>, port: u16, mut requests: Requests) {
    loop {
        let stream = match transport::accept(&mut requests.listener, &requests.path).await {
            Ok(stream) => stream,
            Err(e) => {
                tracing::debug!("control connection failed: {e}");
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                continue;
            }
        };
        let app = app.clone();
        tokio::spawn(async move {
            if let Err(e) = answer(&app, port, stream).await {
                tracing::debug!("control request failed: {e:#}");
            }
        });
    }
}

async fn answer(app: &App, port: u16, stream: impl AsyncRead + AsyncWrite) -> Result<()> {
    let (read, mut write) = tokio::io::split(stream);
    let mut line = String::new();
    BufReader::new(read.take(4096)).read_line(&mut line).await?;
    let reply = handle(app, port, serde_json::from_str(&line)?).await;
    write
        .write_all(format!("{}\n", serde_json::to_string(&reply)?).as_bytes())
        .await?;
    // On Windows, closing early would discard what the other side has not read yet.
    write.flush().await?;
    write.shutdown().await?;
    Ok(())
}

/// Carry out one request.
pub async fn handle(app: &App, port: u16, request: Request) -> Reply {
    match request {
        Request::Pair if app.paused() => Reply::Error {
            message: "remote control is stopped; allow it again first".into(),
        },
        Request::Pair => {
            let code = app.pairing.open();
            let left = code
                .expires
                .saturating_duration_since(std::time::Instant::now());
            Reply::Pair {
                token: code.token,
                pin: code.pin,
                minutes: left.as_secs().div_ceil(60),
            }
        }
        Request::Status => {
            let state = app.input.state().borrow().clone();
            let InputState { status, message } = &state;
            Reply::Status {
                connected: app.connected().map(|(name, ip)| format!("{name} ({ip})")),
                paused: app.paused(),
                input: format!("{status:?} {message}").trim().to_ascii_lowercase(),
                addresses: network::interfaces(app.interface.as_deref())
                    .iter()
                    .map(|i| format!("http://{}:{port} ({})", i.ip, i.name))
                    .collect(),
                code: app.pairing.current().map(|c| Code {
                    seconds: c
                        .expires
                        .saturating_duration_since(std::time::Instant::now())
                        .as_secs(),
                    token: c.token,
                    pin: c.pin,
                }),
                input_state: Some(state),
                name: app.name.clone(),
            }
        }
        Request::Panic => {
            app.panic().await;
            Reply::Done
        }
        Request::Resume => {
            app.resume().await;
            Reply::Done
        }
        Request::Devices => Reply::Devices {
            devices: app
                .pairing
                .devices()
                .into_iter()
                .map(|d| DeviceInfo {
                    id: d.id,
                    name: d.name,
                    paired_at: d.paired_at,
                })
                .collect(),
        },
        Request::Remove { id } => match app.remove_device(&id) {
            Ok(true) => Reply::Done,
            Ok(false) => Reply::Error {
                message: format!("no paired device has the id {id}"),
            },
            Err(e) => Reply::Error {
                message: format!("{e:#}"),
            },
        },
    }
}

pub async fn request(path: &Path, request: &Request) -> Result<Reply> {
    let mut stream = transport::connect(path)
        .await
        .context("remcon is not running; start it with `remcon`")?;
    stream
        .write_all(format!("{}\n", serde_json::to_string(request)?).as_bytes())
        .await?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).await?;
    match serde_json::from_str(&line).context("remcon did not answer")? {
        Reply::Error { message } => bail!(message),
        reply => Ok(reply),
    }
}
