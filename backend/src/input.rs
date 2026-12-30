//! Native input, applied strictly in order by one dedicated thread.

use std::collections::VecDeque;

use tokio::sync::{mpsc, watch};

use crate::{
    config::BackendChoice,
    keys,
    protocol::{Button, InputState, InputStatus, MediaAction},
};

#[cfg_attr(windows, path = "input/windows.rs")]
mod native;
#[cfg(target_os = "linux")]
mod portal;

/// Wheel units per notch, as in the Linux high-resolution scroll events.
pub const NOTCH: f64 = 120.0;

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Move { dx: f64, dy: f64 },
    Scroll { dx: f64, dy: f64, finish: bool },
    Button { button: Button, pressed: bool },
    Click { button: Button, count: u8 },
    Key { code: u16, pressed: bool },
    Combo(Vec<u16>),
    Zoom(i32),
    Text(String),
    ReleaseAll,
}

#[derive(Debug)]
enum Message {
    /// A phone took control. Anything the previous one held is released.
    Begin(u64),
    End(u64),
    Input(u64, Command),
    Retry,
    /// Release everything no matter who holds it.
    Reset,
    Shutdown(tokio::sync::oneshot::Sender<()>),
}

/// Stores the portal's restore token between runs.
pub trait TokenStore: Send + Sync + 'static {
    fn load(&self) -> Option<String>;
    fn store(&self, token: Option<String>);
}

#[derive(Clone)]
pub struct InputHandle {
    tx: mpsc::Sender<Message>,
    state: watch::Receiver<InputState>,
}

impl InputHandle {
    pub async fn begin(&self, session: u64) {
        let _ = self.tx.send(Message::Begin(session)).await;
    }
    pub async fn end(&self, session: u64) {
        let _ = self.tx.send(Message::End(session)).await;
    }
    pub async fn send(&self, session: u64, command: Command) {
        let _ = self.tx.send(Message::Input(session, command)).await;
    }
    pub async fn retry(&self) {
        let _ = self.tx.send(Message::Retry).await;
    }
    pub async fn reset(&self) {
        let _ = self.tx.send(Message::Reset).await;
    }
    /// Release everything and wait until it has been done.
    pub async fn shutdown(&self) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        if self.tx.send(Message::Shutdown(tx)).await.is_ok() {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(1), rx).await;
        }
    }
    pub fn state(&self) -> watch::Receiver<InputState> {
        self.state.clone()
    }
}

pub fn media_key(action: MediaAction) -> u16 {
    let name = match action {
        MediaAction::PlayPause => "PLAYPAUSE",
        MediaAction::Next => "NEXTSONG",
        MediaAction::Previous => "PREVIOUSSONG",
        MediaAction::Stop => "STOPCD",
        MediaAction::VolumeUp => "VOLUMEUP",
        MediaAction::VolumeDown => "VOLUMEDOWN",
        MediaAction::Mute => "MUTE",
    };
    keys::code(name).expect("built-in key")
}

/// The desktop environment, as in `XDG_CURRENT_DESKTOP`.
pub fn desktop() -> String {
    std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default()
}

/// Turn `Auto` into a concrete backend for the running session.
pub fn resolve(choice: BackendChoice) -> BackendChoice {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    match choice {
        BackendChoice::Auto => detect(wayland, &desktop()),
        other => other,
    }
}

fn detect(wayland: bool, desktop: &str) -> BackendChoice {
    if !wayland {
        // On Windows this is SendInput.
        return BackendChoice::X11;
    }
    let desktop = desktop.to_ascii_lowercase();
    let wlroots = [
        "sway", "hyprland", "river", "wlroots", "wayfire", "labwc", "niri",
    ];
    if wlroots.iter().any(|d| desktop.contains(d)) {
        BackendChoice::Wlroots
    } else {
        BackendChoice::Portal
    }
}

pub fn spawn(choice: BackendChoice, tokens: impl TokenStore) -> anyhow::Result<InputHandle> {
    let (tx, rx) = mpsc::channel(1024);
    let (state_tx, state) = watch::channel(InputState {
        status: InputStatus::Pending,
        message: "Starting input control".into(),
    });
    std::thread::Builder::new()
        .name("input".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("input runtime starts");
            runtime.block_on(run(resolve(choice), rx, state_tx, tokens));
        })?;
    Ok(InputHandle { tx, state })
}

enum Backend {
    #[cfg(target_os = "linux")]
    Portal(portal::Portal),
    Native(Box<native::Native>),
    DryRun,
}

impl Backend {
    #[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
    async fn open(choice: BackendChoice, tokens: &impl TokenStore) -> anyhow::Result<Self> {
        match choice {
            BackendChoice::DryRun => Ok(Self::DryRun),
            #[cfg(target_os = "linux")]
            BackendChoice::Portal => portal::Portal::open(tokens).await.map(Self::Portal),
            other => native::Native::open(other).map(|n| Self::Native(Box::new(n))),
        }
    }

    async fn motion(&mut self, dx: f64, dy: f64) -> anyhow::Result<()> {
        match self {
            #[cfg(target_os = "linux")]
            Self::Portal(p) => p.motion(dx, dy).await,
            Self::Native(n) => n.motion(dx, dy),
            Self::DryRun => log(format_args!("move {dx:.2} {dy:.2}")),
        }
    }

    async fn scroll(&mut self, dx: f64, dy: f64, finish: bool) -> anyhow::Result<()> {
        match self {
            #[cfg(target_os = "linux")]
            Self::Portal(p) => p.scroll(dx, dy, finish).await,
            Self::Native(n) => n.scroll(dx, dy, finish),
            Self::DryRun => log(format_args!("scroll {dx:.2} {dy:.2} finish={finish}")),
        }
    }

    async fn button(&mut self, button: Button, pressed: bool) -> anyhow::Result<()> {
        match self {
            #[cfg(target_os = "linux")]
            Self::Portal(p) => p.button(button, pressed).await,
            Self::Native(n) => n.button(button, pressed),
            Self::DryRun => log(format_args!("button {button:?} pressed={pressed}")),
        }
    }

    async fn key(&mut self, code: u16, pressed: bool) -> anyhow::Result<()> {
        match self {
            #[cfg(target_os = "linux")]
            Self::Portal(p) => p.key(code, pressed).await,
            Self::Native(n) => n.key(code, pressed),
            Self::DryRun => log(format_args!("key {code} pressed={pressed}")),
        }
    }

    async fn text(&mut self, text: &str) -> anyhow::Result<()> {
        match self {
            #[cfg(target_os = "linux")]
            Self::Portal(p) => p.text(text).await,
            Self::Native(n) => n.text(text),
            // Typed text may be private, so only its length is logged.
            Self::DryRun => log(format_args!("text of {} characters", text.chars().count())),
        }
    }

    /// Resolves when the desktop ends our permission. Never resolves for other backends.
    async fn closed(&mut self) {
        match self {
            #[cfg(target_os = "linux")]
            Self::Portal(p) => p.closed().await,
            _ => std::future::pending().await,
        }
    }
}

/// Carries the fraction lost to integer APIs over to the next event.
#[derive(Default)]
struct Remainder(f64);

impl Remainder {
    fn take(&mut self, amount: f64) -> i32 {
        self.0 += amount;
        let whole = self.0.trunc();
        self.0 -= whole;
        whole as i32
    }
}

fn log(what: std::fmt::Arguments<'_>) -> anyhow::Result<()> {
    tracing::info!(target: "remcon::dry_run", "{what}");
    Ok(())
}

/// Tracks what is pressed, so a lost connection can never leave something stuck.
#[derive(Default)]
struct Held {
    keys: Vec<u16>,
    buttons: Vec<Button>,
}

fn set<T: PartialEq>(held: &mut Vec<T>, item: T, pressed: bool) -> bool {
    match (held.iter().position(|h| *h == item), pressed) {
        (None, true) => {
            held.push(item);
            true
        }
        (Some(i), false) => {
            held.remove(i);
            true
        }
        _ => false,
    }
}

struct Controller {
    backend: Backend,
    held: Held,
}

impl Controller {
    async fn key(&mut self, code: u16, pressed: bool) -> anyhow::Result<()> {
        if set(&mut self.held.keys, code, pressed) {
            self.backend.key(code, pressed).await?;
        }
        Ok(())
    }

    async fn button(&mut self, button: Button, pressed: bool) -> anyhow::Result<()> {
        if set(&mut self.held.buttons, button, pressed) {
            self.backend.button(button, pressed).await?;
        }
        Ok(())
    }

    async fn release_all(&mut self) -> anyhow::Result<()> {
        // Last pressed is released first, so modifiers outlive the keys they modify.
        while let Some(button) = self.held.buttons.pop() {
            self.backend.button(button, false).await?;
        }
        while let Some(code) = self.held.keys.pop() {
            self.backend.key(code, false).await?;
        }
        Ok(())
    }

    /// Press what is not already held, run nothing else, and release only what we pressed.
    async fn combo(&mut self, codes: &[u16]) -> anyhow::Result<()> {
        let mut pressed = Vec::with_capacity(codes.len());
        for &code in codes {
            if !self.held.keys.contains(&code) {
                self.key(code, true).await?;
                pressed.push(code);
            }
        }
        for code in pressed.into_iter().rev() {
            self.key(code, false).await?;
        }
        Ok(())
    }

    async fn apply(&mut self, command: Command) -> anyhow::Result<()> {
        match command {
            Command::Move { dx, dy } => self.backend.motion(dx, dy).await,
            Command::Scroll { dx, dy, finish } => self.backend.scroll(dx, dy, finish).await,
            Command::Button { button, pressed } => self.button(button, pressed).await,
            Command::Click { button, count } => {
                // A click ends a hold of the same button, for example click lock.
                self.button(button, false).await?;
                for _ in 0..count {
                    self.button(button, true).await?;
                    self.button(button, false).await?;
                }
                Ok(())
            }
            Command::Key { code, pressed } => self.key(code, pressed).await,
            Command::Combo(codes) => self.combo(&codes).await,
            Command::Zoom(steps) => {
                let ours = !self.held.keys.contains(&keys::CTRL);
                if ours {
                    self.key(keys::CTRL, true).await?;
                }
                self.backend
                    .scroll(0.0, -f64::from(steps) * NOTCH, true)
                    .await?;
                if ours {
                    self.key(keys::CTRL, false).await?;
                }
                Ok(())
            }
            Command::Text(text) => self.backend.text(&text).await,
            Command::ReleaseAll => self.release_all().await,
        }
    }
}

/// Merge `next` into `last` when that cannot change the result, so a burst of
/// movement costs one native call and never falls behind the finger.
fn merge(last: &mut Command, next: &Command) -> bool {
    match (last, next) {
        (Command::Move { dx, dy }, Command::Move { dx: x, dy: y }) => {
            *dx += x;
            *dy += y;
            true
        }
        (
            Command::Scroll {
                dx,
                dy,
                finish: finish @ false,
            },
            Command::Scroll {
                dx: x,
                dy: y,
                finish: f,
            },
        ) => {
            *dx += x;
            *dy += y;
            *finish = *f;
            true
        }
        _ => false,
    }
}

async fn run(
    choice: BackendChoice,
    mut rx: mpsc::Receiver<Message>,
    state: watch::Sender<InputState>,
    tokens: impl TokenStore,
) {
    let publish = |status, message: String| {
        state.send_if_modified(|s| {
            let new = InputState { status, message };
            let changed = *s != new;
            *s = new;
            changed
        });
    };
    let mut session = None;
    let mut reopen_quietly = false;

    'open: loop {
        if choice == BackendChoice::Portal && (tokens.load().is_none() || !reopen_quietly) {
            publish(
                InputStatus::Pending,
                "Approve the remote control request on your laptop's screen".into(),
            );
        }
        let opened = {
            let opening = Backend::open(choice, &tokens);
            tokio::pin!(opening);
            loop {
                tokio::select! {
                    result = &mut opening => break result,
                    message = rx.recv() => match message {
                        Some(Message::Begin(id)) => session = Some(id),
                        Some(Message::End(id)) if session == Some(id) => session = None,
                        Some(Message::Shutdown(done)) => { let _ = done.send(()); return }
                        None => return,
                        // Input sent before permission is granted must not be replayed later.
                        _ => {}
                    }
                }
            }
        };
        let mut controller = match opened {
            Ok(backend) => {
                tracing::info!(backend = ?choice, "input control is ready");
                publish(InputStatus::Ready, String::new());
                Controller {
                    backend,
                    held: Held::default(),
                }
            }
            Err(e) => {
                tracing::error!("input control is unavailable: {e:#}");
                publish(InputStatus::Unavailable, format!("{e:#}"));
                reopen_quietly = false;
                // Never nag: ask again only when someone wants it.
                loop {
                    match rx.recv().await {
                        Some(Message::Retry) => continue 'open,
                        Some(Message::Begin(id)) => session = Some(id),
                        Some(Message::End(id)) if session == Some(id) => session = None,
                        Some(Message::Shutdown(done)) => {
                            let _ = done.send(());
                            return;
                        }
                        None => return,
                        _ => {}
                    }
                }
            }
        };

        let opened_at = std::time::Instant::now();
        let mut queue = VecDeque::new();
        let lost = loop {
            if queue.is_empty() {
                tokio::select! {
                    message = rx.recv() => match message {
                        Some(m) => queue.push_back(m),
                        None => { let _ = controller.release_all().await; return }
                    },
                    () = controller.backend.closed() => {
                        break "the desktop ended remote control".to_owned();
                    }
                }
            }
            while let Ok(m) = rx.try_recv() {
                queue.push_back(m);
            }
            let result = match queue.pop_front().expect("queue is not empty") {
                Message::Begin(id) => {
                    session = Some(id);
                    controller.release_all().await
                }
                Message::End(id) if session == Some(id) => {
                    session = None;
                    controller.release_all().await
                }
                Message::Input(id, mut command) if session == Some(id) => {
                    while let Some(Message::Input(next_id, next)) = queue.front() {
                        if *next_id != id || !merge(&mut command, next) {
                            break;
                        }
                        queue.pop_front();
                    }
                    controller.apply(command).await
                }
                Message::Reset => {
                    session = None;
                    controller.release_all().await
                }
                Message::Shutdown(done) => {
                    let _ = controller.release_all().await;
                    let _ = done.send(());
                    return;
                }
                Message::End(_) | Message::Input(..) | Message::Retry => Ok(()),
            };
            if let Err(e) = result {
                break format!("{e:#}");
            }
        };

        tracing::warn!("input control was lost: {lost}");
        let _ = controller.release_all().await;
        publish(
            InputStatus::Unavailable,
            format!("Input control was lost: {lost}"),
        );
        // If the user stopped it from the desktop, wait to be asked. A session that
        // worked for a while and then broke is reopened once on its own.
        if opened_at.elapsed() < std::time::Duration::from_secs(10)
            || lost == "the desktop ended remote control"
        {
            loop {
                match rx.recv().await {
                    Some(Message::Retry) => break,
                    Some(Message::Begin(id)) => session = Some(id),
                    Some(Message::End(id)) if session == Some(id) => session = None,
                    Some(Message::Shutdown(done)) => {
                        let _ = done.send(());
                        return;
                    }
                    None => return,
                    _ => {}
                }
            }
        }
        reopen_quietly = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_movement_is_not_lost() {
        let mut r = Remainder::default();
        assert_eq!((0..12).map(|_| r.take(0.25)).sum::<i32>(), 3);
        let mut r = Remainder::default();
        assert_eq!((0..10).map(|_| r.take(-0.25)).sum::<i32>(), -2);
    }

    #[test]
    fn detects_the_backend() {
        assert_eq!(detect(false, "KDE"), BackendChoice::X11);
        assert_eq!(detect(true, "KDE"), BackendChoice::Portal);
        assert_eq!(detect(true, "ubuntu:GNOME"), BackendChoice::Portal);
        assert_eq!(detect(true, "Hyprland"), BackendChoice::Wlroots);
    }

    #[test]
    fn movement_is_summed_without_loss() {
        let mut last = Command::Move { dx: 1.5, dy: 0.0 };
        assert!(merge(&mut last, &Command::Move { dx: 2.0, dy: -1.0 }));
        assert_eq!(last, Command::Move { dx: 3.5, dy: -1.0 });
        // A press in between must keep its place.
        assert!(!merge(
            &mut last,
            &Command::Button {
                button: Button::Left,
                pressed: true
            }
        ));
        // Nothing may be added to a finished scroll.
        let mut done = Command::Scroll {
            dx: 0.0,
            dy: 1.0,
            finish: true,
        };
        assert!(!merge(
            &mut done,
            &Command::Scroll {
                dx: 0.0,
                dy: 1.0,
                finish: false
            }
        ));
    }

    #[tokio::test]
    async fn held_input_is_tracked_and_released() {
        let mut c = Controller {
            backend: Backend::DryRun,
            held: Held::default(),
        };
        c.apply(Command::Key {
            code: keys::CTRL,
            pressed: true,
        })
        .await
        .unwrap();
        c.apply(Command::Button {
            button: Button::Left,
            pressed: true,
        })
        .await
        .unwrap();
        // A shortcut must not release a modifier the user is holding.
        c.apply(Command::Combo(vec![keys::CTRL, 46])).await.unwrap();
        c.apply(Command::Zoom(1)).await.unwrap();
        assert_eq!(c.held.keys, [keys::CTRL]);
        assert_eq!(c.held.buttons, [Button::Left]);
        c.apply(Command::ReleaseAll).await.unwrap();
        assert!(c.held.keys.is_empty() && c.held.buttons.is_empty());
    }
}
