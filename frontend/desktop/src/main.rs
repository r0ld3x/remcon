//! remcon's desktop window: runs the server and shows its pairing code, phones
//! and emergency stop. If a server is already running, it controls that one.
#![windows_subsystem = "windows"]

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex as StdMutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use clap::Parser;
use qrcode::{Color, EcLevel, QrCode};
use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Manager, RunEvent, State, WindowEvent,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::TrayIconBuilder,
};
use tauri_plugin_autostart::ManagerExt;
use tokio::sync::Mutex;

use remcon_server::{
    Options, Service,
    config::{Config, Paths},
    control::{self, DeviceInfo, Reply, Request},
    network::{self, Firewall},
    pairing_url,
    protocol::InputState,
    setup,
};

#[derive(Parser)]
#[command(name = "remcon-desktop", version, about = "remcon's desktop window")]
struct Cli {
    /// Start without showing the window
    #[arg(long)]
    hidden: bool,
    #[command(flatten)]
    options: Options,
}

enum Engine {
    Starting,
    Own(Service),
    /// Another remcon, started from a terminal or as a service.
    Elsewhere,
    Failed(String),
}

#[derive(Default, Serialize, Deserialize)]
struct Preferences {
    /// Closing the window keeps remcon running.
    background: bool,
}

struct Desktop {
    options: Options,
    engine: Mutex<Engine>,
    /// Loaded when the server starts, so a corrected file is picked up on retry.
    settings: StdMutex<Option<(Config, Paths)>>,
    firewall: Arc<StdMutex<HashMap<String, (Instant, Firewall)>>>,
    background: AtomicBool,
}

fn locked<T>(mutex: &StdMutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Desktop {
    fn settings(&self) -> Result<(Config, Paths)> {
        locked(&self.settings)
            .clone()
            .context("remcon has not started")
    }

    async fn start(&self) {
        let mut engine = self.engine.lock().await;
        if let Engine::Own(_) = *engine {
            return;
        }
        *engine = match self.options.clone().load() {
            Err(e) => Engine::Failed(format!("{e:#}")),
            Ok((config, paths)) => {
                *locked(&self.settings) = Some((config.clone(), paths.clone()));
                match Service::start(&config, &paths).await {
                    Ok(service) => {
                        // Nobody has paired yet, so a code is what they came for.
                        if service.app.pairing.devices().is_empty() {
                            service.app.pairing.open();
                        }
                        Engine::Own(service)
                    }
                    Err(e) => match control::request(&paths.socket, &Request::Status).await {
                        Ok(_) => Engine::Elsewhere,
                        Err(_) => Engine::Failed(format!("{e:#}")),
                    },
                }
            }
        };
        if let Engine::Failed(e) = &*engine {
            tracing::error!("{e}");
        }
    }

    async fn ask(&self, request: Request) -> Result<Reply> {
        let mut engine = self.engine.lock().await;
        let reply = match &*engine {
            Engine::Starting => anyhow::bail!("remcon is starting"),
            Engine::Failed(e) => anyhow::bail!(e.clone()),
            Engine::Own(service) => control::handle(&service.app, service.port, request).await,
            Engine::Elsewhere => {
                let socket = self.settings()?.1.socket;
                match control::request(&socket, &request).await {
                    Ok(reply) => reply,
                    // Still there, so the request itself was refused.
                    Err(e) if control::request(&socket, &Request::Status).await.is_ok() => {
                        return Err(e);
                    }
                    Err(_) => {
                        let message = "The other remcon was closed.".to_owned();
                        *engine = Engine::Failed(message.clone());
                        anyhow::bail!(message);
                    }
                }
            }
        };
        match reply {
            Reply::Error { message } => anyhow::bail!(message),
            reply => Ok(reply),
        }
    }

    async fn stop(&self) {
        let engine = std::mem::replace(&mut *self.engine.lock().await, Engine::Starting);
        if let Engine::Own(service) = engine {
            service.stop().await;
        }
    }

    /// Asking the firewall starts slow programs, so the window never waits for it:
    /// this gives the last known answer and looks again in the background.
    fn firewall(&self, port: u16, interface: &str) -> Firewall {
        let mut known = locked(&self.firewall);
        if let Some((at, result)) = known.get(interface)
            && at.elapsed() < Duration::from_secs(10)
        {
            return result.clone();
        }
        let last = known
            .get(interface)
            .map_or(Firewall::Unknown, |(_, result)| result.clone());
        known.insert(interface.to_owned(), (Instant::now(), last.clone()));
        drop(known);
        let (name, cache) = (interface.to_owned(), self.firewall.clone());
        tauri::async_runtime::spawn_blocking(move || {
            let result = network::firewall(port, &name);
            locked(&cache).insert(name, (Instant::now(), result));
        });
        last
    }

    fn preferences_file(&self) -> Result<PathBuf> {
        Ok(self.settings()?.1.state.with_file_name("desktop.json"))
    }
}

/// Everything the window shows.
#[derive(Serialize)]
struct Snapshot {
    name: String,
    elsewhere: bool,
    paused: bool,
    phone: Option<String>,
    input: Option<InputState>,
    addresses: Vec<String>,
    /// The Tailscale address, which works from any network.
    away: Option<String>,
    code: Option<CodeView>,
    devices: Vec<DeviceInfo>,
    /// The command that opens the port, when the firewall is known to block it.
    blocked: Option<String>,
    /// The same, when that cannot be known.
    hint: String,
    windows: bool,
    background: bool,
    autostart: bool,
}

#[derive(Serialize)]
struct CodeView {
    pin: String,
    seconds: u64,
    /// Modules per side, and one character per module, row by row.
    size: usize,
    modules: String,
}

type Answer<T> = std::result::Result<T, String>;

fn plain<T>(result: Result<T>) -> Answer<T> {
    result.map_err(|e| format!("{e:#}"))
}

#[tauri::command]
async fn snapshot(handle: AppHandle, desktop: State<'_, Desktop>) -> Answer<Snapshot> {
    plain(take_snapshot(&handle, &desktop).await)
}

async fn take_snapshot(handle: &AppHandle, desktop: &Desktop) -> Result<Snapshot> {
    let Reply::Status {
        connected,
        paused,
        code,
        input_state,
        name,
        ..
    } = desktop.ask(Request::Status).await?
    else {
        anyhow::bail!("remcon gave an unexpected answer");
    };
    let Reply::Devices { devices } = desktop.ask(Request::Devices).await? else {
        anyhow::bail!("remcon gave an unexpected answer");
    };
    let config = desktop.settings()?.0;
    let interfaces = network::interfaces(config.interface.as_deref());
    let blocked = match interfaces.first() {
        Some(best) => match desktop.firewall(config.port, &best.name) {
            Firewall::Blocked(command) => Some(command),
            _ => None,
        },
        None => None,
    };
    let code = match (interfaces.first(), code) {
        (Some(best), Some(code)) => {
            let url = pairing_url(best.ip, config.port, &code.token);
            let qr = QrCode::with_error_correction_level(url, EcLevel::M)?;
            Some(CodeView {
                pin: code.pin,
                seconds: code.seconds,
                size: qr.width(),
                modules: qr
                    .to_colors()
                    .into_iter()
                    .map(|c| if c == Color::Dark { '1' } else { '0' })
                    .collect(),
            })
        }
        _ => None,
    };
    let address = |ip: std::net::Ipv4Addr| match config.port {
        // The phone assumes the usual port.
        remcon_server::config::DEFAULT_PORT => format!("{ip}"),
        port => format!("{ip}:{port}"),
    };
    Ok(Snapshot {
        name,
        elsewhere: matches!(*desktop.engine.lock().await, Engine::Elsewhere),
        paused,
        phone: connected,
        input: input_state,
        addresses: interfaces.iter().map(|i| address(i.ip)).collect(),
        away: interfaces
            .iter()
            .skip(1)
            .find(|i| i.is_tailscale())
            .map(|i| address(i.ip)),
        code,
        devices,
        blocked,
        hint: network::open_port_command(config.port),
        windows: cfg!(windows),
        background: desktop.background.load(Ordering::Relaxed),
        autostart: handle.autolaunch().is_enabled().unwrap_or(false),
    })
}

#[tauri::command]
async fn act(desktop: State<'_, Desktop>, request: Request) -> Answer<()> {
    plain(desktop.ask(request).await.map(|_| ()))
}

/// Open the port, after the system asks for the password.
#[tauri::command]
async fn open_firewall(desktop: State<'_, Desktop>) -> Answer<()> {
    let config = plain(desktop.settings())?.0;
    let interface = network::interfaces(config.interface.as_deref())
        .into_iter()
        .next()
        .map_or(String::new(), |i| i.name);
    let result =
        tauri::async_runtime::spawn_blocking(move || setup::open_firewall(config.port, &interface))
            .await;
    locked(&desktop.firewall).clear();
    plain(result.map_err(anyhow::Error::from).flatten())
}

#[tauri::command]
async fn retry(desktop: State<'_, Desktop>) -> Answer<()> {
    desktop.start().await;
    Ok(())
}

#[tauri::command]
async fn set_background(
    handle: AppHandle,
    desktop: State<'_, Desktop>,
    enabled: bool,
) -> Answer<()> {
    let save = || -> Result<()> {
        let file = desktop.preferences_file()?;
        let text = serde_json::to_string(&Preferences {
            background: enabled,
        })?;
        std::fs::write(&file, text).with_context(|| format!("cannot write {}", file.display()))
    };
    plain(save())?;
    desktop.background.store(enabled, Ordering::Relaxed);
    if enabled {
        let shown = handle.clone();
        let _ = handle.run_on_main_thread(move || show_tray(&shown));
    } else {
        let _ = handle.remove_tray_by_id(TRAY);
    }
    Ok(())
}

#[tauri::command]
async fn set_autostart(handle: AppHandle, enabled: bool) -> Answer<()> {
    let autostart = handle.autolaunch();
    let result = if enabled {
        autostart.enable()
    } else {
        autostart.disable()
    };
    result.map_err(|e| format!("cannot change the login settings: {e}"))
}

const TRAY: &str = "remcon";

fn show_window(handle: &AppHandle) {
    if let Some(window) = handle.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn show_tray(handle: &AppHandle) {
    if handle.tray_by_id(TRAY).is_some() {
        return;
    }
    let build = || -> tauri::Result<()> {
        let item = |id, text| MenuItem::with_id(handle, id, text, true, None::<&str>);
        let menu = Menu::with_items(
            handle,
            &[
                &item("show", "Open remcon")?,
                &item("panic", "Stop control")?,
                &item("resume", "Allow control")?,
                &PredefinedMenuItem::separator(handle)?,
                &item("quit", "Quit")?,
            ],
        )?;
        let mut tray = TrayIconBuilder::with_id(TRAY)
            .tooltip("remcon")
            .menu(&menu)
            .on_menu_event(|handle, event| {
                let request = match event.id.as_ref() {
                    "show" => return show_window(handle),
                    "quit" => return handle.exit(0),
                    "panic" => Request::Panic,
                    "resume" => Request::Resume,
                    _ => return,
                };
                let handle = handle.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = handle.state::<Desktop>().ask(request).await {
                        tracing::warn!("{e:#}");
                    }
                });
            });
        if let Some(icon) = handle.default_window_icon() {
            tray = tray.icon(icon.clone());
        }
        tray.build(handle).map(|_| ())
    };
    // The Linux tray library panics when the system does not have it. Opening
    // remcon again still brings the window back then.
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(build)) {
        Ok(Ok(())) => {}
        Ok(Err(e)) => tracing::warn!("no tray icon: {e}"),
        Err(_) => tracing::warn!("no tray icon: this system has no tray library"),
    }
}

fn main() {
    setup::run_helper();
    let cli = Cli::parse();
    // WebKit's GPU buffers leave the window blank with some drivers, NVIDIA's most
    // of all, and this window has nothing that needs them.
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        // SAFETY: no other thread has been started yet.
        unsafe { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1") };
    }
    // Desktops find the window's icon through the desktop file with this name.
    #[cfg(target_os = "linux")]
    glib::set_prgname(Some("dev.remcon.Server"));
    remcon_server::start_logging();
    #[cfg(target_os = "linux")]
    setup::register(true);
    let hidden = cli.hidden;
    let desktop = Desktop {
        options: cli.options,
        engine: Mutex::new(Engine::Starting),
        settings: StdMutex::new(None),
        firewall: Arc::default(),
        background: AtomicBool::new(false),
    };
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|handle, _, _| {
            show_window(handle);
        }))
        .plugin(tauri_plugin_autostart::init(
            Default::default(),
            Some(vec!["--hidden"]),
        ))
        .manage(desktop)
        .invoke_handler(tauri::generate_handler![
            snapshot,
            act,
            open_firewall,
            retry,
            set_background,
            set_autostart
        ])
        .setup(move |app| {
            let handle = app.handle().clone();
            let state = app.state::<Desktop>();
            tauri::async_runtime::block_on(state.start());
            let background = state
                .preferences_file()
                .ok()
                .and_then(|file| std::fs::read_to_string(file).ok())
                .and_then(|text| serde_json::from_str::<Preferences>(&text).ok())
                .is_some_and(|p| p.background);
            state.background.store(background, Ordering::Relaxed);
            if background || hidden {
                show_tray(&handle);
            }
            if !hidden {
                show_window(&handle);
            }
            tauri::async_runtime::spawn(async move {
                remcon_server::stop_signal().await;
                handle.exit(0);
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event
                && window.state::<Desktop>().background.load(Ordering::Relaxed)
            {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!())
        .expect("the window starts")
        .run(|handle, event| {
            if let RunEvent::Exit = event {
                // Never leave a key or button held down.
                tauri::async_runtime::block_on(handle.state::<Desktop>().stop());
            }
        });
}
