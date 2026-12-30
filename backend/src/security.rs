//! Authentication primitives, brute-force protection and event rate limiting.

use std::{
    collections::HashMap,
    net::IpAddr,
    time::{Duration, Instant},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("the operating system provides random numbers");
    bytes
}

pub fn random_id(bytes: usize) -> String {
    URL_SAFE_NO_PAD.encode(&random_bytes::<32>()[..bytes.min(32)])
}

/// A uniformly distributed six-digit PIN.
pub fn random_pin() -> String {
    // Reject the tail so every PIN is equally likely.
    const LIMIT: u32 = u32::MAX - u32::MAX % 1_000_000;
    loop {
        let n = u32::from_le_bytes(random_bytes());
        if n < LIMIT {
            return format!("{:06}", n % 1_000_000);
        }
    }
}

fn mac(key: &str, parts: &[&str]) -> HmacSha256 {
    let mut mac = HmacSha256::new_from_slice(key.as_bytes()).expect("HMAC accepts any key length");
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            mac.update(b"|");
        }
        mac.update(part.as_bytes());
    }
    mac
}

/// Hex HMAC-SHA256 over `parts` joined with `|`.
pub fn sign(key: &str, parts: &[&str]) -> String {
    hex::encode(mac(key, parts).finalize().into_bytes())
}

/// Constant-time check of a hex proof.
pub fn verify(key: &str, parts: &[&str], proof: &str) -> bool {
    hex::decode(proof).is_ok_and(|p| mac(key, parts).verify_slice(&p).is_ok())
}

/// Token bucket. Never blocks: callers drop what does not fit.
pub struct RateLimiter {
    capacity: f64,
    per_second: f64,
    tokens: f64,
    last: Instant,
}

impl RateLimiter {
    pub fn new(per_second: f64, burst: f64, now: Instant) -> Self {
        Self {
            capacity: burst,
            per_second,
            tokens: burst,
            last: now,
        }
    }

    pub fn allow(&mut self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.last).as_secs_f64();
        self.last = now;
        self.tokens = (self.tokens + elapsed * self.per_second).min(self.capacity);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// Slows down guessing of PINs and device secrets, per address.
#[derive(Default)]
pub struct AttemptGuard {
    failures: HashMap<IpAddr, (u32, Instant)>,
}

impl AttemptGuard {
    pub const MAX_FAILURES: u32 = 5;
    pub const LOCKOUT: Duration = Duration::from_secs(60);

    /// Remaining lockout for this address, if any.
    pub fn locked(&mut self, ip: IpAddr, now: Instant) -> Option<Duration> {
        self.failures
            .retain(|_, (_, at)| now.saturating_duration_since(*at) < Self::LOCKOUT);
        let (count, at) = self.failures.get(&ip)?;
        (*count >= Self::MAX_FAILURES)
            .then(|| Self::LOCKOUT.saturating_sub(now.saturating_duration_since(*at)))
    }

    pub fn failed(&mut self, ip: IpAddr, now: Instant) {
        let entry = self.failures.entry(ip).or_insert((0, now));
        *entry = (entry.0 + 1, now);
    }

    pub fn succeeded(&mut self, ip: IpAddr) {
        self.failures.remove(&ip);
    }
}

/// WebSockets are not covered by the same-origin policy, so check who opened this one.
/// Native clients send no `Origin`; the Android app uses `tauri.localhost`.
pub fn origin_allowed(origin: Option<&str>, host: Option<&str>) -> bool {
    let Some(origin) = origin else { return true };
    if matches!(
        origin,
        "http://tauri.localhost" | "https://tauri.localhost" | "tauri://localhost"
    ) {
        return true;
    }
    match (origin.strip_prefix("http://"), host) {
        (Some(authority), Some(host)) => authority.eq_ignore_ascii_case(host),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_matches_a_known_vector() {
        // RFC 4231 test case 2.
        assert_eq!(
            sign("Jefe", &["what do ya want for nothing?"]),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert!(verify("k", &["a", "b"], &sign("k", &["a", "b"])));
        assert!(!verify("k", &["a", "c"], &sign("k", &["a", "b"])));
        assert!(!verify("k", &["a"], "not hex"));
        assert!(!verify("k", &["a"], ""));
    }

    #[test]
    fn rate_limiter_refills() {
        let t = Instant::now();
        let mut r = RateLimiter::new(10.0, 2.0, t);
        assert!(r.allow(t) && r.allow(t) && !r.allow(t));
        assert!(r.allow(t + Duration::from_millis(150)));
        assert!(!r.allow(t + Duration::from_millis(150)));
    }

    #[test]
    fn guard_locks_only_the_guessing_address() {
        let (a, b) = ("10.0.0.1".parse().unwrap(), "10.0.0.2".parse().unwrap());
        let t = Instant::now();
        let mut g = AttemptGuard::default();
        for _ in 0..AttemptGuard::MAX_FAILURES {
            assert!(g.locked(a, t).is_none());
            g.failed(a, t);
        }
        assert!(g.locked(a, t).is_some());
        assert!(g.locked(b, t).is_none());
        assert!(g.locked(a, t + AttemptGuard::LOCKOUT).is_none());
    }

    #[test]
    fn foreign_origins_are_refused() {
        let host = Some("192.168.43.10:47800");
        assert!(origin_allowed(None, host));
        assert!(origin_allowed(Some("http://192.168.43.10:47800"), host));
        assert!(origin_allowed(Some("http://tauri.localhost"), host));
        assert!(!origin_allowed(Some("https://evil.example"), host));
        assert!(!origin_allowed(Some("null"), host));
    }

    #[test]
    fn pins_have_six_digits() {
        for _ in 0..200 {
            let pin = random_pin();
            assert!(pin.len() == 6 && pin.bytes().all(|b| b.is_ascii_digit()));
        }
    }
}
