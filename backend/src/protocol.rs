//! Wire protocol: JSON text frames over one persistent WebSocket.
//!
//! See `docs/PROTOCOL.md` for the full description of the handshake.

use serde::{Deserialize, Serialize};

use crate::keys;

pub const PROTOCOL_VERSION: u32 = 1;
/// Largest text frame accepted from a client.
pub const MAX_FRAME_BYTES: usize = 8 * 1024;
/// Largest pointer or scroll delta accepted in a single event.
pub const MAX_DELTA: f64 = 2000.0;
pub const MAX_TEXT_CHARS: usize = 512;
pub const MAX_COMBO_KEYS: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaAction {
    PlayPause,
    Next,
    Previous,
    Stop,
    VolumeUp,
    VolumeDown,
    Mute,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PairMethod {
    Qr,
    Pin,
}

fn one() -> u8 {
    1
}

/// Everything a phone may send.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientEvent {
    Auth {
        device_id: String,
        client_nonce: String,
        proof: String,
    },
    Pair {
        method: PairMethod,
        device_name: String,
        client_nonce: String,
        proof: String,
    },
    Ping {
        #[serde(default)]
        t: f64,
    },
    Move {
        dx: f64,
        dy: f64,
    },
    Click {
        button: Button,
        #[serde(default = "one")]
        count: u8,
    },
    ButtonDown {
        button: Button,
    },
    ButtonUp {
        button: Button,
    },
    /// 120 units are one wheel notch; positive `dy` scrolls towards the end of the document.
    Scroll {
        #[serde(default)]
        dx: f64,
        #[serde(default)]
        dy: f64,
        /// Marks the end of a finger scroll.
        #[serde(default)]
        finish: bool,
    },
    /// Ctrl+wheel zoom; positive steps zoom in.
    Zoom {
        steps: i32,
    },
    KeyDown {
        key: String,
    },
    KeyUp {
        key: String,
    },
    /// Press a combination in order, then release it in reverse.
    Shortcut {
        keys: Vec<String>,
    },
    Text {
        text: String,
    },
    Media {
        action: MediaAction,
    },
    Action {
        id: String,
    },
    ReleaseAll,
    /// Ask the desktop for input permission again after it was refused or revoked.
    RetryInput,
    /// Emergency stop: disconnect everyone and refuse control until resumed on the laptop.
    Panic,
}

#[derive(Debug, Deserialize)]
struct Envelope {
    #[serde(default)]
    seq: Option<u64>,
    #[serde(flatten)]
    event: ClientEvent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidEvent,
    OutOfRange,
    UnknownKey,
    UnknownAction,
    StaleSequence,
    RateLimited,
    NotAuthenticated,
    AuthFailed,
    UnknownDevice,
    PairingClosed,
    PairingFailed,
    TooManyAttempts,
    InputUnavailable,
    ActionFailed,
    HeldReleased,
    Paused,
    Busy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtocolError {
    pub code: ErrorCode,
    pub message: String,
    pub seq: Option<u64>,
}

impl ProtocolError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            seq: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputStatus {
    /// Waiting for the user to approve the desktop's permission dialog.
    Pending,
    Ready,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputState {
    pub status: InputStatus,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ActionInfo {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerEvent<'a> {
    Hello {
        protocol: u32,
        server_id: &'a str,
        name: &'a str,
        nonce: &'a str,
        pairing_open: bool,
    },
    Paired {
        device_id: &'a str,
        proof: &'a str,
    },
    Welcome {
        name: &'a str,
        /// Proves the laptop also knows the shared secret.
        proof: &'a str,
        actions: &'a [ActionInfo],
        input: &'a InputState,
        /// The laptop's Tailscale address, for when the phone is elsewhere.
        #[serde(skip_serializing_if = "Option::is_none")]
        away: Option<std::net::Ipv4Addr>,
    },
    InputState {
        input: &'a InputState,
    },
    Pong {
        t: f64,
    },
    Error {
        code: ErrorCode,
        message: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        seq: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        retry_after: Option<u64>,
    },
}

impl ServerEvent<'_> {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("server events always serialize")
    }
}

/// Parse and validate one frame.
pub fn parse(text: &str) -> Result<(Option<u64>, ClientEvent), ProtocolError> {
    let envelope: Envelope = serde_json::from_str(text)
        .map_err(|e| ProtocolError::new(ErrorCode::InvalidEvent, format!("invalid event: {e}")))?;
    let seq = envelope.seq;
    validate(&envelope.event).map_err(|mut e| {
        e.seq = seq;
        e
    })?;
    Ok((seq, envelope.event))
}

fn delta(name: &str, value: f64) -> Result<(), ProtocolError> {
    if value.is_finite() && value.abs() <= MAX_DELTA {
        Ok(())
    } else {
        Err(ProtocolError::new(
            ErrorCode::OutOfRange,
            format!("{name} must be between -{MAX_DELTA} and {MAX_DELTA}"),
        ))
    }
}

fn key(name: &str) -> Result<(), ProtocolError> {
    keys::code(name).map(|_| ()).ok_or_else(|| {
        let shown: String = name.chars().take(32).collect();
        ProtocolError::new(ErrorCode::UnknownKey, format!("unknown key {shown:?}"))
    })
}

fn length(name: &str, value: &str, max: usize) -> Result<(), ProtocolError> {
    if value.is_empty() || value.len() > max {
        return Err(ProtocolError::new(
            ErrorCode::InvalidEvent,
            format!("{name} must be 1 to {max} bytes"),
        ));
    }
    Ok(())
}

fn validate(event: &ClientEvent) -> Result<(), ProtocolError> {
    use ClientEvent::*;
    match event {
        Move { dx, dy } | Scroll { dx, dy, .. } => {
            delta("dx", *dx)?;
            delta("dy", *dy)
        }
        Click { count, .. } if !(1..=3).contains(count) => Err(ProtocolError::new(
            ErrorCode::OutOfRange,
            "count must be 1 to 3",
        )),
        Zoom { steps } if *steps == 0 || steps.abs() > 10 => Err(ProtocolError::new(
            ErrorCode::OutOfRange,
            "steps must be 1 to 10 either way",
        )),
        KeyDown { key: k } | KeyUp { key: k } => key(k),
        Shortcut { keys } => {
            if keys.is_empty() || keys.len() > MAX_COMBO_KEYS {
                return Err(ProtocolError::new(
                    ErrorCode::OutOfRange,
                    format!("a shortcut has 1 to {MAX_COMBO_KEYS} keys"),
                ));
            }
            keys.iter().try_for_each(|k| key(k))
        }
        Text { text } => {
            if text.is_empty() || text.chars().count() > MAX_TEXT_CHARS {
                return Err(ProtocolError::new(
                    ErrorCode::OutOfRange,
                    format!("text must be 1 to {MAX_TEXT_CHARS} characters"),
                ));
            }
            if text
                .chars()
                .any(|c| c.is_control() && c != '\n' && c != '\t')
            {
                return Err(ProtocolError::new(
                    ErrorCode::InvalidEvent,
                    "text contains control characters",
                ));
            }
            Ok(())
        }
        Action { id } => length("id", id, 64),
        Auth {
            device_id,
            client_nonce,
            proof,
        } => {
            length("device_id", device_id, 64)?;
            length("client_nonce", client_nonce, 64)?;
            length("proof", proof, 64)
        }
        Pair {
            device_name,
            client_nonce,
            proof,
            ..
        } => {
            length("device_name", device_name, 128)?;
            length("client_nonce", client_nonce, 64)?;
            length("proof", proof, 64)
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_documented_examples() {
        for (json, expected) in [
            (
                r#"{"type":"move","dx":20,"dy":10}"#,
                ClientEvent::Move { dx: 20.0, dy: 10.0 },
            ),
            (
                r#"{"type":"click","button":"left"}"#,
                ClientEvent::Click {
                    button: Button::Left,
                    count: 1,
                },
            ),
            (
                r#"{"type":"button_down","button":"left"}"#,
                ClientEvent::ButtonDown {
                    button: Button::Left,
                },
            ),
            (
                r#"{"type":"scroll","dx":0,"dy":-120}"#,
                ClientEvent::Scroll {
                    dx: 0.0,
                    dy: -120.0,
                    finish: false,
                },
            ),
            (
                r#"{"type":"key_down","key":"CTRL"}"#,
                ClientEvent::KeyDown { key: "CTRL".into() },
            ),
            (
                r#"{"type":"media","action":"play_pause"}"#,
                ClientEvent::Media {
                    action: MediaAction::PlayPause,
                },
            ),
        ] {
            assert_eq!(parse(json).unwrap(), (None, expected), "{json}");
        }
    }

    #[test]
    fn keeps_the_sequence_number() {
        assert_eq!(
            parse(r#"{"type":"release_all","seq":7}"#).unwrap().0,
            Some(7)
        );
    }

    #[test]
    fn rejects_bad_events() {
        let code = |s: &str| parse(s).unwrap_err().code;
        assert_eq!(code("nope"), ErrorCode::InvalidEvent);
        assert_eq!(code(r#"{"type":"format_disk"}"#), ErrorCode::InvalidEvent);
        assert_eq!(code(r#"{"type":"move","dx":1}"#), ErrorCode::InvalidEvent);
        assert_eq!(
            code(r#"{"type":"move","dx":99999,"dy":0}"#),
            ErrorCode::OutOfRange
        );
        assert_eq!(
            code(r#"{"type":"move","dx":1e999,"dy":0}"#),
            ErrorCode::InvalidEvent
        );
        assert_eq!(
            code(r#"{"type":"key_down","key":"NOPE"}"#),
            ErrorCode::UnknownKey
        );
        assert_eq!(
            code(r#"{"type":"shortcut","keys":[]}"#),
            ErrorCode::OutOfRange
        );
        assert_eq!(
            code(r#"{"type":"click","button":"left","count":9}"#),
            ErrorCode::OutOfRange
        );
        assert_eq!(
            code("{\"type\":\"text\",\"text\":\"a\\u001b[\"}"),
            ErrorCode::InvalidEvent
        );
    }

    #[test]
    fn errors_carry_the_sequence_number() {
        assert_eq!(
            parse(r#"{"type":"zoom","steps":0,"seq":3}"#)
                .unwrap_err()
                .seq,
            Some(3)
        );
    }
}
