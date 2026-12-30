//! Runs the real binary with the dry-run backend and talks to it like a phone.
#![cfg(unix)]

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    os::unix::net::UnixStream,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::{
    Error, Message, WebSocket, client::IntoClientRequest, connect, stream::MaybeTlsStream,
};

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

fn sign(key: &str, parts: &[&str]) -> String {
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(key.as_bytes()).unwrap();
    mac.update(parts.join("|").as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

struct Server {
    child: Child,
    dir: PathBuf,
    port: u16,
    log: Arc<Mutex<String>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Server {
    fn start(extra_config: &str) -> Self {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let dir = std::env::temp_dir().join(format!("remcon-e2e-{}-{port}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let config = dir.join("config.toml");
        std::fs::write(&config, format!("name = \"testbox\"\n{extra_config}")).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_remcon"))
            .args([
                "--backend",
                "dry-run",
                "--port",
                &port.to_string(),
                "--config",
            ])
            .arg(&config)
            .env("XDG_STATE_HOME", &dir)
            .env("XDG_RUNTIME_DIR", &dir)
            .env("NO_COLOR", "1")
            .env_remove("REMCON_LOG")
            .stdin(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let log = Arc::new(Mutex::new(String::new()));
        let (stderr, sink) = (child.stderr.take().unwrap(), log.clone());
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let mut log = sink.lock().unwrap();
                log.push_str(&line);
                log.push('\n');
            }
        });
        let server = Self {
            child,
            dir,
            port,
            log,
        };
        server.wait_for("input control is ready");
        server
    }

    fn log(&self) -> String {
        self.log.lock().unwrap().clone()
    }

    #[track_caller]
    fn wait_for(&self, needle: &str) {
        let start = Instant::now();
        while !self.log().contains(needle) {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "no {needle:?} in:\n{}",
                self.log()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn control(&self, request: Value) -> Value {
        let mut stream = UnixStream::connect(self.dir.join("remcon.sock")).unwrap();
        writeln!(stream, "{request}").unwrap();
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn connect(&self) -> (Phone, Value) {
        let (socket, _) = connect(format!("ws://127.0.0.1:{}/ws", self.port)).unwrap();
        if let MaybeTlsStream::Plain(s) = socket.get_ref() {
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        }
        let mut phone = Phone(socket);
        let hello = phone.read();
        (phone, hello)
    }

    /// Pair a new phone; returns it with its id and secret.
    fn pair(&self) -> (Phone, String, String) {
        let code = self.control(json!({"command": "pair"}));
        let token = code["token"].as_str().unwrap();
        let (mut phone, hello) = self.connect();
        let nonce = hello["nonce"].as_str().unwrap();
        phone.send(
            json!({"type": "pair", "method": "qr", "device_name": "Test phone",
            "client_nonce": "cn", "proof": sign(token, &["remcon-pair", nonce, "cn"])}),
        );
        let paired = phone.read();
        assert_eq!(paired["type"], "paired", "{paired}");
        let id = paired["device_id"].as_str().unwrap().to_owned();
        let secret = sign(token, &["remcon-device", nonce, "cn", &id]);
        assert_eq!(
            paired["proof"],
            sign(&secret, &["remcon-paired", "cn", nonce])
        );
        let welcome = phone.read();
        assert_eq!(welcome["type"], "welcome");
        assert_eq!(welcome["input"]["status"], "ready");
        (phone, id, secret)
    }

    fn login(&self, id: &str, secret: &str) -> (Phone, Value) {
        let (mut phone, hello) = self.connect();
        let nonce = hello["nonce"].as_str().unwrap();
        phone.send(
            json!({"type": "auth", "device_id": id, "client_nonce": "c2",
            "proof": sign(secret, &["remcon-auth", nonce, "c2", id])}),
        );
        let reply = phone.read();
        if reply["type"] == "welcome" {
            assert_eq!(
                reply["proof"],
                sign(secret, &["remcon-server", "c2", nonce])
            );
        }
        (phone, reply)
    }
}

struct Phone(Socket);

impl Phone {
    fn send(&mut self, value: Value) {
        self.0.send(Message::text(value.to_string())).unwrap();
    }
    fn read(&mut self) -> Value {
        match self.0.read().unwrap() {
            Message::Text(t) => serde_json::from_str(&t).unwrap(),
            other => panic!("unexpected {other:?}"),
        }
    }
    /// Read until the server closes; returns the close code.
    fn close_code(&mut self) -> u16 {
        loop {
            match self.0.read() {
                Ok(Message::Close(Some(f))) => return f.code.into(),
                Ok(_) => {}
                Err(e) => panic!("closed without a code: {e}"),
            }
        }
    }
    /// Everything sent before this has been parsed once it returns.
    fn sync(&mut self) -> Vec<Value> {
        self.send(json!({"type": "ping", "t": 1}));
        let mut others = vec![];
        loop {
            let v = self.read();
            if v["type"] == "pong" {
                return others;
            }
            others.push(v);
        }
    }
}

#[test]
fn input_needs_authentication() {
    let server = Server::start("");
    let (mut phone, hello) = server.connect();
    assert_eq!(hello["name"], "testbox");
    assert_eq!(hello["pairing_open"], false);
    phone.send(json!({"type": "move", "dx": 5, "dy": 5}));
    assert_eq!(phone.read()["code"], "not_authenticated");
    assert_eq!(phone.close_code(), 4005);

    let (mut phone, _) = server.connect();
    phone.send(json!({"type": "pair", "method": "pin", "device_name": "x", "client_nonce": "c", "proof": "00"}));
    assert_eq!(phone.read()["code"], "pairing_closed");
    assert!(!server.log().contains("move"));
}

#[test]
fn pairs_controls_and_returns() {
    let server = Server::start("");
    let (mut phone, id, secret) = server.pair();
    for (n, event) in [
        json!({"type": "move", "dx": 20, "dy": 10}),
        json!({"type": "click", "button": "left", "count": 2}),
        json!({"type": "scroll", "dx": 0, "dy": -120}),
        json!({"type": "shortcut", "keys": ["CTRL", "C"]}),
        json!({"type": "media", "action": "play_pause"}),
        json!({"type": "action", "id": "app_next"}),
        json!({"type": "text", "text": "secret words"}),
    ]
    .into_iter()
    .enumerate()
    {
        let mut event = event;
        event["seq"] = json!(n + 1);
        phone.send(event);
    }
    assert!(phone.sync().is_empty());
    server.wait_for("text of 12 characters");
    let log = server.log();
    let expected = [
        "move 20.00 10.00",
        "button Left pressed=true",
        "button Left pressed=false",
        "button Left pressed=true",
        "button Left pressed=false",
        "scroll 0.00 -120.00",
        "key 29 pressed=true",
        "key 46 pressed=true",
        "key 46 pressed=false",
        "key 29 pressed=false",
        "key 164 pressed=true",
        "key 164 pressed=false",
        "key 56 pressed=true",
        "key 15 pressed=true",
        "key 15 pressed=false",
        "key 56 pressed=false",
    ];
    let mut rest = log.as_str();
    for step in expected {
        let at = rest
            .find(step)
            .unwrap_or_else(|| panic!("{step:?} is out of order in\n{log}"));
        rest = &rest[at + step.len()..];
    }
    assert!(
        !log.contains("secret words"),
        "typed text must not be logged"
    );

    drop(phone);
    let (_, reply) = server.login(&id, &secret);
    assert_eq!(reply["type"], "welcome");
    let (_, reply) = server.login(&id, "wrong");
    assert_eq!(reply["code"], "auth_failed");
    let (_, reply) = server.login("nobody", &secret);
    assert_eq!(reply["code"], "unknown_device");
}

#[test]
fn bad_events_are_answered_and_do_not_disconnect() {
    let server = Server::start("");
    let (mut phone, ..) = server.pair();
    phone.send(json!({"type": "move", "dx": 1e6, "dy": 0, "seq": 1}));
    let e = phone.read();
    assert_eq!((&e["code"], &e["seq"]), (&json!("out_of_range"), &json!(1)));
    phone.send(json!({"type": "key_down", "key": "NOPE"}));
    assert_eq!(phone.read()["code"], "unknown_key");
    phone.send(json!({"type": "action", "id": "rm"}));
    assert_eq!(phone.read()["code"], "unknown_action");
    phone.0.send(Message::text("{")).unwrap();
    assert_eq!(phone.read()["code"], "invalid_event");
    phone.send(json!({"type": "release_all", "seq": 5}));
    phone.send(json!({"type": "release_all", "seq": 5}));
    assert_eq!(phone.read()["code"], "stale_sequence");
    assert!(phone.sync().is_empty());
}

#[test]
fn a_lost_connection_releases_everything() {
    let server = Server::start("");
    let (mut phone, ..) = server.pair();
    phone.send(json!({"type": "button_down", "button": "left"}));
    phone.send(json!({"type": "key_down", "key": "CTRL"}));
    phone.sync();
    server.wait_for("key 29 pressed=true");
    // No close handshake, as when Wi-Fi drops.
    if let MaybeTlsStream::Plain(s) = phone.0.get_ref() {
        s.shutdown(std::net::Shutdown::Both).unwrap();
    }
    server.wait_for("button Left pressed=false");
    server.wait_for("key 29 pressed=false");
}

#[test]
fn a_silent_phone_cannot_keep_keys_held() {
    let server = Server::start("");
    let (mut phone, ..) = server.pair();
    phone.send(json!({"type": "key_down", "key": "BACKSPACE"}));
    let start = Instant::now();
    assert_eq!(phone.read()["code"], "held_released");
    let waited = start.elapsed().as_secs_f64();
    assert!((1.5..3.0).contains(&waited), "{waited}");
    server.wait_for("key 14 pressed=false");
    // The connection itself survives.
    assert!(phone.sync().is_empty());
}

#[test]
fn a_second_phone_takes_over() {
    let server = Server::start("");
    let (mut first, ..) = server.pair();
    first.send(json!({"type": "button_down", "button": "left"}));
    first.sync();
    let (mut second, ..) = server.pair();
    assert_eq!(first.close_code(), 4001);
    server.wait_for("button Left pressed=false");
    second.send(json!({"type": "move", "dx": 7, "dy": 7}));
    server.wait_for("move 7.00 7.00");
}

#[test]
fn status_shows_the_code_until_a_phone_uses_it() {
    let server = Server::start("");
    let status = || server.control(json!({"command": "status"}));
    assert_eq!(status()["code"], Value::Null);
    let pair = server.control(json!({"command": "pair"}));
    let shown = status();
    assert_eq!(shown["code"]["pin"], pair["pin"]);
    assert_eq!(shown["name"], "testbox");
    assert_eq!(shown["input_state"]["status"], "ready");
    // Pairing opens its own code, uses it up, and leaves none behind.
    let _phone = server.pair();
    assert_eq!(status()["code"], Value::Null);
}

#[test]
fn panic_stops_everything_until_resumed() {
    let server = Server::start("");
    let (mut phone, id, secret) = server.pair();
    phone.send(json!({"type": "button_down", "button": "right"}));
    phone.sync();
    assert_eq!(server.control(json!({"command": "panic"}))["reply"], "done");
    assert_eq!(phone.close_code(), 4002);
    server.wait_for("button Right pressed=false");
    let (mut refused, first) = server.connect();
    assert_eq!(first["code"], "paused");
    assert_eq!(refused.close_code(), 4002);
    server.control(json!({"command": "resume"}));
    assert_eq!(server.login(&id, &secret).1["type"], "welcome");
}

#[test]
fn an_unpaired_phone_is_disconnected_and_refused() {
    let server = Server::start("");
    let (mut phone, id, secret) = server.pair();
    assert_eq!(
        server.control(json!({"command": "remove", "id": id}))["reply"],
        "done"
    );
    assert_eq!(phone.close_code(), 4003);
    assert_eq!(server.login(&id, &secret).1["code"], "unknown_device");
}

#[test]
fn floods_are_limited_but_releases_get_through() {
    let server = Server::start("max_events_per_second = 50");
    let (mut phone, ..) = server.pair();
    phone.send(json!({"type": "button_down", "button": "left"}));
    for _ in 0..150 {
        phone.send(json!({"type": "move", "dx": 1, "dy": 0}));
    }
    phone.send(json!({"type": "button_up", "button": "left"}));
    let replies = phone.sync();
    assert_eq!(
        replies.len(),
        1,
        "one warning, not one per event: {replies:?}"
    );
    assert_eq!(replies[0]["code"], "rate_limited");
    server.wait_for("button Left pressed=false");
    for _ in 0..2000 {
        if phone
            .0
            .send(Message::text(r#"{"type":"move","dx":1,"dy":0}"#))
            .is_err()
        {
            break;
        }
    }
    server.wait_for("disconnected");
}

#[test]
fn other_websites_cannot_connect() {
    let server = Server::start("");
    let mut request = format!("ws://127.0.0.1:{}/ws", server.port)
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("origin", "https://evil.example".parse().unwrap());
    match connect(request) {
        Err(Error::Http(r)) => assert_eq!(r.status(), 403),
        other => panic!("{other:?}"),
    }
}

#[test]
fn serves_the_interface() {
    let server = Server::start("");
    let get = |path: &str| {
        let mut s = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
        write!(
            s,
            "GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    };
    let page = get("/");
    assert!(page.starts_with("HTTP/1.1 200") && page.contains("content-security-policy"));
    assert!(get("/health").contains("\"app\":\"remcon\""));
    assert!(get("/../Cargo.toml").starts_with("HTTP/1.1 404"));
}
