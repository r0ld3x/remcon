//! User configuration (`config.toml`) and machine-managed state (`state.json`).

use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::{keys, protocol::ActionInfo, security::random_id};

pub const DEFAULT_PORT: u16 = 47800;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum BackendChoice {
    /// Choose from the running desktop session.
    #[default]
    Auto,
    /// RemoteDesktop portal (KDE Plasma and GNOME on Wayland).
    Portal,
    /// Enigo through X11's XTEST extension.
    X11,
    /// Enigo through wlroots virtual input protocols (Sway, Hyprland, river).
    Wlroots,
    /// Log input instead of performing it.
    DryRun,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub port: u16,
    /// Name shown on the phone; the hostname when unset.
    pub name: Option<String>,
    /// Only use this network interface, for example "wlan0".
    pub interface: Option<String>,
    pub backend: BackendChoice,
    /// How long a new pairing code stays valid.
    pub pairing_minutes: u64,
    /// Most events accepted per second from one phone.
    pub max_events_per_second: u32,
    pub actions: BTreeMap<String, ActionConfig>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            name: None,
            interface: None,
            backend: BackendChoice::Auto,
            pairing_minutes: 10,
            max_events_per_second: 600,
            actions: BTreeMap::new(),
        }
    }
}

/// One system action: either a key combination or a program to run.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionConfig {
    pub label: Option<String>,
    #[serde(default)]
    pub keys: Vec<String>,
    #[serde(default)]
    pub command: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionKind {
    Keys(Vec<u16>),
    Command(Vec<String>),
}

#[derive(Debug, Clone)]
pub struct Action {
    pub info: ActionInfo,
    pub kind: ActionKind,
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let config: Self = match fs::read_to_string(path) {
            Ok(text) => {
                toml::from_str(&text).with_context(|| format!("cannot read {}", path.display()))?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        if config.port == 0 {
            bail!("port must not be 0");
        }
        Ok(config)
    }

    pub fn display_name(&self) -> String {
        self.name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(hostname)
    }

    /// Built-in actions for this desktop, with the user's changes applied.
    pub fn resolve_actions(&self, desktop: &str) -> Result<Vec<Action>> {
        let mut actions = Vec::new();
        for (id, label, default) in default_actions(desktop) {
            let custom = self.actions.get(id);
            let label = custom
                .and_then(|c| c.label.clone())
                .unwrap_or_else(|| label.to_owned());
            let kind = match custom {
                Some(c) if !c.keys.is_empty() || !c.command.is_empty() => action_kind(id, c)?,
                _ => default,
            };
            actions.push(Action {
                info: ActionInfo {
                    id: id.to_owned(),
                    label,
                },
                kind,
            });
        }
        for (id, custom) in &self.actions {
            if !actions.iter().any(|a| &a.info.id == id) {
                let label = custom.label.clone().unwrap_or_else(|| id.clone());
                let info = ActionInfo {
                    id: id.clone(),
                    label,
                };
                actions.push(Action {
                    info,
                    kind: action_kind(id, custom)?,
                });
            }
        }
        Ok(actions)
    }
}

fn action_kind(id: &str, custom: &ActionConfig) -> Result<ActionKind> {
    match (custom.keys.is_empty(), custom.command.is_empty()) {
        (false, true) => custom
            .keys
            .iter()
            .map(|k| keys::code(k).with_context(|| format!("actions.{id}: unknown key {k:?}")))
            .collect::<Result<_>>()
            .map(ActionKind::Keys),
        (true, false) => Ok(ActionKind::Command(custom.command.clone())),
        _ => bail!("actions.{id} needs either `keys` or `command`"),
    }
}

fn default_actions(desktop: &str) -> Vec<(&'static str, &'static str, ActionKind)> {
    let combo = |names: &[&str]| {
        ActionKind::Keys(
            names
                .iter()
                .map(|n| keys::code(n).expect("built-in key"))
                .collect(),
        )
    };
    let desktop = desktop.to_ascii_lowercase();
    let is = |name: &str| desktop.contains(name);

    let lock = if cfg!(target_os = "linux") {
        ActionKind::Command(vec!["loginctl".into(), "lock-session".into()])
    } else {
        // Windows ignores a simulated Win+L.
        ActionKind::Command(vec![
            "rundll32.exe".into(),
            "user32.dll,LockWorkStation".into(),
        ])
    };
    let (left, right, overview, show_desktop) = if is("gnome") {
        (
            combo(&["META", "PAGEUP"]),
            combo(&["META", "PAGEDOWN"]),
            combo(&["META"]),
            combo(&["META", "D"]),
        )
    } else if cfg!(windows) {
        (
            combo(&["CTRL", "META", "LEFT"]),
            combo(&["CTRL", "META", "RIGHT"]),
            combo(&["META", "TAB"]),
            combo(&["META", "D"]),
        )
    } else if is("kde") {
        (
            combo(&["CTRL", "META", "LEFT"]),
            combo(&["CTRL", "META", "RIGHT"]),
            combo(&["META", "W"]),
            combo(&["META", "D"]),
        )
    } else {
        (
            combo(&["CTRL", "ALT", "LEFT"]),
            combo(&["CTRL", "ALT", "RIGHT"]),
            combo(&["META"]),
            combo(&["META", "D"]),
        )
    };
    vec![
        ("app_next", "Next app", combo(&["ALT", "TAB"])),
        (
            "app_previous",
            "Previous app",
            combo(&["ALT", "SHIFT", "TAB"]),
        ),
        ("desktop_left", "Desktop left", left),
        ("desktop_right", "Desktop right", right),
        ("overview", "Overview", overview),
        ("show_desktop", "Show desktop", show_desktop),
        ("screenshot", "Screenshot", combo(&["PRINT"])),
        ("lock", "Lock screen", lock),
        ("browser_back", "Back", combo(&["ALT", "LEFT"])),
        ("browser_forward", "Forward", combo(&["ALT", "RIGHT"])),
        ("close_window", "Close window", combo(&["ALT", "F4"])),
    ]
}

pub fn hostname() -> String {
    fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .or_else(|| std::env::var("HOSTNAME").ok())
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "Computer".to_owned())
}

/// A paired phone. The secret never leaves this file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub secret: String,
    /// Unix seconds.
    pub paired_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct State {
    pub server_id: String,
    #[serde(default)]
    pub devices: Vec<Device>,
    /// Lets the desktop portal skip its permission dialog next time.
    #[serde(default)]
    pub portal_token: Option<String>,
}

impl State {
    pub fn load(path: &Path) -> Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text)
                .with_context(|| format!("{} is damaged; delete it to start over", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let state = Self {
                    server_id: random_id(12),
                    devices: Vec::new(),
                    portal_token: None,
                };
                state.save(path)?;
                Ok(state)
            }
            Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
        }
    }

    /// Replace the file atomically, readable only by this user.
    pub fn save(&self, path: &Path) -> Result<()> {
        let dir = path.parent().context("state path has no parent")?;
        fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        let temporary = path.with_extension("json.tmp");
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options
            .open(&temporary)
            .with_context(|| format!("cannot write {}", temporary.display()))?;
        file.write_all(&serde_json::to_vec_pretty(self)?)?;
        file.sync_all()?;
        fs::rename(&temporary, path).with_context(|| format!("cannot write {}", path.display()))
    }
}

#[derive(Debug, Clone)]
pub struct Paths {
    pub config: PathBuf,
    pub state: PathBuf,
    pub socket: PathBuf,
}

impl Paths {
    pub fn discover() -> Result<Self> {
        let var = |name: &str| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        if cfg!(windows) {
            let base = var("APPDATA").context("APPDATA is not set")?.join("remcon");
            return Ok(Self {
                config: base.join("config.toml"),
                state: base.join("state.json"),
                socket: format!(
                    r"\\.\pipe\remcon-{}",
                    std::env::var("USERNAME").unwrap_or_default()
                )
                .into(),
            });
        }
        let home = || var("HOME").context("HOME is not set");
        let config = match var("XDG_CONFIG_HOME") {
            Some(dir) => dir,
            None => home()?.join(".config"),
        };
        let state = match var("XDG_STATE_HOME") {
            Some(dir) => dir,
            None => home()?.join(".local/state"),
        }
        .join("remcon");
        let socket = var("XDG_RUNTIME_DIR")
            .unwrap_or_else(|| state.clone())
            .join("remcon.sock");
        Ok(Self {
            config: config.join("remcon/config.toml"),
            state: state.join("state.json"),
            socket,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_config_is_valid() {
        let config: Config =
            toml::from_str(include_str!("../../packaging/config.example.toml")).unwrap();
        config.resolve_actions("KDE").unwrap();
    }

    #[test]
    fn user_actions_override_and_extend_the_defaults() {
        let config: Config = toml::from_str(
            r#"
            [actions.screenshot]
            keys = ["META", "SHIFT", "S"]
            [actions.term]
            label = "Terminal"
            command = ["konsole"]
            "#,
        )
        .unwrap();
        let actions = config.resolve_actions("KDE").unwrap();
        let find = |id: &str| actions.iter().find(|a| a.info.id == id).unwrap();
        assert_eq!(find("screenshot").kind, ActionKind::Keys(vec![125, 42, 31]));
        assert_eq!(find("screenshot").info.label, "Screenshot");
        assert_eq!(
            find("term").kind,
            ActionKind::Command(vec!["konsole".into()])
        );
    }

    #[test]
    fn bad_actions_are_reported() {
        let config: Config = toml::from_str("[actions.x]\nkeys = [\"NOPE\"]").unwrap();
        assert!(
            config
                .resolve_actions("")
                .unwrap_err()
                .to_string()
                .contains("actions.x")
        );
        let config: Config = toml::from_str("[actions.x]\nlabel = \"X\"").unwrap();
        assert!(config.resolve_actions("").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn state_is_private_and_survives_a_reload() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("remcon-test-{}", random_id(8)));
        let path = dir.join("state.json");
        let first = State::load(&path).unwrap();
        assert_eq!(State::load(&path).unwrap().server_id, first.server_id);
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
