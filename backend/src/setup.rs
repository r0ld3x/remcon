//! What an installer would do, done by the program itself, so a copied file works too.

#[cfg(not(windows))]
use anyhow::bail;
use anyhow::{Context, Result};

const APPLY_RULE: &str = "--apply-firewall-rule";

/// Call first in `main`. On Windows, opening the firewall restarts this program as
/// administrator with a special argument; that copy does the work here and ends.
pub fn run_helper() {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some(APPLY_RULE) {
        return;
    }
    let done = args
        .next()
        .and_then(|port| port.parse().ok())
        .is_some_and(|port| apply_rule(port).is_ok());
    std::process::exit(i32::from(!done));
}

#[cfg(windows)]
mod windows {
    use std::{os::windows::process::CommandExt, process::Command};

    use anyhow::{Context, Result, bail};
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject},
        UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    fn netsh(args: &[&str]) -> Result<bool> {
        Ok(Command::new("netsh")
            .args(["advfirewall", "firewall"])
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .context("cannot run netsh")?
            .status
            .success())
    }

    pub fn rule_exists() -> bool {
        netsh(&["show", "rule", "name=remcon"]).unwrap_or(false)
    }

    pub fn apply_rule(port: u16) -> Result<()> {
        // Dismissing Windows' own question leaves rules that block this program, and
        // those win over any rule that allows it.
        let program = format!("program={}", std::env::current_exe()?.display());
        let _ = netsh(&["delete", "rule", "name=all", "dir=in", &program]);
        let _ = netsh(&["delete", "rule", "name=remcon"]);
        let port = format!("localport={port}");
        let rule = ["dir=in", "action=allow", "protocol=TCP", &port];
        if !netsh(&[&["add", "rule", "name=remcon"], &rule[..]].concat())? {
            bail!("Windows did not accept the firewall rule");
        }
        Ok(())
    }

    /// Run this program again as administrator, after Windows asks the user.
    pub fn elevate(argument: &str) -> Result<()> {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let verb = wide("runas");
        let file = wide(&std::env::current_exe()?.to_string_lossy());
        let parameters = wide(argument);
        // SAFETY: every field may be zero, and the strings outlive the call.
        let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
        info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = parameters.as_ptr();
        // SAFETY: `info` is filled in as documented, and its handle is closed once.
        unsafe {
            if ShellExecuteExW(&mut info) == 0 || info.hProcess.is_null() {
                bail!("Windows did not get permission to change the firewall");
            }
            WaitForSingleObject(info.hProcess, INFINITE);
            let mut code = 1;
            GetExitCodeProcess(info.hProcess, &mut code);
            CloseHandle(info.hProcess);
            if code != 0 {
                bail!("Windows did not accept the firewall rule");
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
use windows::apply_rule;
#[cfg(windows)]
pub use windows::rule_exists;

#[cfg(not(windows))]
fn apply_rule(_port: u16) -> Result<()> {
    bail!("only used on Windows")
}

/// Let phones through this computer's firewall. The system asks for the password.
#[cfg(windows)]
pub fn open_firewall(port: u16, _interface: &str) -> Result<()> {
    windows::elevate(&format!("{APPLY_RULE} {port}")).context("the firewall was not changed")
}

/// Let phones through this computer's firewall. The system asks for the password.
#[cfg(not(windows))]
pub fn open_firewall(port: u16, interface: &str) -> Result<()> {
    use crate::network;

    let port = format!("{port}/tcp");
    let mut command = std::process::Command::new("pkexec");
    if network::service_active("firewalld") {
        // Both now and after a restart, without a reload that would drop other
        // programs' temporary rules.
        let script = r#"firewall-cmd --zone="$1" --add-port="$2" && firewall-cmd --permanent --zone="$1" --add-port="$2""#;
        let zone = network::firewalld_zone(interface);
        command.args(["sh", "-c", script, "remcon", &zone, &port]);
    } else if network::service_active("ufw") {
        command.args(["ufw", "allow", &port]);
    } else {
        bail!("no firewall that remcon knows is running; open port {port} in yours");
    }
    let output = command
        .output()
        .context("cannot ask for permission; is polkit installed?")?;
    match output.status.code() {
        Some(0) => Ok(()),
        Some(126 | 127) => bail!("the firewall was not changed, because permission was not given"),
        _ => bail!(
            "the firewall was not changed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ),
    }
}

#[cfg(target_os = "linux")]
pub use linux::register;

#[cfg(target_os = "linux")]
mod linux {
    use std::{
        env, fs,
        path::{Path, PathBuf},
    };

    const FILE: &str = "applications/dev.remcon.Server.desktop";
    const MARK: &str = "X-Remcon-Portable=true";

    fn data_dirs() -> Vec<PathBuf> {
        let system = env::var("XDG_DATA_DIRS").unwrap_or_default();
        let system = if system.is_empty() {
            "/usr/local/share:/usr/share".to_owned()
        } else {
            system
        };
        user_data()
            .into_iter()
            .chain(env::split_paths(&system))
            .collect()
    }

    fn user_data() -> Option<PathBuf> {
        env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::home_dir().map(|h| h.join(".local/share")))
    }

    /// The program a desktop file starts, when it is still there.
    fn program(entry: &str) -> Option<PathBuf> {
        let exec = entry.lines().find_map(|l| l.strip_prefix("Exec="))?;
        let program = match exec.strip_prefix('"') {
            Some(quoted) => quoted.split('"').next()?,
            None => exec.split_whitespace().next()?,
        };
        if program.contains('/') {
            return Some(PathBuf::from(program)).filter(|p| p.is_file());
        }
        env::split_paths(&env::var_os("PATH")?)
            .map(|dir| dir.join(program))
            .find(|p| p.is_file())
    }

    pub(super) fn entry(program: &Path, icon: &Path, window: bool) -> Option<String> {
        let program = program.to_str()?;
        // These would need escaping that desktops do not agree on.
        if program.contains(['"', '\\', '`', '$', '%', '\n']) {
            return None;
        }
        let hidden = if window { "" } else { "NoDisplay=true\n" };
        Some(format!(
            "[Desktop Entry]\nType=Application\nName=remcon\n\
             Comment=Use a phone as this computer's touchpad, mouse and keyboard\n\
             Exec=\"{program}\"\nIcon={}\nTerminal=false\n{hidden}Categories=Utility;\n\
             StartupWMClass=dev.remcon.Server\n{MARK}\n",
            icon.display()
        ))
    }

    /// The desktop only remembers permissions for programs with a desktop file. When no
    /// package installed one, write it, which also puts remcon in the application menu.
    /// `window` tells whether this program has one to open.
    pub fn register(window: bool) {
        let ours = user_data().map(|d| d.join(FILE));
        for file in data_dirs().iter().map(|d| d.join(FILE)) {
            let Ok(entry) = fs::read_to_string(&file) else {
                continue;
            };
            let replace = Some(&file) == ours.as_ref() && entry.contains(MARK) && window;
            if program(&entry).is_some() && !replace {
                return;
            }
        }
        let write = || {
            // An AppImage runs from a temporary folder; this is where the file itself is.
            let program = env::var_os("APPIMAGE")
                .map(PathBuf::from)
                .or_else(|| env::current_exe().ok())?;
            let file = ours?;
            let icon = user_data()?.join("icons/hicolor/scalable/apps/remcon.svg");
            let entry = entry(&program, &icon, window)?;
            if fs::read_to_string(&file).is_ok_and(|old| old == entry) {
                return Some(());
            }
            fs::create_dir_all(icon.parent()?).ok()?;
            fs::write(&icon, include_bytes!("../../frontend/web/icon.svg")).ok()?;
            fs::create_dir_all(file.parent()?).ok()?;
            fs::write(&file, entry).ok()
        };
        if write().is_none() {
            tracing::debug!("could not add remcon to the application menu");
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_desktop_file_names_a_program_that_exists() {
            let text = entry(Path::new("/bin/sh"), Path::new("/i.svg"), true).unwrap();
            assert_eq!(program(&text), Some("/bin/sh".into()));
            assert!(!text.contains("NoDisplay"));
            assert!(program("Exec=/nowhere/remcon --x").is_none());
            assert_eq!(program("Exec=/bin/sh -c x"), Some("/bin/sh".into()));
            assert!(program("Exec=sh").is_some());
            assert!(entry(Path::new("/a\"b"), Path::new("/i"), true).is_none());
            let spaced = entry(Path::new("/a b/r.AppImage"), Path::new("/i"), false).unwrap();
            assert!(spaced.contains("Exec=\"/a b/r.AppImage\"") && spaced.contains("NoDisplay"));
        }
    }
}
