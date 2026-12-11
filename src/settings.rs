//! Decision settings that an administrator can change while the service runs.
//!
//! The environment variables give the startup values. `PATCH /v1/admin/settings`
//! changes the threshold, the margin, the liveness mode, the passive threshold
//! and frames, and the number of head turns; new sessions use them at once
//! (a session in progress keeps the settings it started with). They are saved
//! in the gallery database, so they survive a restart; `DELETE` goes back to the
//! startup values. The recognition model is not among them: changing it means
//! enrolling everyone again, so it stays a startup choice.

use std::sync::{Arc, RwLock};

use anyhow::{Context, Result};
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::live::{Config, LivenessMode};

const SETTINGS: TableDefinition<&str, &[u8]> = TableDefinition::new("settings");
const KEY: &str = "live";

/// The settings that can change at run time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Tunable {
    pub threshold: f32,
    pub margin: f32,
    pub liveness: LivenessMode,
    pub passive_threshold: f32,
    pub passive_frames: usize,
    pub challenge_steps: usize,
}

impl Tunable {
    fn of(cfg: &Config) -> Tunable {
        Tunable {
            threshold: cfg.threshold,
            margin: cfg.margin,
            liveness: cfg.liveness,
            passive_threshold: cfg.passive_threshold,
            passive_frames: cfg.passive_frames,
            challenge_steps: cfg.challenge_steps,
        }
    }

    fn apply_to(&self, cfg: &mut Config) {
        cfg.threshold = self.threshold;
        cfg.margin = self.margin;
        cfg.liveness = self.liveness;
        cfg.passive_threshold = self.passive_threshold;
        cfg.passive_frames = self.passive_frames;
        cfg.challenge_steps = self.challenge_steps;
    }

    fn report(&self) -> Value {
        let r3 = |v: f32| (v as f64 * 1000.0).round() / 1000.0;
        json!({
            "threshold": r3(self.threshold),
            "margin": r3(self.margin),
            "liveness": self.liveness,
            "passive_threshold": r3(self.passive_threshold),
            "passive_frames": self.passive_frames,
            "challenge_steps": self.challenge_steps,
        })
    }
}

/// A partial change: only the fields given are changed.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Patch {
    pub threshold: Option<f32>,
    pub margin: Option<f32>,
    pub liveness: Option<String>,
    pub passive_threshold: Option<f32>,
    pub passive_frames: Option<usize>,
    pub challenge_steps: Option<usize>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SettingError {
    /// A value out of its range, or an unknown liveness mode.
    Invalid(&'static str),
    /// A passive liveness mode without the MiniFASNet models.
    PassiveUnavailable,
    Storage(String),
}

pub struct LiveSettings {
    startup: Config,
    current: RwLock<Config>,
    saved: RwLock<bool>,
    db: Option<Arc<Database>>,
    passive_available: bool,
}

impl LiveSettings {
    /// Startup values from the environment, then the saved settings if any. A
    /// saved passive mode without the MiniFASNet models is ignored (with a warning).
    pub fn open(startup: Config, db: Option<Arc<Database>>, passive_available: bool) -> Result<LiveSettings> {
        let mut current = startup.clone();
        let mut saved = false;
        if let Some(db) = &db {
            let tx = db.begin_write()?;
            tx.open_table(SETTINGS)?;
            tx.commit()?;
            let tx = db.begin_read()?;
            if let Some(v) = tx.open_table(SETTINGS)?.get(KEY)? {
                let mut t: Tunable = serde_json::from_slice(v.value()).context("réglages enregistrés illisibles")?;
                if t.liveness.uses_passive() && !passive_available {
                    tracing::warn!(liveness = ?t.liveness, "réglages enregistrés : mode passif sans les modèles MiniFASNet, mode de démarrage gardé");
                    t.liveness = startup.liveness;
                }
                t.apply_to(&mut current);
                saved = true;
                tracing::info!(settings = %t.report(), "réglages enregistrés appliqués");
            }
        }
        Ok(LiveSettings { startup, current: RwLock::new(current), saved: RwLock::new(saved), db, passive_available })
    }

    /// The settings in memory only (tests, `FACE_UNLOCK_DB=:memory:`).
    pub fn memory(startup: Config) -> LiveSettings {
        let passive_available = true;
        LiveSettings { current: RwLock::new(startup.clone()), startup, saved: RwLock::new(false), db: None, passive_available }
    }

    /// The configuration for a new session.
    pub fn get(&self) -> Config {
        self.current.read().unwrap().clone()
    }

    /// Validates the whole change before applying any of it, then saves it.
    pub fn apply(&self, patch: &Patch) -> Result<(), SettingError> {
        let mut t = Tunable::of(&self.get());
        let unit = |v: f32| v.is_finite() && (0.0..=1.0).contains(&v);
        if let Some(v) = patch.threshold {
            if !unit(v) {
                return Err(SettingError::Invalid("threshold"));
            }
            t.threshold = v;
        }
        if let Some(v) = patch.margin {
            if !unit(v) {
                return Err(SettingError::Invalid("margin"));
            }
            t.margin = v;
        }
        if let Some(v) = &patch.liveness {
            t.liveness = v.parse().map_err(|_| SettingError::Invalid("liveness"))?;
            if t.liveness.uses_passive() && !self.passive_available {
                return Err(SettingError::PassiveUnavailable);
            }
        }
        if let Some(v) = patch.passive_threshold {
            if !unit(v) {
                return Err(SettingError::Invalid("passive_threshold"));
            }
            t.passive_threshold = v;
        }
        if let Some(v) = patch.passive_frames {
            if !(1..=10).contains(&v) {
                return Err(SettingError::Invalid("passive_frames"));
            }
            t.passive_frames = v;
        }
        if let Some(v) = patch.challenge_steps {
            if !(1..=2).contains(&v) {
                return Err(SettingError::Invalid("challenge_steps"));
            }
            t.challenge_steps = v;
        }
        self.store(Some(&t)).map_err(|e| SettingError::Storage(format!("{e:#}")))?;
        t.apply_to(&mut self.current.write().unwrap());
        *self.saved.write().unwrap() = true;
        Ok(())
    }

    /// Back to the startup values (environment variables).
    pub fn reset(&self) -> Result<()> {
        self.store(None)?;
        *self.current.write().unwrap() = self.startup.clone();
        *self.saved.write().unwrap() = false;
        Ok(())
    }

    fn store(&self, t: Option<&Tunable>) -> Result<()> {
        let Some(db) = &self.db else { return Ok(()) };
        let tx = db.begin_write()?;
        {
            let mut table = tx.open_table(SETTINGS)?;
            match t {
                Some(t) => {
                    table.insert(KEY, serde_json::to_vec(t)?.as_slice())?;
                }
                None => {
                    table.remove(KEY)?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn report(&self) -> Value {
        json!({
            "settings": Tunable::of(&self.get()).report(),
            "startup": Tunable::of(&self.startup).report(),
            "saved": *self.saved.read().unwrap(),
            "persistent": self.db.is_some(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db() -> (std::path::PathBuf, Arc<Database>) {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
        let path = std::env::temp_dir().join(format!("face-rs-settings-{}-{nanos}.redb", std::process::id()));
        let db = Arc::new(Database::create(&path).unwrap());
        (path, db)
    }

    #[test]
    fn a_change_is_validated_whole_saved_and_reset() {
        let (path, db) = temp_db();
        let s = LiveSettings::open(Config::new(0.39), Some(db.clone()), true).unwrap();
        let bad = Patch { threshold: Some(0.5), passive_frames: Some(0), ..Patch::default() };
        assert_eq!(s.apply(&bad), Err(SettingError::Invalid("passive_frames")));
        assert_eq!(s.get().threshold, 0.39, "nothing applied from an invalid change");
        assert_eq!(
            s.apply(&Patch { liveness: Some("nope".into()), ..Patch::default() }),
            Err(SettingError::Invalid("liveness"))
        );

        s.apply(&Patch { threshold: Some(0.45), liveness: Some("both".into()), ..Patch::default() }).unwrap();
        assert_eq!((s.get().threshold, s.get().liveness), (0.45, LivenessMode::Both));
        assert_eq!(s.report()["saved"], true);

        // Saved: a restart with the same startup values finds them again.
        drop(s);
        let s = LiveSettings::open(Config::new(0.39), Some(db.clone()), true).unwrap();
        assert_eq!((s.get().threshold, s.get().liveness), (0.45, LivenessMode::Both));
        // Without the MiniFASNet models, a saved passive mode is not applied.
        let without = LiveSettings::open(Config::new(0.39), Some(db.clone()), false).unwrap();
        assert_eq!(without.get().liveness, LivenessMode::Challenge);
        assert_eq!(without.get().threshold, 0.45);
        assert_eq!(
            without.apply(&Patch { liveness: Some("passive".into()), ..Patch::default() }),
            Err(SettingError::PassiveUnavailable)
        );

        s.reset().unwrap();
        assert_eq!(s.get().threshold, 0.39);
        let s = LiveSettings::open(Config::new(0.39), Some(db), true).unwrap();
        assert_eq!((s.get().threshold, s.report()["saved"].as_bool()), (0.39, Some(false)));
        drop(s);
        let _ = std::fs::remove_file(path);
    }
}
