//! Attempt limit: after too many recent failures, the device or the targeted
//! person must go through the PIN code for a while.
//!
//! Two counters, over a sliding window:
//! - per **device** (site + device): someone chaining attempts
//!   with photos or videos;
//! - per **targeted person**: the person recognised on the front-facing
//!   captures before the decision (`LiveSession::candidate`). Someone trying to
//!   clock in on behalf of a colleague from several phones is stopped too.
//!
//! A success resets the device's counter and that of the recognised
//! person, not those of other people targeted from this device.
//! In memory: a restart clears the counters (prototype).

use std::{
    collections::{HashMap, VecDeque},
    sync::Mutex,
    time::{Duration, Instant},
};

use serde::Serialize;

/// Beyond this, entries with no recent failure are purged.
const MAX_KEYS: usize = 10_000;

#[derive(Debug, Clone, Serialize)]
pub struct LimitConfig {
    /// Sliding window, and therefore the maximum lockout duration.
    pub window_s: u64,
    /// Failures tolerated per device within the window (0: no limit).
    pub max_device_failures: usize,
    /// Failures tolerated per targeted person within the window (0: no limit).
    pub max_person_failures: usize,
}

impl Default for LimitConfig {
    fn default() -> Self {
        Self { window_s: 900, max_device_failures: 5, max_person_failures: 3 }
    }
}

/// What a failure has just locked out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lockout {
    Device,
    Person(String),
}

pub struct Limiter {
    pub cfg: LimitConfig,
    failures: Mutex<HashMap<String, VecDeque<Instant>>>,
}

fn device_key(site: &str, device: &str) -> String {
    format!("d\u{1f}{site}\u{1f}{device}")
}

fn person_key(site: &str, person: &str) -> String {
    format!("p\u{1f}{site}\u{1f}{person}")
}

impl Limiter {
    pub fn new(cfg: LimitConfig) -> Self {
        Self { cfg, failures: Mutex::new(HashMap::new()) }
    }

    fn window(&self) -> Duration {
        Duration::from_secs(self.cfg.window_s)
    }

    /// Seconds before a retry is allowed, if the key is locked out.
    fn retry_after(&self, key: &str, max: usize, now: Instant) -> Option<u64> {
        if max == 0 {
            return None;
        }
        let map = self.failures.lock().expect("verrou");
        let q = map.get(key)?;
        let recent: Vec<&Instant> = q.iter().filter(|t| now.duration_since(**t) < self.window()).collect();
        // Locked out while `max` failures remain in the window: until the
        // oldest of these last `max` leaves it.
        (recent.len() >= max).then(|| {
            let oldest = recent[recent.len() - max];
            (self.window() - now.duration_since(*oldest)).as_secs().max(1)
        })
    }

    pub fn device_retry_after(&self, site: &str, device: &str, now: Instant) -> Option<u64> {
        self.retry_after(&device_key(site, device), self.cfg.max_device_failures, now)
    }

    pub fn person_retry_after(&self, site: &str, person: &str, now: Instant) -> Option<u64> {
        self.retry_after(&person_key(site, person), self.cfg.max_person_failures, now)
    }

    /// Records a failure. Returns what this failure has just locked out.
    pub fn failure(&self, site: &str, device: &str, person: Option<&str>, now: Instant) -> Vec<Lockout> {
        let mut keys = vec![(device_key(site, device), self.cfg.max_device_failures, Lockout::Device)];
        if let Some(p) = person {
            keys.push((person_key(site, p), self.cfg.max_person_failures, Lockout::Person(p.to_owned())));
        }
        let mut locked = Vec::new();
        {
            let mut map = self.failures.lock().expect("verrou");
            if map.len() > MAX_KEYS {
                let window = self.window();
                map.retain(|_, q| q.back().is_some_and(|t| now.duration_since(*t) < window));
            }
            for (key, max, _) in &keys {
                let q = map.entry(key.clone()).or_default();
                while q.front().is_some_and(|t| now.duration_since(*t) >= self.window()) {
                    q.pop_front();
                }
                q.push_back(now);
                while q.len() > max.max(&1) * 2 {
                    q.pop_front();
                }
            }
        }
        for (key, max, what) in keys {
            // Locked out now, and not already before this failure.
            let count = self.failures.lock().expect("verrou").get(&key).map_or(0, |q| q.len());
            if max > 0 && count == max {
                locked.push(what);
            }
        }
        locked
    }

    /// A success clears the failures of the device and of the recognised person.
    pub fn success(&self, site: &str, device: &str, person: &str) {
        let mut map = self.failures.lock().expect("verrou");
        map.remove(&device_key(site, device));
        map.remove(&person_key(site, person));
    }

    /// Devices and people currently locked out (for monitoring).
    pub fn blocked(&self, now: Instant) -> Vec<(String, String, String, u64)> {
        let keys: Vec<String> = self.failures.lock().expect("verrou").keys().cloned().collect();
        keys.into_iter()
            .filter_map(|k| {
                let mut parts = k.split('\u{1f}');
                let (kind, site, id) = (parts.next()?, parts.next()?, parts.next()?);
                let max = if kind == "d" { self.cfg.max_device_failures } else { self.cfg.max_person_failures };
                let kind = if kind == "d" { "device" } else { "person" };
                self.retry_after(&k, max, now).map(|s| (kind.to_owned(), site.to_owned(), id.to_owned(), s))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limiter() -> Limiter {
        Limiter::new(LimitConfig { window_s: 60, max_device_failures: 3, max_person_failures: 2 })
    }

    #[test]
    fn device_is_blocked_after_too_many_failures_then_released() {
        let l = limiter();
        let t0 = Instant::now();
        assert!(l.failure("s", "phone", None, t0).is_empty());
        assert!(l.failure("s", "phone", None, t0 + Duration::from_secs(1)).is_empty());
        assert_eq!(l.device_retry_after("s", "phone", t0 + Duration::from_secs(2)), None);
        assert_eq!(l.failure("s", "phone", None, t0 + Duration::from_secs(2)), vec![Lockout::Device]);
        assert_eq!(l.device_retry_after("s", "phone", t0 + Duration::from_secs(3)), Some(57));
        assert_eq!(l.device_retry_after("s", "other", t0 + Duration::from_secs(3)), None, "un autre appareil");
        assert_eq!(l.device_retry_after("s2", "phone", t0 + Duration::from_secs(3)), None, "un autre site");
        // The first failure leaves the window: free again.
        assert_eq!(l.device_retry_after("s", "phone", t0 + Duration::from_secs(61)), None);
    }

    #[test]
    fn a_targeted_person_is_blocked_across_devices() {
        let l = limiter();
        let t0 = Instant::now();
        l.failure("s", "phone-a", Some("p001"), t0);
        let locked = l.failure("s", "phone-b", Some("p001"), t0);
        assert_eq!(locked, vec![Lockout::Person("p001".into())]);
        assert!(l.person_retry_after("s", "p001", t0).is_some());
        assert!(l.person_retry_after("s", "p002", t0).is_none());
        assert!(l.device_retry_after("s", "phone-a", t0).is_none());
        let blocked = l.blocked(t0);
        assert_eq!(blocked.len(), 1);
        assert_eq!((blocked[0].0.as_str(), blocked[0].2.as_str()), ("person", "p001"));
    }

    #[test]
    fn success_clears_only_the_device_and_the_recognised_person() {
        let l = limiter();
        let t0 = Instant::now();
        l.failure("s", "phone", Some("victim"), t0);
        l.failure("s", "phone", None, t0);
        l.success("s", "phone", "attacker");
        // The device starts again from zero, but the failure on the victim still counts.
        l.failure("s", "phone-b", Some("victim"), t0);
        assert!(l.person_retry_after("s", "victim", t0).is_some());
        assert!(l.device_retry_after("s", "phone", t0).is_none());
    }

    #[test]
    fn zero_disables_the_limit() {
        let l = Limiter::new(LimitConfig { window_s: 60, max_device_failures: 0, max_person_failures: 0 });
        let t0 = Instant::now();
        for _ in 0..10 {
            assert!(l.failure("s", "phone", Some("p"), t0).is_empty());
        }
        assert!(l.device_retry_after("s", "phone", t0).is_none());
    }
}
