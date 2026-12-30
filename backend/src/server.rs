//! HTTP and WebSocket server: one authenticated phone controls the laptop at a time.

use std::{
    collections::HashSet,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use axum::{
    Json, Router,
    extract::{
        ConnectInfo, Request, State,
        ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
    serve::ListenerExt,
};
use tokio::{
    net::TcpListener,
    sync::{Semaphore, oneshot},
    time::timeout,
};

use crate::{
    config::{Action, ActionKind},
    input::{Command, InputHandle, media_key},
    keys, network,
    pairing::{Authenticated, Pairing},
    protocol::{
        self, ActionInfo, Button, ClientEvent, ErrorCode, InputStatus, MAX_FRAME_BYTES,
        PROTOCOL_VERSION, ProtocolError, ServerEvent,
    },
    security::{RateLimiter, origin_allowed, random_id},
};

/// Time allowed to authenticate after connecting.
const AUTH_TIMEOUT: Duration = Duration::from_secs(10);
/// Silence after which a connection counts as lost.
const IDLE_TIMEOUT: Duration = Duration::from_secs(10);
/// Silence after which held buttons and keys are released. Phones ping twice a
/// second while holding something.
const HELD_TIMEOUT: Duration = Duration::from_secs(2);
const SEND_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_UNAUTHENTICATED: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kick {
    /// Another phone took over.
    Replaced,
    Panic,
    /// The device was unpaired.
    Removed,
    Shutdown,
}

impl Kick {
    fn frame(self) -> (u16, &'static str) {
        match self {
            Self::Replaced => (4001, "another phone took over"),
            Self::Panic => (4002, "remote control was stopped"),
            Self::Removed => (4003, "this phone was unpaired"),
            Self::Shutdown => (1001, "the server is shutting down"),
        }
    }
}

struct Active {
    session: u64,
    device_id: String,
    device_name: String,
    peer: IpAddr,
    kick: oneshot::Sender<Kick>,
}

pub struct App {
    pub name: String,
    pub server_id: String,
    pub pairing: Arc<Pairing>,
    pub input: InputHandle,
    pub interface: Option<String>,
    pub max_events_per_second: u32,
    actions: Vec<Action>,
    action_infos: Vec<ActionInfo>,
    active: Mutex<Option<Active>>,
    paused: AtomicBool,
    sessions: AtomicU64,
    unauthenticated: Semaphore,
}

impl App {
    pub fn new(
        name: String,
        pairing: Arc<Pairing>,
        input: InputHandle,
        actions: Vec<Action>,
        interface: Option<String>,
        max_events_per_second: u32,
    ) -> Self {
        Self {
            name,
            server_id: pairing.server_id(),
            pairing,
            input,
            interface,
            max_events_per_second: max_events_per_second.max(30),
            action_infos: actions.iter().map(|a| a.info.clone()).collect(),
            actions,
            active: Mutex::new(None),
            paused: AtomicBool::new(false),
            sessions: AtomicU64::new(1),
            unauthenticated: Semaphore::new(MAX_UNAUTHENTICATED),
        }
    }

    fn active(&self) -> std::sync::MutexGuard<'_, Option<Active>> {
        self.active.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn kick(&self, reason: Kick) {
        if let Some(active) = self.active().take() {
            let _ = active.kick.send(reason);
        }
    }

    /// Name and address of the phone in control.
    pub fn connected(&self) -> Option<(String, IpAddr)> {
        self.active()
            .as_ref()
            .map(|a| (a.device_name.clone(), a.peer))
    }

    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    /// Emergency stop: release everything, disconnect, and refuse control.
    pub async fn panic(&self) {
        self.paused.store(true, Ordering::SeqCst);
        self.pairing.close();
        self.kick(Kick::Panic);
        self.input.reset().await;
        tracing::warn!("remote control stopped; `remcon resume` allows it again");
    }

    pub async fn resume(&self) {
        if self.paused.swap(false, Ordering::SeqCst) {
            tracing::info!("remote control allowed again");
        }
        self.input.retry().await;
    }

    pub fn remove_device(&self, id: &str) -> Result<bool> {
        let removed = self.pairing.remove_device(id)?;
        let is_active = self.active().as_ref().is_some_and(|a| a.device_id == id);
        if removed && is_active {
            self.kick(Kick::Removed);
        }
        Ok(removed)
    }

    pub async fn shutdown(&self) {
        self.kick(Kick::Shutdown);
        self.input.shutdown().await;
    }
}

pub async fn bind(port: u16) -> Result<TcpListener> {
    // IPv4 only: laptops often hold public IPv6 addresses.
    TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))
        .await
        .with_context(|| {
            format!("cannot use port {port}; another program has it, perhaps remcon itself")
        })
}

pub async fn serve(app: Arc<App>, listener: TcpListener) -> Result<()> {
    let router = Router::new()
        .route("/ws", get(upgrade))
        .route("/health", get(health))
        .fallback(asset)
        .layer(middleware::from_fn_with_state(app.clone(), local_only))
        .with_state(app);
    let listener = listener.tap_io(|stream| {
        // Without this, small movement packets wait to be batched.
        if let Err(e) = stream.set_nodelay(true) {
            tracing::debug!("cannot disable packet batching: {e}");
        }
    });
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}

async fn local_only(
    State(app): State<Arc<App>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    // Read live, so a hotspot joined a moment ago works at once.
    if !network::peer_allowed(peer.ip(), &network::interfaces(app.interface.as_deref())) {
        tracing::warn!(%peer, "refused a connection from outside the local network and Tailscale");
        return (
            StatusCode::FORBIDDEN,
            "remcon only accepts devices on the local network or your Tailscale network\n",
        )
            .into_response();
    }
    next.run(request).await
}

async fn health(State(app): State<Arc<App>>) -> impl IntoResponse {
    Json(serde_json::json!({
        "app": "remcon",
        "protocol": PROTOCOL_VERSION,
        "server_id": app.server_id,
        "name": app.name,
    }))
}

#[derive(rust_embed::RustEmbed)]
#[folder = "../frontend/web"]
struct Assets;

async fn asset(uri: Uri) -> Response {
    let path = match uri.path().trim_start_matches('/') {
        "" => "index.html",
        path => path,
    };
    let Some(file) = Assets::get(path) else {
        return (StatusCode::NOT_FOUND, "not found\n").into_response();
    };
    let mut response = file.data.into_owned().into_response();
    let headers = response.headers_mut();
    if let Ok(mime) = HeaderValue::from_str(file.metadata.mimetype()) {
        headers.insert(header::CONTENT_TYPE, mime);
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; connect-src 'self' ws:; img-src 'self' data:; \
             style-src 'self' 'unsafe-inline'; base-uri 'none'; frame-ancestors 'none'",
        ),
    );
    response
}

async fn upgrade(
    State(app): State<Arc<App>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let header = |name| {
        headers
            .get(name)
            .and_then(|v: &HeaderValue| v.to_str().ok())
    };
    if !origin_allowed(header(header::ORIGIN), header(header::HOST)) {
        tracing::warn!(%peer, "refused a WebSocket opened by another website");
        return StatusCode::FORBIDDEN.into_response();
    }
    ws.max_message_size(MAX_FRAME_BYTES)
        .max_frame_size(MAX_FRAME_BYTES)
        .on_upgrade(move |socket| async move {
            let mut connection = Connection {
                socket,
                peer: peer.ip(),
            };
            if let Err(e) = connection.run(&app).await {
                tracing::debug!(%peer, "connection ended: {e:#}");
            }
        })
}

struct Connection {
    socket: WebSocket,
    peer: IpAddr,
}

impl Connection {
    async fn send(&mut self, event: &ServerEvent<'_>) -> Result<()> {
        timeout(
            SEND_TIMEOUT,
            self.socket.send(Message::Text(event.to_json().into())),
        )
        .await
        .context("the phone stopped receiving")??;
        Ok(())
    }

    async fn error(&mut self, error: &ProtocolError) -> Result<()> {
        self.send(&ServerEvent::Error {
            code: error.code,
            message: &error.message,
            seq: error.seq,
            retry_after: None,
        })
        .await
    }

    async fn close(&mut self, code: u16, reason: &'static str) {
        let frame = CloseFrame {
            code,
            reason: reason.into(),
        };
        let _ = timeout(SEND_TIMEOUT, self.socket.send(Message::Close(Some(frame)))).await;
    }

    /// The next text frame, or `None` once the phone is gone.
    async fn receive(&mut self) -> Result<Option<axum::extract::ws::Utf8Bytes>> {
        loop {
            match self.socket.recv().await {
                Some(Ok(Message::Text(text))) => return Ok(Some(text)),
                Some(Ok(Message::Close(_))) | None => return Ok(None),
                Some(Ok(Message::Binary(_))) => anyhow::bail!("binary frames are not used"),
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(e.into()),
            }
        }
    }

    async fn run(&mut self, app: &App) -> Result<()> {
        let authenticated = {
            let Ok(_permit) = app.unauthenticated.try_acquire() else {
                self.error(&ProtocolError::new(ErrorCode::Busy, "too many connections"))
                    .await?;
                return Ok(());
            };
            if app.paused() {
                self.error(&ProtocolError::new(
                    ErrorCode::Paused,
                    "remote control is stopped; run `remcon resume` on the laptop",
                ))
                .await?;
                self.close(Kick::Panic.frame().0, Kick::Panic.frame().1)
                    .await;
                return Ok(());
            }
            match timeout(AUTH_TIMEOUT, self.authenticate(app)).await {
                Ok(result) => match result? {
                    Some(a) => a,
                    None => return Ok(()),
                },
                Err(_) => {
                    self.close(4004, "authentication took too long").await;
                    return Ok(());
                }
            }
        };

        let session = app.sessions.fetch_add(1, Ordering::Relaxed);
        let (kick_tx, kick_rx) = oneshot::channel();
        let previous = app.active().replace(Active {
            session,
            device_id: authenticated.device_id,
            device_name: authenticated.device_name.clone(),
            peer: self.peer,
            kick: kick_tx,
        });
        if let Some(previous) = previous {
            let _ = previous.kick.send(Kick::Replaced);
        }
        // A panic may have happened while we were authenticating.
        if app.paused() {
            app.kick(Kick::Panic);
        }
        tracing::info!(peer = %self.peer, "{} connected", authenticated.device_name);

        app.input.begin(session).await;
        let result = self
            .control(app, session, &authenticated.server_proof, kick_rx)
            .await;
        // Runs however the loop ended, so nothing stays pressed.
        app.input.end(session).await;

        {
            let mut active = app.active();
            if active.as_ref().is_some_and(|a| a.session == session) {
                *active = None;
            }
        }
        tracing::info!("{} disconnected", authenticated.device_name);
        result
    }

    async fn authenticate(&mut self, app: &App) -> Result<Option<Authenticated>> {
        let nonce = random_id(18);
        self.send(&ServerEvent::Hello {
            protocol: PROTOCOL_VERSION,
            server_id: &app.server_id,
            name: &app.name,
            nonce: &nonce,
            pairing_open: app.pairing.current().is_some(),
        })
        .await?;
        let Some(text) = self.receive().await? else {
            return Ok(None);
        };
        let result = match protocol::parse(&text) {
            Ok((
                _,
                ClientEvent::Auth {
                    device_id,
                    client_nonce,
                    proof,
                },
            )) => app
                .pairing
                .authenticate(self.peer, &device_id, &nonce, &client_nonce, &proof),
            Ok((
                _,
                ClientEvent::Pair {
                    method,
                    device_name,
                    client_nonce,
                    proof,
                },
            )) => {
                let result = app.pairing.pair(
                    self.peer,
                    method,
                    &device_name,
                    &nonce,
                    &client_nonce,
                    &proof,
                );
                if let Ok(a) = &result {
                    tracing::info!(peer = %self.peer, "paired with {}", a.device_name);
                    self.send(&ServerEvent::Paired {
                        device_id: &a.device_id,
                        proof: &a.server_proof,
                    })
                    .await?;
                }
                result
            }
            Ok(_) => Err(ProtocolError::new(
                ErrorCode::NotAuthenticated,
                "authenticate or pair before sending input",
            )),
            Err(e) => Err(e),
        };
        match result {
            Ok(authenticated) => Ok(Some(authenticated)),
            Err(e) => {
                tracing::warn!(peer = %self.peer, "authentication refused: {}", e.message);
                self.error(&e).await?;
                self.close(4005, "authentication refused").await;
                Ok(None)
            }
        }
    }

    async fn control(
        &mut self,
        app: &App,
        session: u64,
        server_proof: &str,
        mut kick: oneshot::Receiver<Kick>,
    ) -> Result<()> {
        let mut input_state = app.input.state();
        let current = input_state.borrow_and_update().clone();
        let away = network::interfaces(app.interface.as_deref())
            .into_iter()
            .find(network::Interface::is_tailscale)
            .map(|i| i.ip);
        self.send(&ServerEvent::Welcome {
            name: &app.name,
            proof: server_proof,
            actions: &app.action_infos,
            input: &current,
            away,
        })
        .await?;

        let now = Instant::now();
        let rate = f64::from(app.max_events_per_second);
        let mut limiter = RateLimiter::new(rate, rate, now);
        // Well beyond anything a working phone sends, even after a network stall.
        let mut flood = RateLimiter::new(rate * 4.0, rate * 8.0, now);
        let mut quiet_until = now;
        let mut last_seq = None;
        let mut last_heard = now;
        let mut held: HashSet<Held> = HashSet::new();

        loop {
            let limit = if held.is_empty() {
                IDLE_TIMEOUT
            } else {
                HELD_TIMEOUT
            };
            let text = tokio::select! {
                biased;
                reason = &mut kick => {
                    let (code, message) = reason.unwrap_or(Kick::Shutdown).frame();
                    self.close(code, message).await;
                    return Ok(());
                }
                changed = input_state.changed() => {
                    changed.context("input control stopped")?;
                    let state = input_state.borrow_and_update().clone();
                    self.send(&ServerEvent::InputState { input: &state }).await?;
                    continue;
                }
                received = self.receive() => match received? {
                    Some(text) => text,
                    None => return Ok(()),
                },
                () = tokio::time::sleep_until((last_heard + limit).into()) => {
                    if held.is_empty() {
                        self.close(4006, "the phone went silent").await;
                        anyhow::bail!("no heartbeat");
                    }
                    held.clear();
                    app.input.send(session, Command::ReleaseAll).await;
                    self.error(&ProtocolError::new(
                        ErrorCode::HeldReleased,
                        "held buttons were released because the connection stalled",
                    ))
                    .await?;
                    continue;
                }
            };

            let now = Instant::now();
            last_heard = now;
            if !flood.allow(now) {
                self.close(4007, "too many events").await;
                anyhow::bail!("event flood");
            }
            let outcome = match protocol::parse(&text) {
                Err(e) => Err(e),
                Ok((seq, _)) if seq.is_some() && seq <= last_seq => {
                    let mut e = ProtocolError::new(
                        ErrorCode::StaleSequence,
                        "sequence numbers must increase",
                    );
                    e.seq = seq;
                    Err(e)
                }
                Ok((seq, event)) => {
                    last_seq = seq.or(last_seq);
                    if let ClientEvent::Ping { t } = event {
                        self.send(&ServerEvent::Pong { t }).await?;
                        continue;
                    }
                    // Releases always pass: dropping one would leave a key stuck.
                    let release = matches!(
                        event,
                        ClientEvent::ButtonUp { .. }
                            | ClientEvent::KeyUp { .. }
                            | ClientEvent::ReleaseAll
                            | ClientEvent::Panic
                    );
                    if release || limiter.allow(now) {
                        self.handle(app, session, event, &mut held)
                            .await
                            .map_err(|mut e| {
                                e.seq = seq;
                                e
                            })
                    } else {
                        Err(ProtocolError {
                            code: ErrorCode::RateLimited,
                            message: "too many events; some were dropped".into(),
                            seq,
                        })
                    }
                }
            };
            if let Err(e) = outcome {
                // Movement can fail hundreds of times a second for the same reason.
                let repetitive =
                    matches!(e.code, ErrorCode::RateLimited | ErrorCode::InputUnavailable);
                if !repetitive || now >= quiet_until {
                    if repetitive {
                        quiet_until = now + Duration::from_secs(1);
                    }
                    self.error(&e).await?;
                }
            }
        }
    }

    async fn handle(
        &mut self,
        app: &App,
        session: u64,
        event: ClientEvent,
        held: &mut HashSet<Held>,
    ) -> Result<(), ProtocolError> {
        match event {
            ClientEvent::Panic => {
                app.panic().await;
                return Ok(());
            }
            ClientEvent::RetryInput => {
                app.input.retry().await;
                return Ok(());
            }
            ClientEvent::Action { ref id } => {
                let action = app
                    .actions
                    .iter()
                    .find(|a| &a.info.id == id)
                    .ok_or_else(|| {
                        ProtocolError::new(
                            ErrorCode::UnknownAction,
                            "the laptop has no such action",
                        )
                    })?;
                if let ActionKind::Command(command) = &action.kind {
                    return run_program(&action.info.label, command);
                }
            }
            _ => {}
        }
        if app.input.state().borrow().status != InputStatus::Ready {
            return Err(ProtocolError::new(
                ErrorCode::InputUnavailable,
                "the laptop is not accepting input yet",
            ));
        }
        let code = |name: &str| keys::code(name).expect("validated by the parser");
        let command = match event {
            ClientEvent::Move { dx, dy } => Command::Move { dx, dy },
            ClientEvent::Scroll { dx, dy, finish } => Command::Scroll { dx, dy, finish },
            ClientEvent::Zoom { steps } => Command::Zoom(steps),
            ClientEvent::Click { button, count } => {
                held.remove(&Held::Button(button));
                Command::Click { button, count }
            }
            ClientEvent::ButtonDown { button } => {
                held.insert(Held::Button(button));
                Command::Button {
                    button,
                    pressed: true,
                }
            }
            ClientEvent::ButtonUp { button } => {
                held.remove(&Held::Button(button));
                Command::Button {
                    button,
                    pressed: false,
                }
            }
            ClientEvent::KeyDown { key } => {
                held.insert(Held::Key(code(&key)));
                Command::Key {
                    code: code(&key),
                    pressed: true,
                }
            }
            ClientEvent::KeyUp { key } => {
                held.remove(&Held::Key(code(&key)));
                Command::Key {
                    code: code(&key),
                    pressed: false,
                }
            }
            ClientEvent::Shortcut { keys } => {
                Command::Combo(keys.iter().map(|k| code(k)).collect())
            }
            ClientEvent::Text { text } => Command::Text(text),
            ClientEvent::Media { action } => Command::Combo(vec![media_key(action)]),
            ClientEvent::Action { id } => {
                let action = app.actions.iter().find(|a| a.info.id == id);
                match action.map(|a| &a.kind) {
                    Some(ActionKind::Keys(codes)) => Command::Combo(codes.clone()),
                    _ => return Ok(()),
                }
            }
            ClientEvent::ReleaseAll => {
                held.clear();
                Command::ReleaseAll
            }
            ClientEvent::Auth { .. } | ClientEvent::Pair { .. } => {
                return Err(ProtocolError::new(
                    ErrorCode::InvalidEvent,
                    "this connection is already authenticated",
                ));
            }
            ClientEvent::Ping { .. } | ClientEvent::RetryInput | ClientEvent::Panic => {
                return Ok(());
            }
        };
        app.input.send(session, command).await;
        Ok(())
    }
}

#[derive(PartialEq, Eq, Hash)]
enum Held {
    Key(u16),
    Button(Button),
}

/// Run a program from the laptop's own configuration. Phones can only name an action.
fn run_program(label: &str, command: &[String]) -> Result<(), ProtocolError> {
    let mut process = tokio::process::Command::new(&command[0]);
    #[cfg(windows)]
    process.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    let child = process
        .args(&command[1..])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    match child {
        Ok(mut child) => {
            let label = label.to_owned();
            tokio::spawn(async move {
                match child.wait().await {
                    Ok(status) if !status.success() => {
                        tracing::warn!("action {label:?} ended with {status}");
                    }
                    Err(e) => tracing::warn!("action {label:?} failed: {e}"),
                    Ok(_) => {}
                }
            });
            Ok(())
        }
        Err(e) => {
            tracing::warn!("cannot run action {label:?}: {e}");
            Err(ProtocolError::new(
                ErrorCode::ActionFailed,
                format!("{label} could not be started on the laptop"),
            ))
        }
    }
}
