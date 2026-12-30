//! Finds laptops running remcon on the phone's own local networks.
//!
//! When the phone is the hotspot it hands out the laptop's address but no app
//! may read that list, and the address can change on every connection. So ask
//! every address in the hotspot's small subnet for remcon's `/health`. Tailscale
//! addresses are already known, so those are asked directly.

use std::{collections::BTreeSet, net::Ipv4Addr, sync::Arc, time::Duration};

use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::Semaphore,
    time::timeout,
};

const CONNECT_TIMEOUT: Duration = Duration::from_millis(700);
const REPLY_TIMEOUT: Duration = Duration::from_millis(1500);
/// Over mobile data the first answer can take seconds.
const AWAY_TIMEOUT: Duration = Duration::from_secs(3);
const PARALLEL: usize = 96;
/// Larger networks are not hotspots, and scanning them would be rude.
const SMALLEST_PREFIX: u32 = 22;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Laptop {
    host: String,
    port: u16,
    server_id: String,
    name: String,
}

#[derive(Deserialize)]
struct Health {
    app: String,
    server_id: String,
    name: String,
}

/// Mobile data and tunnels never lead to the laptop.
fn is_local_link(name: &str) -> bool {
    ![
        "lo", "rmnet", "ccmni", "pdp", "tun", "ppp", "v4-", "clat", "dummy", "ipsec", "wg",
    ]
    .iter()
    .any(|p| name.starts_with(p))
}

fn hosts(ip: Ipv4Addr, netmask: Ipv4Addr) -> Vec<Ipv4Addr> {
    let mask = u32::from(netmask);
    if mask.leading_ones() < SMALLEST_PREFIX || mask.leading_ones() > 30 {
        return Vec::new();
    }
    let network = u32::from(ip) & mask;
    (network + 1..network | !mask)
        .map(Ipv4Addr::from)
        .filter(|h| *h != ip)
        .collect()
}

async fn probe(host: Ipv4Addr, port: u16, connect: Duration, answer: Duration) -> Option<Laptop> {
    let mut stream = timeout(connect, TcpStream::connect((host, port)))
        .await
        .ok()?
        .ok()?;
    let reply = timeout(answer, async {
        let request =
            format!("GET /health HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await.ok()?;
        let mut reply = Vec::new();
        stream.take(4096).read_to_end(&mut reply).await.ok()?;
        Some(reply)
    })
    .await
    .ok()??;
    parse(&reply, host, port)
}

fn parse(reply: &[u8], host: Ipv4Addr, port: u16) -> Option<Laptop> {
    let reply = std::str::from_utf8(reply).ok()?;
    let (head, body) = reply.split_once("\r\n\r\n")?;
    if !head.starts_with("HTTP/1.1 200") {
        return None;
    }
    let health: Health = serde_json::from_str(body).ok()?;
    (health.app == "remcon").then(|| Laptop {
        host: host.to_string(),
        port,
        server_id: health.server_id,
        name: health.name,
    })
}

/// Every laptop found, usually within two seconds. A laptop that answers both here
/// and at one of the `away` addresses is listed once, with its local address.
#[tauri::command]
pub async fn discover(port: u16, away: Vec<Ipv4Addr>) -> Vec<Laptop> {
    let distant: Vec<_> = away
        .into_iter()
        .map(|host| tauri::async_runtime::spawn(probe(host, port, AWAY_TIMEOUT, AWAY_TIMEOUT)))
        .collect();
    let targets: BTreeSet<Ipv4Addr> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| is_local_link(&i.name))
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(a) if a.ip.is_private() => Some(hosts(a.ip, a.netmask)),
            _ => None,
        })
        .flatten()
        .collect();
    let permits = Arc::new(Semaphore::new(PARALLEL));
    let probes: Vec<_> = targets
        .into_iter()
        .map(|host| {
            let permits = permits.clone();
            tauri::async_runtime::spawn(async move {
                let _permit = permits.acquire().await.ok()?;
                probe(host, port, CONNECT_TIMEOUT, REPLY_TIMEOUT).await
            })
        })
        .collect();
    let mut found = Vec::new();
    for probe in probes.into_iter().chain(distant) {
        if let Ok(Some(laptop)) = probe.await {
            add(&mut found, laptop);
        }
    }
    found
}

fn add(found: &mut Vec<Laptop>, laptop: Laptop) {
    if !found.iter().any(|l| l.server_id == laptop.server_id) {
        found.push(laptop);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_a_hotspot_but_not_a_large_network() {
        let ip = "192.168.43.1".parse().unwrap();
        let list = hosts(ip, "255.255.255.0".parse().unwrap());
        assert_eq!(list.len(), 253);
        assert!(!list.contains(&ip));
        assert_eq!(list[0], "192.168.43.2".parse::<Ipv4Addr>().unwrap());
        assert_eq!(list[252], "192.168.43.254".parse::<Ipv4Addr>().unwrap());
        assert!(hosts(ip, "255.255.0.0".parse().unwrap()).is_empty());
        assert!(hosts(ip, "255.255.255.255".parse().unwrap()).is_empty());
    }

    #[test]
    fn only_remcon_answers_count() {
        let host = "192.168.43.5".parse().unwrap();
        let ok = b"HTTP/1.1 200 OK\r\na: b\r\n\r\n{\"app\":\"remcon\",\"protocol\":1,\"server_id\":\"s\",\"name\":\"n\"}";
        assert_eq!(parse(ok, host, 1).unwrap().server_id, "s");
        assert!(parse(b"HTTP/1.1 200 OK\r\n\r\n<html>", host, 1).is_none());
        assert!(parse(b"garbage", host, 1).is_none());
    }

    #[test]
    fn the_local_address_wins() {
        let laptop = |host: &str, id: &str| Laptop {
            host: host.into(),
            port: 1,
            server_id: id.into(),
            name: "n".into(),
        };
        let mut found = vec![laptop("192.168.43.5", "a")];
        add(&mut found, laptop("100.101.102.103", "a"));
        add(&mut found, laptop("100.101.102.104", "b"));
        assert_eq!(
            found,
            [laptop("192.168.43.5", "a"), laptop("100.101.102.104", "b")]
        );
    }

    #[test]
    fn an_away_address_is_asked_directly() {
        tauri::async_runtime::block_on(async {
            let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = server.local_addr().unwrap().port();
            tauri::async_runtime::spawn(async move {
                let (mut stream, _) = server.accept().await.unwrap();
                let _ = stream.read(&mut [0; 512]).await.unwrap();
                let body = r#"{"app":"remcon","server_id":"far","name":"n"}"#;
                let reply = format!("HTTP/1.1 200 OK\r\n\r\n{body}");
                stream.write_all(reply.as_bytes()).await.unwrap();
            });
            // As the interface sends it.
            let away = serde_json::from_str(r#"["127.0.0.1"]"#).unwrap();
            let found = discover(port, away).await;
            assert!(found.iter().any(|l| l.server_id == "far"), "{found:?}");
        });
    }

    #[test]
    fn mobile_data_is_skipped() {
        assert!(!is_local_link("rmnet_data0") && !is_local_link("tun0"));
        assert!(is_local_link("wlan0") && is_local_link("ap0") && is_local_link("swlan0"));
    }
}
