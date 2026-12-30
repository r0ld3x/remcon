//! Enigo backend: X11 and wlroots.

use anyhow::{Context, Result};
use enigo::{Axis, Button as EnigoButton, Coordinate, Direction, Enigo, Keyboard, Mouse, Settings};

use super::{NOTCH, Remainder};
use crate::{config::BackendChoice, protocol::Button};

pub struct Native {
    enigo: Enigo,
    /// Scroll units per step understood by this platform.
    units_per_step: f64,
    motion: (Remainder, Remainder),
    wheel: (Remainder, Remainder),
}

fn direction(pressed: bool) -> Direction {
    if pressed {
        Direction::Press
    } else {
        Direction::Release
    }
}

impl Native {
    pub fn open(choice: BackendChoice) -> Result<Self> {
        let mut settings = Settings::default();
        // Enigo sends every event to each display server it can reach, which would
        // double all input under XWayland, so the unwanted one is made unreachable.
        const NONE: &str = "remcon-disabled";
        let wlroots = choice == BackendChoice::Wlroots;
        if wlroots {
            settings.x11_display = Some(NONE.into());
        } else {
            settings.wayland_display = Some(NONE.into());
        }
        let enigo = Enigo::new(&settings).with_context(|| {
            if wlroots {
                "the compositor offers no virtual input protocol"
            } else {
                "cannot reach the X11 display"
            }
        })?;
        Ok(Self {
            enigo,
            // wlroots takes pixels (about 15 per notch); X11 takes whole notches.
            units_per_step: if wlroots { NOTCH / 15.0 } else { NOTCH },
            motion: Default::default(),
            wheel: Default::default(),
        })
    }

    pub fn motion(&mut self, dx: f64, dy: f64) -> Result<()> {
        let (x, y) = (self.motion.0.take(dx), self.motion.1.take(dy));
        if (x, y) != (0, 0) {
            self.enigo.move_mouse(x, y, Coordinate::Rel)?;
        }
        Ok(())
    }

    pub fn scroll(&mut self, dx: f64, dy: f64, finish: bool) -> Result<()> {
        let x = self.wheel.0.take(dx / self.units_per_step);
        let y = self.wheel.1.take(dy / self.units_per_step);
        if y != 0 {
            self.enigo.scroll(y, Axis::Vertical)?;
        }
        if x != 0 {
            self.enigo.scroll(x, Axis::Horizontal)?;
        }
        if finish {
            self.wheel = Default::default();
        }
        Ok(())
    }

    pub fn button(&mut self, button: Button, pressed: bool) -> Result<()> {
        let button = match button {
            Button::Left => EnigoButton::Left,
            Button::Right => EnigoButton::Right,
            Button::Middle => EnigoButton::Middle,
            Button::Back => EnigoButton::Back,
            Button::Forward => EnigoButton::Forward,
        };
        Ok(self.enigo.button(button, direction(pressed))?)
    }

    pub fn key(&mut self, code: u16, pressed: bool) -> Result<()> {
        // X keycodes are evdev codes shifted by 8.
        Ok(self.enigo.raw(code + 8, direction(pressed))?)
    }

    pub fn text(&mut self, text: &str) -> Result<()> {
        Ok(self.enigo.text(text)?)
    }
}
