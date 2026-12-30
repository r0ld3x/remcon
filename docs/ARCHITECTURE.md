# Architecture

```mermaid
flowchart LR
  subgraph Phone
    W[frontend/web] --- A[Android app or Chrome]
  end
  subgraph Laptop
    S[backend] --> I[Desktop input]
    D[frontend/desktop] --- S
    C[remcon command] -->|control socket| S
  end
  A <-->|WebSocket, port 47800| S
```

The phone turns touches into events such as `move`, `click` and `shortcut`. The server checks
each one and performs it. Everything about gestures is decided on the phone, and everything
about safety on the laptop.

## Backend

A Rust library, `remcon_server`, with the `remcon` command on top. The desktop window uses
the same library.

| File in `backend/src/` | Job |
|---|---|
| `main.rs` | The `remcon` command |
| `lib.rs` | Starting and stopping the service |
| `server.rs` | HTTP and WebSocket connections, one phone in control at a time |
| `protocol.rs` | Message types and their validation |
| `pairing.rs` | Codes, PINs, paired phones and proofs |
| `security.rs` | Rate limits, origin checks, random values |
| `network.rs` | Which addresses to show, who may connect, firewall checks |
| `control.rs` | The local socket (a named pipe on Windows) behind `remcon pair` and others |
| `config.rs` | `config.toml`, saved state and built-in actions |
| `input.rs`, `input/`, `keys.rs` | Performing input, and tracking what is held |

There is one input task, so events stay in order. It has several methods:

| Method | Used on | File |
|---|---|---|
| RemoteDesktop portal | KDE and GNOME on Wayland | `input/portal.rs` |
| Enigo | X11 and wlroots compositors | `input/native.rs` |
| SendInput | Windows | `input/windows.rs` |

`--backend dry-run` only logs input.

## Frontend

**`frontend/web/`** is plain JavaScript modules without a build step. The server embeds it for
Chrome, and the Android app embeds the same files. A change here therefore needs both the
server and the app rebuilt.

| File in `frontend/web/js/` | Job |
|---|---|
| `app.js` | Connects the screens to everything below |
| `gestures.js` | Finger positions to actions; has no DOM, so tests can drive it |
| `keyboard.js` | On-screen keyboard and modifiers |
| `net.js` | Connection, pairing, heartbeat and reconnecting |
| `crypto.js` | SHA-256 and HMAC, because browsers offer theirs only over HTTPS |
| `nav.js` | Screens kept in browser history, which makes Android's back gesture work |
| `settings.js`, `store.js` | Settings screen, and what the phone remembers |
| `native.js` | What only the Android app can do |

**`frontend/android/`** adds what a web page cannot do: scanning codes, and finding the laptop
on the hotspot (`src-tauri/src/discovery.rs`). The Android project is in
`src-tauri/gen/android`. Despite the name it holds hand-made changes, so do not regenerate it.

**`frontend/desktop/`** shows the pairing code, paired phones and a stop button. It runs the
server itself, or controls one that is already running.

## Decisions worth knowing

- **HTTP, not HTTPS.** No authority issues certificates for hotspot addresses. Pairing uses
  proofs instead of sending secrets; see [SECURITY.md](../SECURITY.md) for what that does not
  cover.
- **Held keys never get stuck.** They are released on disconnect and after 2 silent seconds.
- **The port is IPv4 only,** because laptops often have public IPv6 addresses.
- **The navigation bar stays visible in the app.** Android turns its back gesture off otherwise.
