//! XDG RemoteDesktop portal backend, for KDE Plasma and GNOME on Wayland.
//!
//! Enigo's own libei support sleeps for at least 20 ms per event and asks for
//! permission on every start, so this talks to the portal directly.

use anyhow::{Context, Result, bail};
use ashpd::{
    AppID,
    desktop::{
        PersistMode, Session,
        remote_desktop::{
            DeviceType, KeyState, NotifyPointerAxisOptions, RemoteDesktop, SelectDevicesOptions,
        },
    },
};
use futures_util::StreamExt;
use std::{str::FromStr, sync::Arc};
use tokio::sync::oneshot;

use super::{NOTCH, TokenStore};
use crate::{keys, protocol::Button};

/// Matches `packaging/dev.remcon.Server.desktop` and `setup.rs`.
const APP_ID: &str = "dev.remcon.Server";
/// Scroll distance of one wheel notch in the portal's units.
const NOTCH_DISTANCE: f64 = 10.0;

pub struct Portal {
    proxy: RemoteDesktop,
    session: Arc<Session<RemoteDesktop>>,
    closed: oneshot::Receiver<()>,
    /// KDE's portal takes vertical distances with the opposite sign (seen in Plasma 6.8).
    vertical: f64,
}

fn state(pressed: bool) -> KeyState {
    if pressed {
        KeyState::Pressed
    } else {
        KeyState::Released
    }
}

impl Portal {
    pub async fn open(tokens: &impl TokenStore) -> Result<Self> {
        crate::setup::register(false);
        // Gives the permission dialog a proper name. Fails harmlessly when the
        // desktop file is not installed or the name is already registered.
        if let Ok(id) = AppID::from_str(APP_ID)
            && let Err(e) = ashpd::register_host_app(id).await
        {
            tracing::debug!("running without a desktop identity: {e}");
        }
        let proxy = RemoteDesktop::new()
            .await
            .context("this desktop has no RemoteDesktop portal; is xdg-desktop-portal running?")?;
        let session = proxy
            .create_session(Default::default())
            .await
            .context("the desktop portal refused a session")?;
        let session = Arc::new(session);
        let (closed_tx, closed) = oneshot::channel();
        let watched = session.clone();
        tokio::spawn(async move {
            if let Ok(signals) = watched.receive_closed().await {
                let mut signals = std::pin::pin!(signals);
                if signals.next().await.is_some() {
                    let _ = closed_tx.send(());
                }
            }
        });

        let token = tokens.load();
        proxy
            .select_devices(
                &session,
                SelectDevicesOptions::default()
                    .set_devices(DeviceType::KEYBOARD | DeviceType::POINTER)
                    .set_persist_mode(PersistMode::ExplicitlyRevoked)
                    .set_restore_token(token.as_deref()),
            )
            .await?
            .response()?;
        let granted = proxy
            .start(&session, None, Default::default())
            .await
            .and_then(|r| r.response())
            .context("remote control was not allowed on the laptop")?;
        // Tokens are single use, so always keep the newest.
        tokens.store(granted.restore_token().map(ToOwned::to_owned));
        if !granted
            .devices()
            .contains(DeviceType::KEYBOARD | DeviceType::POINTER)
        {
            bail!("the desktop did not grant both mouse and keyboard control");
        }
        let kde = super::desktop().to_ascii_lowercase().contains("kde");
        Ok(Self {
            proxy,
            session,
            closed,
            vertical: if kde { -1.0 } else { 1.0 },
        })
    }

    pub async fn motion(&mut self, dx: f64, dy: f64) -> Result<()> {
        Ok(self
            .proxy
            .notify_pointer_motion(&self.session, dx, dy, Default::default())
            .await?)
    }

    pub async fn scroll(&mut self, dx: f64, dy: f64, finish: bool) -> Result<()> {
        let scale = NOTCH_DISTANCE / NOTCH;
        Ok(self
            .proxy
            .notify_pointer_axis(
                &self.session,
                dx * scale,
                dy * scale * self.vertical,
                NotifyPointerAxisOptions::default().set_finish(finish),
            )
            .await?)
    }

    pub async fn button(&mut self, button: Button, pressed: bool) -> Result<()> {
        // From linux/input-event-codes.h: BTN_LEFT and friends.
        let code = match button {
            Button::Left => 0x110,
            Button::Right => 0x111,
            Button::Middle => 0x112,
            Button::Back => 0x113,
            Button::Forward => 0x114,
        };
        Ok(self
            .proxy
            .notify_pointer_button(&self.session, code, state(pressed), Default::default())
            .await?)
    }

    pub async fn key(&mut self, code: u16, pressed: bool) -> Result<()> {
        Ok(self
            .proxy
            .notify_keyboard_keycode(
                &self.session,
                code.into(),
                state(pressed),
                Default::default(),
            )
            .await?)
    }

    pub async fn text(&mut self, text: &str) -> Result<()> {
        for c in text.chars() {
            let keysym = keys::keysym(c) as i32;
            for pressed in [true, false] {
                self.proxy
                    .notify_keyboard_keysym(
                        &self.session,
                        keysym,
                        state(pressed),
                        Default::default(),
                    )
                    .await?;
            }
        }
        Ok(())
    }

    pub async fn closed(&mut self) {
        if (&mut self.closed).await.is_err() {
            // The watcher itself failed; a broken session will show up as a call error.
            std::future::pending::<()>().await;
        }
    }
}
