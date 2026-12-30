# Protocol

JSON text frames over one WebSocket at `ws://<laptop>:47800/ws`. Frames are limited to 8 KiB.
`GET /health` returns `{"app":"remcon","protocol":1,"server_id":"…","name":"…"}` and is how
the app finds laptops.

## Handshake

`H(key, a, b, …)` is hex HMAC-SHA256 with the UTF-8 `key` over the parts joined with `|`.

The server speaks first:

```json
{"type":"hello","protocol":1,"server_id":"…","name":"my-laptop","nonce":"S","pairing_open":true}
```

The phone answers within 10 seconds, with its own random nonce `C`.

**Pairing** uses the token from the QR code (`http://ip:port/#pair=TOKEN`) or the PIN as `code`:

```json
{"type":"pair","method":"qr","device_name":"Phone","client_nonce":"C","proof":"H(code,'remcon-pair',S,C)"}
{"type":"paired","device_id":"D","proof":"H(secret,'remcon-paired',C,S)"}
```

Both sides derive `secret = H(code, 'remcon-device', S, C, D)`. It is never sent.

**Returning phones** use that secret:

```json
{"type":"auth","device_id":"D","client_nonce":"C","proof":"H(secret,'remcon-auth',S,C,D)"}
```

Either way, `welcome` follows. After `auth` its proof is `H(secret,'remcon-server',C,S)`;
after pairing it repeats the one from `paired`. The phone must check it before sending input.

```json
{"type":"welcome","name":"my-laptop","proof":"…","actions":[{"id":"lock","label":"Lock screen"}],
 "input":{"status":"ready","message":""},"away":"100.101.102.103"}
```

`away` is the laptop's Tailscale address, and is missing when it has none.

## Phone to laptop

| Event | Fields |
|---|---|
| `move` | `dx`, `dy` in pixels, fractions allowed |
| `click` | `button`, optional `count` 1 to 3 |
| `button_down`, `button_up` | `button`: `left`, `right`, `middle`, `back`, `forward` |
| `scroll` | `dx`, `dy`: 120 per wheel notch, positive is down and right; `finish` ends a gesture |
| `zoom` | `steps`, positive zooms in |
| `key_down`, `key_up` | `key`: a name from `backend/src/keys.rs`, any case |
| `shortcut` | `keys`: up to 6, pressed in order and released in reverse |
| `text` | `text`: up to 512 characters |
| `media` | `action`: `play_pause`, `next`, `previous`, `stop`, `volume_up`, `volume_down`, `mute` |
| `action` | `id` from `welcome.actions` |
| `release_all` | |
| `retry_input` | Ask the desktop for permission again |
| `panic` | Emergency stop |
| `ping` | `t`, returned in `pong` |

Any event may carry `seq`. It must increase within a connection, and errors repeat it.
WebSocket already keeps events in order, so `seq` is only needed to match errors to events.

## Laptop to phone

`pong`, `input_state` (`status`: `pending`, `ready`, `unavailable`), and
`{"type":"error","code":"…","message":"…","seq":7}`. An invalid event is answered and skipped;
it does not end the connection.

## Limits

- Deltas beyond ±2000 are rejected.
- 600 events per second. More are dropped with one `rate_limited` error per second, except
  releases, which always pass. Four times as many ends the connection.
- Ping every 2 seconds, or twice a second while something is held. After 2 silent seconds
  held input is released; after 10 the connection is closed.

| Close code | Meaning | Reconnect? |
|---|---|---|
| 4001 | Another phone took over | Only when asked |
| 4002 | Emergency stop | After `remcon resume` |
| 4003 | Unpaired | Pair again |
| 4004, 4005 | Login too slow, or refused | See the error |
| 4006, 4007 | Silent, or too many events | Yes |
