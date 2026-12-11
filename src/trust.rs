//! Trust per person + device pair.
//!
//! A device only enters here with **proof** (non-exportable key, see
//! `device`), after a successful identification **with a head turn**.
//! Each new success with a head turn raises it:
//!
//! - `new`: never seen for this person, or revoked;
//! - `known`: at least `known_successes` successes;
//! - `trusted`: at least `successes` successes, on at least `days` different
//!   days. For this person and this device, the session starts with
//!   the **passive score** (like `auto` mode): no gesture if it is clear, with
//!   the head turn if it is doubtful. Roughly one session in `1 / spot_check`
//!   still asks for the head turn again (spot check).
//!
//! Trust is **revoked** (back to `new`) on the first failure targeting the
//! person from this device, on a suspicious image on the device, on the
//! person's lockout, or after `expiry_days` without use. An
//! administrator can also revoke it. Only the service decides: the client
//! cannot ask for a lighter mode.

use std::{
    collections::HashMap,
    sync::{Arc, RwLock},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};

/// One entry per pair: key `site\x1f person\x1f device`, value `Entry` as JSON.
const TRUST: TableDefinition<&str, &[u8]> = TableDefinition::new("trust");

const DAY_S: u64 = 86_400;

#[derive(Debug, Clone)]
pub struct TrustRules {
    /// `false`: never a relaxed mode (devices are still verified).
    pub enabled: bool,
    pub known_successes: u32,
    /// Successes with a head turn and different days needed to become `trusted`.
    pub successes: u32,
    pub days: u32,
    /// Share of a trusted device's sessions that ask for the head turn again.
    pub spot_check: f64,
    /// With no use for this long, the device starts again from zero.
    pub expiry_days: u64,
}

impl Default for TrustRules {
    fn default() -> Self {
        Self { enabled: true, known_successes: 3, successes: 10, days: 3, spot_check: 0.2, expiry_days: 30 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    New,
    Known,
    Trusted,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub site: String,
    pub person_id: String,
    pub key_id: String,
    /// Successes with a head turn (what raises the level).
    pub successes: u32,
    /// Different days (UTC) with at least one success with a head turn.
    pub days: u32,
    last_day: u64,
    /// Successes without a gesture, at the `trusted` level.
    pub passive_successes: u32,
    pub first_seen: u64,
    pub last_seen: u64,
}

/// A pair as displayed (demo, monitoring).
#[derive(Debug, Clone, Serialize)]
pub struct View {
    #[serde(flatten)]
    pub entry: Entry,
    pub level: Level,
}

/// What a success changed.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Report {
    pub key_id: String,
    pub before: Level,
    pub level: Level,
    pub successes: u32,
    pub days: u32,
    /// What is needed for `trusted`.
    pub needed_successes: u32,
    pub needed_days: u32,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn key(site: &str, person: &str, device: &str) -> String {
    format!("{site}\u{1f}{person}\u{1f}{device}")
}

pub struct TrustStore {
    pub rules: TrustRules,
    entries: RwLock<HashMap<String, Entry>>,
    db: Option<Arc<Database>>,
}

impl TrustStore {
    /// In-memory trust only.
    pub fn memory(rules: TrustRules) -> Self {
        Self { rules, entries: RwLock::new(HashMap::new()), db: None }
    }

    /// Trust stored in `db` (the gallery database), read back at startup.
    pub fn open(db: Option<Arc<Database>>, rules: TrustRules) -> Result<Self> {
        let Some(db) = db else { return Ok(Self::memory(rules)) };
        let tx = db.begin_write()?;
        tx.open_table(TRUST)?;
        tx.commit()?;
        let mut entries = HashMap::new();
        let tx = db.begin_read()?;
        for row in tx.open_table(TRUST)?.iter()? {
            let (k, v) = row?;
            let e: Entry = serde_json::from_slice(v.value()).context("entrée de confiance illisible")?;
            entries.insert(k.value().to_owned(), e);
        }
        Ok(Self { rules, entries: RwLock::new(entries), db: Some(db) })
    }

    pub fn level(&self, e: &Entry, now: u64) -> Level {
        let r = &self.rules;
        if now.saturating_sub(e.last_seen) > r.expiry_days * DAY_S {
            Level::New
        } else if e.successes >= r.successes && e.days >= r.days {
            Level::Trusted
        } else if e.successes >= r.known_successes {
            Level::Known
        } else {
            Level::New
        }
    }

    pub fn get(&self, site: &str, person: &str, device: &str) -> Option<Entry> {
        self.entries.read().expect("verrou").get(&key(site, person, device)).cloned()
    }

    /// The people for whom this device is trusted.
    pub fn trusted_people(&self, site: &str, device: &str, now: u64) -> Vec<String> {
        if !self.rules.enabled {
            return Vec::new();
        }
        self.entries
            .read()
            .expect("verrou")
            .values()
            .filter(|e| e.site == site && e.key_id == device && self.level(e, now) == Level::Trusted)
            .map(|e| e.person_id.clone())
            .collect()
    }

    /// Records a successful identification of `person` from `device`.
    /// `with_gesture`: the head turn was done (only this raises the level).
    pub fn record_success(&self, site: &str, person: &str, device: &str, with_gesture: bool, now: u64) -> Report {
        let k = key(site, person, device);
        let mut entries = self.entries.write().expect("verrou");
        let fresh = Entry {
            site: site.to_owned(),
            person_id: person.to_owned(),
            key_id: device.to_owned(),
            successes: 0,
            days: 0,
            last_day: 0,
            passive_successes: 0,
            first_seen: now,
            last_seen: now,
        };
        let mut e = entries.get(&k).cloned().unwrap_or_else(|| fresh.clone());
        let before = self.level(&e, now);
        // Too long without use: start again from zero.
        if now.saturating_sub(e.last_seen) > self.rules.expiry_days * DAY_S {
            e = fresh;
        }
        if with_gesture {
            e.successes += 1;
            let day = now / DAY_S;
            if day != e.last_day {
                e.days += 1;
                e.last_day = day;
            }
        } else {
            e.passive_successes += 1;
        }
        e.last_seen = now;
        let report = Report {
            key_id: device.to_owned(),
            before,
            level: self.level(&e, now),
            successes: e.successes,
            days: e.days,
            needed_successes: self.rules.successes,
            needed_days: self.rules.days,
        };
        // A passive success from an unknown device creates nothing (impossible
        // in practice: passive-first is reserved for trusted devices).
        if with_gesture || entries.contains_key(&k) {
            self.save(&k, &e);
            entries.insert(k, e);
        }
        report
    }

    /// Revokes trust for a pair. Returns `true` if it had any.
    pub fn revoke(&self, site: &str, person: &str, device: &str) -> bool {
        let k = key(site, person, device);
        let removed = self.entries.write().expect("verrou").remove(&k).is_some();
        if removed {
            self.delete(&[k]);
        }
        removed
    }

    /// Revokes trust for every person on this device.
    pub fn revoke_device(&self, site: &str, device: &str) -> usize {
        self.revoke_where(|e| e.site == site && e.key_id == device)
    }

    /// Revokes trust for all of this person's devices.
    pub fn revoke_person(&self, site: &str, person: &str) -> usize {
        self.revoke_where(|e| e.site == site && e.person_id == person)
    }

    /// Deletes a whole site (along with its gallery).
    pub fn clear_site(&self, site: &str) -> usize {
        self.revoke_where(|e| e.site == site)
    }

    fn revoke_where(&self, f: impl Fn(&Entry) -> bool) -> usize {
        let mut entries = self.entries.write().expect("verrou");
        let keys: Vec<String> = entries.iter().filter(|(_, e)| f(e)).map(|(k, _)| k.clone()).collect();
        for k in &keys {
            entries.remove(k);
        }
        self.delete(&keys);
        keys.len()
    }

    /// Per site: known devices (person + device pairs) and trusted ones.
    pub fn sites(&self, now: u64) -> HashMap<String, (usize, usize)> {
        let mut m: HashMap<String, (usize, usize)> = HashMap::new();
        for e in self.entries.read().expect("verrou").values() {
            let c = m.entry(e.site.clone()).or_default();
            c.0 += 1;
            if self.level(e, now) == Level::Trusted {
                c.1 += 1;
            }
        }
        m
    }

    /// A site's pairs, with their level.
    pub fn list(&self, site: &str, now: u64) -> Vec<View> {
        let mut v: Vec<View> = self
            .entries
            .read()
            .expect("verrou")
            .values()
            .filter(|e| e.site == site)
            .map(|e| View { entry: e.clone(), level: self.level(e, now) })
            .collect();
        v.sort_by(|a, b| (&a.entry.person_id, b.entry.last_seen).cmp(&(&b.entry.person_id, a.entry.last_seen)));
        v
    }

    fn save(&self, k: &str, e: &Entry) {
        let Some(db) = &self.db else { return };
        let write = || -> Result<()> {
            let bytes = serde_json::to_vec(e)?;
            let tx = db.begin_write()?;
            tx.open_table(TRUST)?.insert(k, bytes.as_slice())?;
            tx.commit()?;
            Ok(())
        };
        if let Err(err) = write() {
            tracing::error!(person = %e.person_id, device = %e.key_id, "confiance : écriture impossible : {err:#}");
        }
    }

    fn delete(&self, keys: &[String]) {
        let Some(db) = &self.db else { return };
        if keys.is_empty() {
            return;
        }
        let write = || -> Result<()> {
            let tx = db.begin_write()?;
            {
                let mut t = tx.open_table(TRUST)?;
                for k in keys {
                    t.remove(k.as_str())?;
                }
            }
            tx.commit()?;
            Ok(())
        };
        if let Err(err) = write() {
            tracing::error!("confiance : effacement impossible : {err:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: u64 = 1_765_000_000;

    fn store() -> TrustStore {
        TrustStore::memory(TrustRules { successes: 4, days: 2, known_successes: 2, ..TrustRules::default() })
    }

    #[test]
    fn a_device_climbs_with_head_turns_on_several_days() {
        let s = store();
        let r = s.record_success("a", "p001", "k-1", true, T0);
        assert_eq!((r.before, r.level, r.successes, r.days), (Level::New, Level::New, 1, 1));
        assert_eq!(s.record_success("a", "p001", "k-1", true, T0 + 60).level, Level::Known);
        // Four successes on the same day are not enough: two days are needed.
        s.record_success("a", "p001", "k-1", true, T0 + 120);
        let r = s.record_success("a", "p001", "k-1", true, T0 + 180);
        assert_eq!((r.level, r.successes, r.days), (Level::Known, 4, 1));
        assert!(s.trusted_people("a", "k-1", T0 + 200).is_empty());
        let r = s.record_success("a", "p001", "k-1", true, T0 + DAY_S);
        assert_eq!((r.before, r.level, r.days), (Level::Known, Level::Trusted, 2));
        assert_eq!(s.trusted_people("a", "k-1", T0 + DAY_S), vec!["p001".to_owned()]);
        // Only for this person, this device and this site.
        assert!(s.trusted_people("a", "k-2", T0 + DAY_S).is_empty());
        assert!(s.trusted_people("b", "k-1", T0 + DAY_S).is_empty());
        // A passive success does not raise the level, but counts as use.
        let r = s.record_success("a", "p001", "k-1", false, T0 + DAY_S + 10);
        assert_eq!((r.level, r.successes), (Level::Trusted, 5));
        // A passive success from an unknown device creates nothing.
        s.record_success("a", "p002", "k-9", false, T0);
        assert!(s.get("a", "p002", "k-9").is_none());
    }

    #[test]
    fn trust_is_lost_on_failure_lockout_inactivity_or_revocation() {
        let s = store();
        let climb = |person: &str, device: &str| {
            for d in 0..2 {
                for i in 0..2 {
                    s.record_success("a", person, device, true, T0 + d * DAY_S + i);
                }
            }
        };
        climb("p001", "k-1");
        climb("p002", "k-1");
        climb("p001", "k-2");
        let later = T0 + DAY_S + 100;
        assert_eq!(s.trusted_people("a", "k-1", later).len(), 2);
        // Failure targeting p001 from k-1.
        assert!(s.revoke("a", "p001", "k-1"));
        assert_eq!(s.trusted_people("a", "k-1", later), vec!["p002".to_owned()]);
        // Suspicious image on k-1: nobody is trusted on it any more.
        assert_eq!(s.revoke_device("a", "k-1"), 1);
        // Lockout of p001: their other devices too.
        assert_eq!(s.revoke_person("a", "p001"), 1);
        assert!(s.list("a", later).is_empty());
        // A month without use: the device starts again from zero.
        climb("p003", "k-3");
        let month = T0 + DAY_S + 31 * DAY_S;
        assert!(s.trusted_people("a", "k-3", month).is_empty());
        let r = s.record_success("a", "p003", "k-3", true, month);
        assert_eq!((r.before, r.level, r.successes, r.days), (Level::New, Level::New, 1, 1));
    }

    #[test]
    fn disabled_trust_never_relaxes() {
        let s = TrustStore::memory(TrustRules { enabled: false, successes: 1, days: 1, ..TrustRules::default() });
        s.record_success("a", "p001", "k-1", true, T0);
        assert!(s.trusted_people("a", "k-1", T0).is_empty());
    }
}
