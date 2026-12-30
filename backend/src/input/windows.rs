//! Windows backend: SendInput directly.
//!
//! Enigo's Windows code only reaches the main monitor, scrolls in whole notches
//! and gets the Windows, Pause and some extended keys wrong when given key positions.

use anyhow::Result;
use windows_sys::Win32::{
    Foundation::POINT,
    UI::{
        Input::KeyboardAndMouse::*,
        WindowsAndMessaging::{
            GetCursorPos, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
            SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
        },
    },
};

use super::{NOTCH, Remainder};
use crate::{config::BackendChoice, keys, protocol::Button};

#[derive(Default)]
pub struct Native {
    motion: (Remainder, Remainder),
    wheel: (Remainder, Remainder),
}

fn send(inputs: &[INPUT]) {
    // SAFETY: the pointer and length describe a valid slice of INPUT.
    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
    if sent as usize != inputs.len() {
        // The lock screen and administrator prompts refuse input. It works again after.
        tracing::debug!("Windows did not accept the input");
    }
}

fn mouse(flags: MOUSE_EVENT_FLAGS, dx: i32, dy: i32, data: i32) {
    send(&[INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data as _,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }]);
}

fn keyboard(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS, pressed: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: if pressed {
                    flags
                } else {
                    flags | KEYEVENTF_KEYUP
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// Position on the whole desktop in the 0..65536 units SendInput expects, rounded
/// up so that Windows' own rounding down gives back the same pixel.
fn normalise(position: i32, origin: i32, size: i32) -> i32 {
    let size = i64::from(size.max(1));
    let offset = (i64::from(position) - i64::from(origin)).clamp(0, size - 1);
    ((offset * 65536 + size - 1) / size) as i32
}

impl Native {
    pub fn open(_: BackendChoice) -> Result<Self> {
        Ok(Self::default())
    }

    pub fn motion(&mut self, dx: f64, dy: f64) -> Result<()> {
        let (x, y) = (self.motion.0.take(dx), self.motion.1.take(dy));
        if (x, y) == (0, 0) {
            return Ok(());
        }
        // Relative events would be accelerated a second time by Windows, so move to
        // a computed position, on whichever monitor that is.
        let mut now = POINT { x: 0, y: 0 };
        // SAFETY: plain calls; `now` outlives the call that fills it.
        let (known, left, top, width, height) = unsafe {
            (
                GetCursorPos(&mut now) != 0,
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            )
        };
        if known {
            mouse(
                MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                normalise(now.x.saturating_add(x), left, width),
                normalise(now.y.saturating_add(y), top, height),
                0,
            );
        }
        Ok(())
    }

    pub fn scroll(&mut self, dx: f64, dy: f64, finish: bool) -> Result<()> {
        // Windows also counts 120 units per notch and accepts fractions of one.
        const { assert!(NOTCH == 120.0) };
        let (x, y) = (self.wheel.0.take(dx), self.wheel.1.take(dy));
        if y != 0 {
            mouse(MOUSEEVENTF_WHEEL, 0, 0, -y);
        }
        if x != 0 {
            mouse(MOUSEEVENTF_HWHEEL, 0, 0, x);
        }
        if finish {
            self.wheel = Default::default();
        }
        Ok(())
    }

    pub fn button(&mut self, button: Button, pressed: bool) -> Result<()> {
        let (down, up, data) = match button {
            Button::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0),
            Button::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0),
            Button::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0),
            Button::Back => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 1),
            Button::Forward => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 2),
        };
        mouse(if pressed { down } else { up }, 0, 0, data);
        Ok(())
    }

    pub fn key(&mut self, code: u16, pressed: bool) -> Result<()> {
        if let Some(vk) = keys::windows_virtual_key(code) {
            send(&[keyboard(vk, 0, 0, pressed)]);
        } else if let Some((scan, extended)) = keys::windows_scan(code) {
            let flags = if extended { KEYEVENTF_EXTENDEDKEY } else { 0 };
            send(&[keyboard(0, scan, KEYEVENTF_SCANCODE | flags, pressed)]);
        } else {
            tracing::debug!("key {code} does not exist on Windows");
        }
        Ok(())
    }

    pub fn text(&mut self, text: &str) -> Result<()> {
        let mut inputs = Vec::with_capacity(text.len() * 2);
        for c in text.chars() {
            let control = match c {
                '\n' => Some(VK_RETURN),
                '\t' => Some(VK_TAB),
                _ => None,
            };
            if let Some(vk) = control {
                inputs.extend([true, false].map(|down| keyboard(vk, 0, 0, down)));
                continue;
            }
            for &mut unit in c.encode_utf16(&mut [0; 2]) {
                inputs.extend([true, false].map(|down| keyboard(0, unit, KEYEVENTF_UNICODE, down)));
            }
        }
        send(&inputs);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_survive_the_round_trip() {
        for (origin, size) in [(0, 1366), (0, 1920), (-1920, 4480), (-1080, 3000)] {
            for p in origin..origin + size {
                let n = i64::from(normalise(p, origin, size));
                assert_eq!((n * i64::from(size) / 65536) as i32 + origin, p);
            }
        }
    }
}
