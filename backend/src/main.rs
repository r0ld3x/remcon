//! remcon: use a phone as this computer's touchpad, mouse and keyboard.

use std::{
    io::IsTerminal,
    net::Ipv4Addr,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::Result;
use clap::{Parser, Subcommand};
use qrcode::{EcLevel, QrCode, render::unicode::Dense1x2};
use tokio::io::{AsyncBufReadExt, BufReader};

use remcon_server::{
    Options, Service,
    config::{self, BackendChoice, Config, Paths},
    control, input,
    network::{self, Firewall},
    pairing_url,
    server::App,
    setup, start_logging, stop_signal,
};

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Option<Cmd>,
    #[command(flatten)]
    options: Options,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the server (the default)
    Serve,
    /// Show a new pairing code from the running server
    Pair,
    /// Show what the running server is doing
    Status,
    /// Emergency stop: disconnect and refuse all remote control
    Panic,
    /// Allow remote control again
    Resume,
    /// List paired phones, or remove one
    Devices {
        /// Unpair the phone with this id
        #[arg(long, value_name = "ID")]
        remove: Option<String>,
    },
    /// Check network, firewall and input support
    Doctor,
    /// Let phones through this computer's firewall; asks for your password
    OpenFirewall,
}

#[tokio::main(worker_threads = 2)]
async fn main() -> Result<()> {
    setup::run_helper();
    let cli = Cli::parse();
    start_logging();
    let (config, paths) = cli.options.load()?;
    match cli.command.unwrap_or(Cmd::Serve) {
        Cmd::Serve => serve(config, paths).await,
        Cmd::Doctor => {
            doctor(&config);
            Ok(())
        }
        Cmd::OpenFirewall => {
            let interfaces = network::interfaces(config.interface.as_deref());
            let name = interfaces.first().map_or("", |i| i.name.as_str());
            setup::open_firewall(config.port, name)?;
            println!("Phones can connect now.");
            Ok(())
        }
        command => remote(command, &config, &paths).await,
    }
}

async fn serve(config: Config, paths: Paths) -> Result<()> {
    let mut service = Service::start(&config, &paths).await?;
    let app = service.app.clone();
    let interactive = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    if interactive {
        // Never print a pairing code into a log file or journal.
        println!("\nKeys (then Enter): p new pairing code, x emergency stop, r resume, q quit");
        app.pairing.open();
    } else {
        tracing::info!("run `remcon pair` to pair a phone");
    }
    let console = tokio::spawn(console(app, config.port, interactive));
    tokio::select! {
        result = service.failed() => result?,
        _ = console => {}
        () = stop_signal() => {}
    }
    service.stop().await;
    Ok(())
}

/// Follow address changes and, in a terminal, show pairing codes and read keys.
/// Returns when the user quits.
async fn console(app: Arc<App>, port: u16, interactive: bool) {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut shown: Option<(Vec<Ipv4Addr>, Option<String>)> = None;
    let mut firewall_checked = None;
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            line = lines.next_line(), if interactive => match line {
                Ok(Some(line)) => match line.trim() {
                    "p" if app.paused() => println!("Remote control is stopped; press r first."),
                    "p" => { app.pairing.open(); }
                    "x" => app.panic().await,
                    "r" => app.resume().await,
                    "q" => return,
                    "" => {}
                    _ => println!("p new pairing code, x emergency stop, r resume, q quit"),
                },
                _ => return,
            }
        }

        let interfaces = network::interfaces(app.interface.as_deref());
        let addresses: Vec<_> = interfaces.iter().map(|i| i.ip).collect();
        let code = app.pairing.current();
        let now = (addresses.clone(), code.as_ref().map(|c| c.token.clone()));
        if shown.as_ref() == Some(&now) {
            continue;
        }
        let address_changed = shown.as_ref().is_none_or(|(old, _)| *old != addresses);
        shown = Some(now);

        let Some(best) = interfaces.first() else {
            tracing::warn!("no local network; connect this laptop to the phone's hotspot");
            continue;
        };
        if address_changed {
            for i in &interfaces {
                tracing::info!("reachable at http://{}:{port} ({})", i.ip, i.name);
            }
        }
        if firewall_checked.as_ref() != Some(&best.name) {
            firewall_checked = Some(best.name.clone());
            let name = best.name.clone();
            let check = tokio::task::spawn_blocking(move || network::firewall(port, &name)).await;
            if let Ok(Firewall::Blocked(fix)) = check {
                tracing::warn!(
                    "the firewall blocks port {port}, so phones cannot connect. Run `remcon open-firewall`, or:\n\n    {fix}\n"
                );
            }
        }
        if let Some(code) = code.filter(|_| interactive) {
            let left = code.expires.saturating_duration_since(Instant::now());
            print_pairing(
                &addresses,
                port,
                &code.token,
                &code.pin,
                left.as_secs().div_ceil(60),
            );
        }
    }
}

fn print_pairing(addresses: &[Ipv4Addr], port: u16, token: &str, pin: &str, minutes: u64) {
    let Some(ip) = addresses.first() else { return };
    let url = pairing_url(*ip, port, token);
    if let Ok(qr) = QrCode::with_error_correction_level(url.as_bytes(), EcLevel::L) {
        // Fixed black on white, because scanners need it whatever the terminal theme is.
        println!();
        for line in qr.render::<Dense1x2>().quiet_zone(true).build().lines() {
            println!("  \x1b[38;5;16;48;5;231m{line}\x1b[0m");
        }
    }
    println!("\n  Scan with the remcon app, or with the phone's camera to use Chrome.");
    println!("  Or enter the address and PIN by hand:\n");
    for ip in addresses {
        // The phone assumes the usual port, so leave it out when there is nothing to type.
        if port == config::DEFAULT_PORT {
            println!("    {ip}");
        } else {
            println!("    {ip}:{port}");
        }
    }
    println!("    PIN {} {}\n", &pin[..3], &pin[3..]);
    println!("  Valid for {minutes} min and for one phone.\n");
}

async fn remote(command: Cmd, config: &Config, paths: &Paths) -> Result<()> {
    use control::{Reply, Request};
    let request = match command {
        Cmd::Pair => Request::Pair,
        Cmd::Status => Request::Status,
        Cmd::Panic => Request::Panic,
        Cmd::Resume => Request::Resume,
        Cmd::Devices { remove: Some(id) } => Request::Remove { id },
        Cmd::Devices { remove: None } => Request::Devices,
        Cmd::Serve | Cmd::Doctor | Cmd::OpenFirewall => unreachable!("handled by main"),
    };
    match control::request(&paths.socket, &request).await? {
        Reply::Pair {
            token,
            pin,
            minutes,
        } => {
            let addresses: Vec<_> = network::interfaces(config.interface.as_deref())
                .iter()
                .map(|i| i.ip)
                .collect();
            if addresses.is_empty() {
                anyhow::bail!("no local network; connect this laptop to the phone's hotspot");
            }
            print_pairing(&addresses, config.port, &token, &pin, minutes);
        }
        Reply::Status {
            connected,
            paused,
            input,
            addresses,
            ..
        } => {
            println!("control    {}", if paused { "stopped" } else { "allowed" });
            println!("phone      {}", connected.as_deref().unwrap_or("none"));
            println!("input      {input}");
            for address in addresses {
                println!("address    {address}");
            }
        }
        Reply::Devices { devices } if devices.is_empty() => println!("No paired phones."),
        Reply::Devices { devices } => {
            for d in devices {
                println!("{}  {}", d.id, d.name);
            }
        }
        Reply::Done => println!("Done."),
        Reply::Error { message } => anyhow::bail!(message),
    }
    Ok(())
}

fn doctor(config: &Config) {
    let interfaces = network::interfaces(config.interface.as_deref());
    println!("Network");
    if interfaces.is_empty() {
        println!("  No local network. Connect this laptop to the phone's hotspot.");
    }
    for (n, i) in interfaces.iter().enumerate() {
        let note = if n == 0 {
            "  (used for the QR code)"
        } else {
            ""
        };
        println!("  {}  http://{}:{}{note}", i.name, i.ip, config.port);
    }
    if interfaces.iter().any(|i| i.is_tailscale()) {
        println!("  The Tailscale address works from any network.");
    } else {
        println!("  Only devices on the same network can connect. For other networks, see");
        println!("  \"Connect from another network\" in docs/NETWORK.md.");
    }

    println!("\nFirewall");
    // Tailscale can be in a different firewall zone than the local network.
    let state = interfaces
        .iter()
        .map(|i| network::firewall(config.port, &i.name))
        .find(|state| *state != Firewall::Open)
        .unwrap_or_else(|| match interfaces.first() {
            Some(_) => Firewall::Open,
            None => network::firewall(config.port, ""),
        });
    match state {
        Firewall::Open => println!("  Port {} is not blocked.", config.port),
        Firewall::Blocked(fix) => {
            println!(
                "  Port {} is blocked. Run `remcon open-firewall`, or:\n    {fix}",
                config.port
            );
        }
        Firewall::Unknown => println!(
            "  Could not tell. If the phone cannot connect, run `remcon open-firewall`, or:\n    {}",
            network::open_port_command(config.port)
        ),
    }

    let backend = input::resolve(config.backend);
    println!("\nInput");
    println!(
        "  Desktop: {}",
        Some(input::desktop())
            .filter(|d| !d.is_empty())
            .unwrap_or("unknown".into())
    );
    let note = match backend {
        BackendChoice::Portal => "RemoteDesktop portal; the desktop asks for permission once",
        BackendChoice::X11 if cfg!(windows) => "Windows SendInput",
        BackendChoice::X11 => "X11 XTEST through Enigo",
        BackendChoice::Wlroots => "wlroots virtual input through Enigo",
        BackendChoice::DryRun => "dry run; nothing is controlled",
        BackendChoice::Auto => unreachable!("resolve never returns auto"),
    };
    println!("  Method: {note}");
}
