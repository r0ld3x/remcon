//! Pairing codes, paired devices and the challenge-response handshake.
//!
//! No secret crosses the network: both sides prove knowledge of a code or key
//! with HMAC-SHA256 over fresh nonces from each side.

use std::{
    net::IpAddr,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::Result;

use crate::{
    config::{Device, State},
    protocol::{ErrorCode, PairMethod, ProtocolError},
    security::{AttemptGuard, random_id, random_pin, sign, verify},
};

const MAX_DEVICES: usize = 32;
/// Wrong PINs from all addresses together before the PIN is replaced.
const PIN_FAILURES: u32 = 10;

#[derive(Debug, Clone)]
pub struct PairingCode {
    pub token: String,
    pub pin: String,
    pub expires: Instant,
    failures: u32,
}

impl PairingCode {
    fn new(lifetime: Duration) -> Self {
        Self {
            token: random_id(16),
            pin: random_pin(),
            expires: Instant::now() + lifetime,
            failures: 0,
        }
    }
}

struct Inner {
    state: State,
    code: Option<PairingCode>,
    guard: AttemptGuard,
}

pub struct Pairing {
    inner: Mutex<Inner>,
    path: PathBuf,
    lifetime: Duration,
}

/// Proof that a phone authenticated, plus the server's own proof for it.
#[derive(Debug)]
pub struct Authenticated {
    pub device_id: String,
    pub device_name: String,
    pub server_proof: String,
}

impl Pairing {
    pub fn new(state: State, path: PathBuf, lifetime: Duration) -> Self {
        let inner = Inner {
            state,
            code: None,
            guard: AttemptGuard::default(),
        };
        Self {
            inner: Mutex::new(inner),
            path,
            lifetime,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn server_id(&self) -> String {
        self.lock().state.server_id.clone()
    }

    /// Start a fresh pairing window, replacing any earlier code.
    pub fn open(&self) -> PairingCode {
        let code = PairingCode::new(self.lifetime);
        self.lock().code = Some(code.clone());
        code
    }

    pub fn close(&self) {
        self.lock().code = None;
    }

    pub fn current(&self) -> Option<PairingCode> {
        let mut inner = self.lock();
        inner.code = inner.code.take().filter(|c| c.expires > Instant::now());
        inner.code.clone()
    }

    pub fn devices(&self) -> Vec<Device> {
        self.lock().state.devices.clone()
    }

    pub fn remove_device(&self, id: &str) -> Result<bool> {
        let mut inner = self.lock();
        let before = inner.state.devices.len();
        inner.state.devices.retain(|d| d.id != id);
        let removed = inner.state.devices.len() != before;
        if removed {
            inner.state.save(&self.path)?;
        }
        Ok(removed)
    }

    pub fn portal_token(&self) -> Option<String> {
        self.lock().state.portal_token.clone()
    }

    pub fn set_portal_token(&self, token: Option<String>) -> Result<()> {
        let mut inner = self.lock();
        if inner.state.portal_token != token {
            inner.state.portal_token = token;
            inner.state.save(&self.path)?;
        }
        Ok(())
    }

    fn check_lockout(inner: &mut Inner, ip: IpAddr) -> Result<(), ProtocolError> {
        match inner.guard.locked(ip, Instant::now()) {
            Some(left) => Err(ProtocolError::new(
                ErrorCode::TooManyAttempts,
                format!("too many attempts; try again in {} s", left.as_secs() + 1),
            )),
            None => Ok(()),
        }
    }

    /// Pair a new phone. The new device's secret is derived on both sides.
    pub fn pair(
        &self,
        ip: IpAddr,
        method: PairMethod,
        name: &str,
        server_nonce: &str,
        client_nonce: &str,
        proof: &str,
    ) -> Result<Authenticated, ProtocolError> {
        let mut inner = self.lock();
        Self::check_lockout(&mut inner, ip)?;
        inner.code = inner.code.take().filter(|c| c.expires > Instant::now());
        let Some(code) = inner.code.as_mut() else {
            return Err(ProtocolError::new(
                ErrorCode::PairingClosed,
                "pairing is closed; ask for a new code on the laptop",
            ));
        };
        let key = match method {
            PairMethod::Qr => code.token.clone(),
            PairMethod::Pin => code.pin.clone(),
        };
        if !verify(&key, &["remcon-pair", server_nonce, client_nonce], proof) {
            code.failures += 1;
            if code.failures >= PIN_FAILURES {
                inner.code = None;
                tracing::warn!("too many wrong pairing codes; pairing closed");
            }
            inner.guard.failed(ip, Instant::now());
            return Err(ProtocolError::new(
                ErrorCode::PairingFailed,
                "that code is not right",
            ));
        }

        let id = random_id(12);
        let secret = sign(&key, &["remcon-device", server_nonce, client_nonce, &id]);
        let server_proof = sign(&secret, &["remcon-paired", client_nonce, server_nonce]);
        let name: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        if inner.state.devices.len() >= MAX_DEVICES {
            inner.state.devices.remove(0);
        }
        inner.state.devices.push(Device {
            id: id.clone(),
            name: name.clone(),
            secret,
            paired_at: now,
        });
        if let Err(e) = inner.state.save(&self.path) {
            inner.state.devices.pop();
            tracing::error!("cannot save the paired device: {e:#}");
            return Err(ProtocolError::new(
                ErrorCode::PairingFailed,
                "the laptop could not save the pairing",
            ));
        }
        // Each code pairs one phone.
        inner.code = None;
        inner.guard.succeeded(ip);
        Ok(Authenticated {
            device_id: id,
            device_name: name,
            server_proof,
        })
    }

    /// Check a returning phone.
    pub fn authenticate(
        &self,
        ip: IpAddr,
        device_id: &str,
        server_nonce: &str,
        client_nonce: &str,
        proof: &str,
    ) -> Result<Authenticated, ProtocolError> {
        let mut inner = self.lock();
        Self::check_lockout(&mut inner, ip)?;
        let Some(device) = inner
            .state
            .devices
            .iter()
            .find(|d| d.id == device_id)
            .cloned()
        else {
            inner.guard.failed(ip, Instant::now());
            return Err(ProtocolError::new(
                ErrorCode::UnknownDevice,
                "this phone is not paired with this laptop",
            ));
        };
        if !verify(
            &device.secret,
            &["remcon-auth", server_nonce, client_nonce, device_id],
            proof,
        ) {
            inner.guard.failed(ip, Instant::now());
            return Err(ProtocolError::new(
                ErrorCode::AuthFailed,
                "authentication failed",
            ));
        }
        inner.guard.succeeded(ip);
        let server_proof = sign(
            &device.secret,
            &["remcon-server", client_nonce, server_nonce],
        );
        Ok(Authenticated {
            device_id: device.id,
            device_name: device.name,
            server_proof,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IP: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 168, 43, 1));

    fn pairing(lifetime: Duration) -> Pairing {
        let path = std::env::temp_dir().join(format!("remcon-{}/state.json", random_id(8)));
        Pairing::new(State::load(&path).unwrap(), path, lifetime)
    }

    fn proof(code: &str) -> String {
        sign(code, &["remcon-pair", "sn", "cn"])
    }

    #[test]
    fn pair_then_authenticate() {
        let p = pairing(Duration::from_secs(60));
        let code = p.open();
        let new = p
            .pair(IP, PairMethod::Qr, "Phone", "sn", "cn", &proof(&code.token))
            .unwrap();
        // The phone derives the same secret without it ever being sent.
        let secret = sign(&code.token, &["remcon-device", "sn", "cn", &new.device_id]);
        assert!(verify(
            &secret,
            &["remcon-paired", "cn", "sn"],
            &new.server_proof
        ));

        let auth = sign(&secret, &["remcon-auth", "s2", "c2", &new.device_id]);
        let back = p
            .authenticate(IP, &new.device_id, "s2", "c2", &auth)
            .unwrap();
        assert_eq!(back.device_name, "Phone");
        assert!(verify(
            &secret,
            &["remcon-server", "c2", "s2"],
            &back.server_proof
        ));
        // A recorded proof is useless against a new nonce.
        let replay = p
            .authenticate(IP, &new.device_id, "s3", "c2", &auth)
            .unwrap_err();
        assert_eq!(replay.code, ErrorCode::AuthFailed);

        assert!(p.remove_device(&new.device_id).unwrap());
        let gone = p
            .authenticate(IP, &new.device_id, "s2", "c2", &auth)
            .unwrap_err();
        assert_eq!(gone.code, ErrorCode::UnknownDevice);
    }

    #[test]
    fn a_code_works_once() {
        let p = pairing(Duration::from_secs(60));
        let code = p.open();
        p.pair(IP, PairMethod::Pin, "A", "sn", "cn", &proof(&code.pin))
            .unwrap();
        let again = p
            .pair(IP, PairMethod::Pin, "B", "sn", "cn", &proof(&code.pin))
            .unwrap_err();
        assert_eq!(again.code, ErrorCode::PairingClosed);
    }

    #[test]
    fn codes_expire() {
        let p = pairing(Duration::ZERO);
        let code = p.open();
        let e = p
            .pair(IP, PairMethod::Qr, "A", "sn", "cn", &proof(&code.token))
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::PairingClosed);
    }

    #[test]
    fn guessing_is_stopped() {
        let p = pairing(Duration::from_secs(60));
        let code = p.open();
        for _ in 0..AttemptGuard::MAX_FAILURES {
            let e = p
                .pair(IP, PairMethod::Pin, "A", "sn", "cn", &proof("x"))
                .unwrap_err();
            assert_eq!(e.code, ErrorCode::PairingFailed);
        }
        // Even the right PIN is refused during the lockout.
        let e = p
            .pair(IP, PairMethod::Pin, "A", "sn", "cn", &proof(&code.pin))
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::TooManyAttempts);
        // Spreading guesses over addresses closes pairing altogether.
        for last in 2..=6 {
            let ip = IpAddr::from([192, 168, 43, last]);
            p.pair(ip, PairMethod::Pin, "A", "sn", "cn", &proof("x"))
                .unwrap_err();
        }
        assert!(p.current().is_none());
    }
}
