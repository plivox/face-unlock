//! Templates of the people on each site.
//!
//! People are kept in memory, for fast comparison. With `Gallery::open`,
//! every change is also written straight away to a redb database (pure Rust,
//! ACID transactions), read back at startup: enrolments survive
//! restarts. One entry per person, keyed by `site` + `\x1f` + identifier.
//! The prototype writes templates in plain text (the file is created readable
//! by its owner only); in production, they will go into the application's
//! database, encrypted, with their `model_id`. Comparison is always made
//! against the people of the site only.
//!
//! Two kinds of templates per person:
//! - **anchors**, taken at enrolment, never replaced automatically;
//! - a few **recent** templates, added after a confident identification
//!   (`update`), the oldest leaving when a new one comes in. They
//!   follow small changes (glasses, beard, another phone). Each one
//!   must resemble an **anchor**, not just a recent template:
//!   a profile cannot gradually drift towards another face.

use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    sync::{Arc, RwLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use base64::{Engine as _, engine::general_purpose::STANDARD_NO_PAD as B64};
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};

use crate::recognizer::dot;

/// Maximum number of anchors kept per person (one enrolment gives up to 6).
pub const MAX_TEMPLATES: usize = 12;

#[derive(Debug, Clone)]
struct Person {
    id: String,
    name: String,
    /// Enrolment templates.
    embeddings: Vec<Vec<f32>>,
    /// Templates added after confident identifications, from oldest to newest.
    recent: VecDeque<Vec<f32>>,
    last_update: Option<SystemTime>,
}

impl Person {
    fn templates(&self) -> impl Iterator<Item = &Vec<f32>> {
        self.embeddings.iter().chain(&self.recent)
    }
}

/// Rules for adding a recent template.
#[derive(Debug, Clone)]
pub struct UpdateRules {
    /// Maximum number of recent templates kept (0: never update).
    pub max_recent: usize,
    /// Minimum similarity to the closest anchor.
    pub min_anchor: f32,
    /// Minimum delay between two additions for the same person.
    pub min_interval: Duration,
}

/// What `update` did.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Update {
    /// Added; `recent` recent templates in total, `replaced` if the oldest one left.
    Added { recent: usize, replaced: bool, anchor: f32 },
    /// Not added: `reason` says why.
    Skipped { reason: &'static str },
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Ranked {
    pub person_id: String,
    pub name: String,
    pub score: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct PersonInfo {
    pub person_id: String,
    pub name: String,
    /// Enrolment templates (anchors).
    pub templates: usize,
    /// Recent templates, added after confident identifications.
    pub recent: usize,
}

pub struct Gallery {
    pub model_id: String,
    sites: RwLock<HashMap<String, Vec<Person>>>,
    /// Database where every change is written straight away (None: memory only).
    db: Option<Arc<Database>>,
}

/// One entry per person: key `site\x1f id`, value `Record` as JSON.
const PEOPLE: TableDefinition<&str, &[u8]> = TableDefinition::new("people");

/// A person as stored. Templates are the base64 of their little-endian
/// f32 values: read back identically.
#[derive(Serialize, Deserialize)]
struct Record {
    site: String,
    id: String,
    name: String,
    model_id: String,
    /// Unix seconds of the last addition of a recent template.
    last_update: Option<u64>,
    anchors: Vec<String>,
    recent: Vec<String>,
}

/// Acceptable person identifier: 1 to 64 simple characters.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn key(site: &str, id: &str) -> String {
    format!("{site}\u{1f}{id}")
}

fn encode(e: &[f32]) -> String {
    B64.encode(e.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>())
}

fn decode(s: &str) -> Result<Vec<f32>> {
    let bytes = B64.decode(s).context("empreinte illisible")?;
    Ok(bytes.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect())
}

impl Gallery {
    /// In-memory gallery only: empty at every startup.
    pub fn new(model_id: impl Into<String>) -> Self {
        Self { model_id: model_id.into(), sites: RwLock::new(HashMap::new()), db: None }
    }

    /// Gallery stored in the redb database `path` (created if needed) and
    /// reloaded from it. Refuses a database made with another model: its
    /// templates cannot be compared with those of the loaded model. redb locks
    /// the file: only one service uses it at a time.
    pub fn open(model_id: impl Into<String>, path: &Path) -> Result<Self> {
        let model_id = model_id.into();
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).with_context(|| format!("création de {}", dir.display()))?;
        }
        let db = Database::create(path).with_context(|| format!("ouverture de {}", path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
        // Creates the table if the database is new.
        let tx = db.begin_write()?;
        tx.open_table(PEOPLE)?;
        tx.commit()?;

        let mut sites: HashMap<String, Vec<Person>> = HashMap::new();
        let mut others = Vec::new();
        let tx = db.begin_read()?;
        for row in tx.open_table(PEOPLE)?.iter()? {
            let (_, value) = row?;
            let r: Record = serde_json::from_slice(value.value()).context("entrée illisible")?;
            if r.model_id != model_id {
                others.push(r.model_id);
                continue;
            }
            let person = Person {
                id: r.id,
                name: r.name,
                embeddings: r.anchors.iter().map(|e| decode(e)).collect::<Result<_>>()?,
                recent: r.recent.iter().map(|e| decode(e)).collect::<Result<_>>()?,
                last_update: r.last_update.map(|s| UNIX_EPOCH + Duration::from_secs(s)),
            };
            sites.entry(r.site).or_default().push(person);
        }
        if !others.is_empty() {
            others.dedup();
            bail!(
                "{} contient des empreintes du modèle {others:?}, pas de {model_id} : \
                 choisir une autre FACE_UNLOCK_DB, ou réenrôler après avoir effacé la base",
                path.display()
            );
        }
        for people in sites.values_mut() {
            people.sort_by(|a, b| a.id.cmp(&b.id));
        }
        Ok(Self { model_id, sites: RwLock::new(sites), db: Some(Arc::new(db)) })
    }

    /// The database, to share with device trust (a single file).
    pub fn database(&self) -> Option<Arc<Database>> {
        self.db.clone()
    }

    /// Is the gallery stored in a database (otherwise lost on restart)?
    pub fn persistent(&self) -> bool {
        self.db.is_some()
    }

    /// People and templates in memory (for the startup log).
    pub fn counts(&self) -> (usize, usize) {
        let sites = self.sites.read().expect("verrou");
        let people = sites.values().map(Vec::len).sum();
        let templates = sites.values().flatten().map(|p| p.embeddings.len() + p.recent.len()).sum();
        (people, templates)
    }

    /// Writes a person and all their templates (replaces the previous entry).
    fn save(&self, site: &str, person: &Person) -> Result<()> {
        let Some(db) = &self.db else { return Ok(()) };
        let record = Record {
            site: site.to_owned(),
            id: person.id.clone(),
            name: person.name.clone(),
            model_id: self.model_id.clone(),
            last_update: person.last_update.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs()),
            anchors: person.embeddings.iter().map(|e| encode(e)).collect(),
            recent: person.recent.iter().map(|e| encode(e)).collect(),
        };
        let bytes = serde_json::to_vec(&record)?;
        let tx = db.begin_write()?;
        tx.open_table(PEOPLE)?.insert(key(site, &person.id).as_str(), bytes.as_slice())?;
        tx.commit()?;
        Ok(())
    }

    /// Like `save`, for changes that do not return an error:
    /// memory stays up to date, the write failure is logged.
    fn save_or_log(&self, site: &str, person: &Person) {
        if let Err(e) = self.save(site, person) {
            tracing::error!(site, person = %person.id, "galerie : écriture impossible : {e:#}");
        }
    }

    /// Removes a person and all their templates. Returns `true` if they existed.
    pub fn remove(&self, site: &str, person_id: &str) -> Result<bool> {
        let mut sites = self.sites.write().expect("verrou");
        let Some(people) = sites.get_mut(site) else { return Ok(false) };
        let Some(i) = people.iter().position(|p| p.id == person_id) else { return Ok(false) };
        if let Some(db) = &self.db {
            let tx = db.begin_write()?;
            tx.open_table(PEOPLE)?.remove(key(site, person_id).as_str())?;
            tx.commit()?;
        }
        people.remove(i);
        Ok(true)
    }

    /// Deletes all the people of a site from the database.
    fn delete_site(&self, site: &str) -> Result<()> {
        let Some(db) = &self.db else { return Ok(()) };
        let prefix = key(site, "");
        let tx = db.begin_write()?;
        tx.open_table(PEOPLE)?.retain(|k, _| !k.starts_with(&prefix))?;
        tx.commit()?;
        Ok(())
    }

    /// Adds templates to a person (created if needed). Refuses a
    /// template computed with another model.
    ///
    /// `person_id`: identifier supplied by the caller (for example the
    /// employee number, so that the assertion's `sub` names the user on the
    /// application side); the person is created or extended, and their first name updated.
    /// Without it, the person is found by first name, or created with a
    /// `pNNN` identifier.
    pub fn enroll(
        &self,
        site: &str,
        person_id: Option<&str>,
        name: &str,
        model_id: &str,
        embeddings: Vec<Vec<f32>>,
    ) -> Result<String> {
        if model_id != self.model_id {
            bail!("empreintes du modèle {model_id}, galerie du modèle {}", self.model_id);
        }
        if let Some(id) = person_id
            && !valid_id(id)
        {
            bail!("identifiant de personne invalide : 1 à 64 caractères parmi A-Z a-z 0-9 . _ -");
        }
        let mut sites = self.sites.write().expect("verrou");
        let people = sites.entry(site.to_owned()).or_default();
        let found = match person_id {
            Some(id) => people.iter().position(|p| p.id == id),
            None => people.iter().position(|p| p.name == name),
        };
        let person = match found {
            Some(i) => {
                people[i].name = name.to_owned();
                &mut people[i]
            }
            None => {
                // Next free number: a removed person does not leave their identifier to another.
                let next = people.iter().filter_map(|p| p.id.strip_prefix('p')?.parse::<u32>().ok()).max().unwrap_or(0) + 1;
                let id = person_id.map_or_else(|| format!("p{next:03}"), str::to_owned);
                people.push(Person {
                    id,
                    name: name.to_owned(),
                    embeddings: Vec::new(),
                    recent: VecDeque::new(),
                    last_update: None,
                });
                people.last_mut().expect("ajoutée")
            }
        };
        person.embeddings.extend(embeddings);
        let excess = person.embeddings.len().saturating_sub(MAX_TEMPLATES);
        person.embeddings.drain(..excess);
        let person = person.clone();
        self.save(site, &person).context("enregistrement de l'enrôlement")?;
        Ok(person.id)
    }

    /// The people of the site, from most to least similar
    /// (score = the person's best template).
    pub fn identify(&self, site: &str, embedding: &[f32]) -> Vec<Ranked> {
        let sites = self.sites.read().expect("verrou");
        let mut ranked: Vec<Ranked> = sites
            .get(site)
            .map(|people| {
                people
                    .iter()
                    .map(|p| Ranked {
                        person_id: p.id.clone(),
                        name: p.name.clone(),
                        score: p.templates().map(|e| dot(e, embedding)).fold(f32::MIN, f32::max),
                    })
                    .collect()
            })
            .unwrap_or_default();
        ranked.sort_by(|a, b| b.score.total_cmp(&a.score));
        ranked
    }

    /// Sites with at least one person: (site, people, enrolment templates, recent templates).
    pub fn sites(&self) -> Vec<(String, usize, usize, usize)> {
        let sites = self.sites.read().expect("verrou");
        let mut v: Vec<_> = sites
            .iter()
            .filter(|(_, people)| !people.is_empty())
            .map(|(site, people)| {
                let anchors = people.iter().map(|p| p.embeddings.len()).sum();
                let recent = people.iter().map(|p| p.recent.len()).sum();
                (site.clone(), people.len(), anchors, recent)
            })
            .collect();
        v.sort();
        v
    }

    pub fn list(&self, site: &str) -> Vec<PersonInfo> {
        let sites = self.sites.read().expect("verrou");
        sites
            .get(site)
            .map(|people| {
                people
                    .iter()
                    .map(|p| PersonInfo {
                        person_id: p.id.clone(),
                        name: p.name.clone(),
                        templates: p.embeddings.len(),
                        recent: p.recent.len(),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn clear(&self, site: &str) {
        self.sites.write().expect("verrou").remove(site);
        if let Err(e) = self.delete_site(site) {
            tracing::error!(site, "galerie : effacement impossible : {e:#}");
        }
    }

    /// Adds a recent template to a person, if it resembles one of their
    /// anchors closely enough and the last addition is not too recent.
    pub fn update(&self, site: &str, person_id: &str, embedding: &[f32], rules: &UpdateRules) -> Update {
        if rules.max_recent == 0 {
            return Update::Skipped { reason: "disabled" };
        }
        let mut sites = self.sites.write().expect("verrou");
        let Some(person) = sites.get_mut(site).and_then(|people| people.iter_mut().find(|p| p.id == person_id)) else {
            return Update::Skipped { reason: "unknown_person" };
        };
        if person.last_update.and_then(|t| t.elapsed().ok()).is_some_and(|e| e < rules.min_interval) {
            return Update::Skipped { reason: "too_soon" };
        }
        let anchor = person.embeddings.iter().map(|e| dot(e, embedding)).fold(f32::MIN, f32::max);
        if anchor < rules.min_anchor {
            return Update::Skipped { reason: "far_from_anchors" };
        }
        let replaced = person.recent.len() >= rules.max_recent;
        while person.recent.len() >= rules.max_recent {
            person.recent.pop_front();
        }
        person.recent.push_back(embedding.to_vec());
        person.last_update = Some(SystemTime::now());
        let (person, recent) = (person.clone(), person.recent.len());
        self.save_or_log(site, &person);
        Update::Added { recent, replaced, anchor }
    }

    /// Deletes a person's recent templates (the anchors stay).
    /// Returns the number of templates deleted.
    pub fn forget_recent(&self, site: &str, person_id: &str) -> usize {
        let mut sites = self.sites.write().expect("verrou");
        let Some(p) = sites.get_mut(site).and_then(|people| people.iter_mut().find(|p| p.id == person_id)) else {
            return 0;
        };
        p.last_update = None;
        let removed = std::mem::take(&mut p.recent).len();
        let person = p.clone();
        self.save_or_log(site, &person);
        removed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(v: &[f32]) -> Vec<f32> {
        crate::recognizer::normalize(v)
    }

    #[test]
    fn identifies_best_person_and_keeps_sites_apart() {
        let g = Gallery::new("m:1");
        g.enroll("a", None, "Alice", "m:1", vec![unit(&[1.0, 0.0, 0.0])]).unwrap();
        g.enroll("a", None, "Bob", "m:1", vec![unit(&[0.0, 1.0, 0.0])]).unwrap();
        g.enroll("b", None, "Carol", "m:1", vec![unit(&[1.0, 0.1, 0.0])]).unwrap();
        let r = g.identify("a", &unit(&[0.9, 0.1, 0.0]));
        assert_eq!(r[0].name, "Alice");
        assert_eq!(r.len(), 2, "Carol est sur un autre site");
        assert!(g.identify("c", &unit(&[1.0, 0.0, 0.0])).is_empty());
    }

    fn rules() -> UpdateRules {
        UpdateRules { max_recent: 2, min_anchor: 0.6, min_interval: Duration::ZERO }
    }

    #[test]
    fn recent_templates_rotate_and_must_stay_close_to_the_anchors() {
        let g = Gallery::new("m:1");
        let id = g.enroll("a", None, "Alice", "m:1", vec![unit(&[1.0, 0.0, 0.0])]).unwrap();
        // Glasses, another phone: slightly different, but close to the anchor.
        let glasses = unit(&[0.8, 0.6, 0.0]); // 0.8 with the anchor
        assert!(matches!(g.update("a", &id, &glasses, &rules()), Update::Added { recent: 1, replaced: false, .. }));
        assert!(g.identify("a", &glasses)[0].score > 0.99, "l'empreinte récente compte");
        g.update("a", &id, &unit(&[0.9, 0.0, 0.43]), &rules());
        // The third one pushes out the oldest.
        assert!(matches!(g.update("a", &id, &unit(&[0.95, 0.3, 0.0]), &rules()), Update::Added { recent: 2, replaced: true, .. }));
        assert!(g.identify("a", &glasses)[0].score < 0.99);
        // Close to a recent template but too far from the anchors: refused.
        let drift = unit(&[0.5, 0.86, 0.0]); // 0.5 with the anchor
        assert_eq!(g.update("a", &id, &drift, &rules()), Update::Skipped { reason: "far_from_anchors" });
        let info = &g.list("a")[0];
        assert_eq!((info.templates, info.recent), (1, 2));
        // The administrator deletes the recent templates; the anchors stay.
        assert_eq!(g.forget_recent("a", &id), 2);
        assert_eq!(g.list("a")[0].recent, 0);
        assert!(g.identify("a", &unit(&[1.0, 0.0, 0.0]))[0].score > 0.99);
    }

    #[test]
    fn updates_are_spaced_and_can_be_disabled() {
        let g = Gallery::new("m:1");
        let id = g.enroll("a", None, "Alice", "m:1", vec![unit(&[1.0, 0.0])]).unwrap();
        let spaced = UpdateRules { min_interval: Duration::from_secs(600), ..rules() };
        assert!(matches!(g.update("a", &id, &unit(&[1.0, 0.1]), &spaced), Update::Added { .. }));
        assert_eq!(g.update("a", &id, &unit(&[1.0, 0.1]), &spaced), Update::Skipped { reason: "too_soon" });
        let off = UpdateRules { max_recent: 0, ..rules() };
        assert_eq!(g.update("a", &id, &unit(&[1.0, 0.1]), &off), Update::Skipped { reason: "disabled" });
        assert_eq!(g.update("a", "p999", &unit(&[1.0, 0.1]), &rules()), Update::Skipped { reason: "unknown_person" });
    }

    /// Temporary database, deleted at the end of the test.
    struct TempDb(std::path::PathBuf);

    impl TempDb {
        fn new(name: &str) -> Self {
            let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
            Self(std::env::temp_dir().join(format!("face-rs-{name}-{}-{nanos}.redb", std::process::id())))
        }
    }

    impl Drop for TempDb {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn the_database_keeps_people_and_recent_templates_across_restarts() {
        let db = TempDb::new("reload");
        let spaced = UpdateRules { min_interval: Duration::from_secs(600), ..rules() };
        let (alice, bob) = {
            let g = Gallery::open("m:1", &db.0).unwrap();
            let alice = g.enroll("a", None, "Alice", "m:1", vec![unit(&[1.0, 0.0, 0.0]), unit(&[0.9, 0.1, 0.0])]).unwrap();
            let bob = g.enroll("b", None, "Bob", "m:1", vec![unit(&[0.0, 1.0, 0.0])]).unwrap();
            assert!(matches!(g.update("a", &alice, &unit(&[0.8, 0.6, 0.0]), &spaced), Update::Added { .. }));
            (alice, bob)
        };
        // Restart: everything is read back, including the delay before the next addition.
        let g = Gallery::open("m:1", &db.0).unwrap();
        assert_eq!(g.counts(), (2, 4));
        let info = &g.list("a")[0];
        assert_eq!((info.person_id.as_str(), info.templates, info.recent), (alice.as_str(), 2, 1));
        assert!(g.identify("a", &unit(&[0.8, 0.6, 0.0]))[0].score > 0.99, "l'empreinte récente est relue");
        assert_eq!(g.update("a", &alice, &unit(&[1.0, 0.1, 0.0]), &spaced), Update::Skipped { reason: "too_soon" });
        // Deleting the recent templates, then a site: also written to the database.
        assert_eq!(g.forget_recent("a", &alice), 1);
        g.clear("b");
        drop(g);
        let g = Gallery::open("m:1", &db.0).unwrap();
        assert_eq!(g.list("a")[0].recent, 0);
        assert!(g.list("b").is_empty(), "{bob} effacé");
        // A new person does not reuse another's identifier.
        assert_eq!(g.enroll("a", None, "Carol", "m:1", vec![unit(&[0.0, 0.0, 1.0])]).unwrap(), "p002");
    }

    #[test]
    fn a_database_from_another_model_is_refused() {
        let db = TempDb::new("model");
        Gallery::open("m:1", &db.0).unwrap().enroll("a", None, "Alice", "m:1", vec![unit(&[1.0, 0.0])]).unwrap();
        let err = Gallery::open("m:2", &db.0).err().expect("autre modèle");
        assert!(err.to_string().contains("m:1"), "{err}");
    }

    #[test]
    fn people_can_be_enrolled_under_an_external_id_and_removed_one_by_one() {
        let db = TempDb::new("remove");
        let g = Gallery::open("m:1", &db.0).unwrap();
        assert_eq!(g.enroll("a", Some("E-1042"), "Alice", "m:1", vec![unit(&[1.0, 0.0])]).unwrap(), "E-1042");
        // Same identifier: the person is extended, the first name updated.
        g.enroll("a", Some("E-1042"), "Alice M.", "m:1", vec![unit(&[0.9, 0.1])]).unwrap();
        let p1 = g.enroll("a", None, "Bob", "m:1", vec![unit(&[0.0, 1.0])]).unwrap();
        let p2 = g.enroll("a", None, "Carol", "m:1", vec![unit(&[0.6, 0.8])]).unwrap();
        assert_eq!((p1.as_str(), p2.as_str()), ("p001", "p002"));
        assert!(g.enroll("a", Some("pas d'espace"), "X", "m:1", vec![unit(&[1.0, 0.0])]).is_err());
        let alice = g.list("a").into_iter().find(|p| p.person_id == "E-1042").unwrap();
        assert_eq!((alice.name.as_str(), alice.templates), ("Alice M.", 2));

        // Removing Bob: only he goes, from the database too.
        assert!(g.remove("a", &p1).unwrap());
        assert!(!g.remove("a", &p1).unwrap(), "déjà supprimé");
        drop(g);
        let g = Gallery::open("m:1", &db.0).unwrap();
        let ids: Vec<String> = g.list("a").into_iter().map(|p| p.person_id).collect();
        assert_eq!(ids, vec!["E-1042".to_owned(), "p002".to_owned()]);
        // Bob's number is not reused by a new person.
        assert_eq!(g.enroll("a", None, "Dan", "m:1", vec![unit(&[0.7, 0.7])]).unwrap(), "p003");
    }

    #[test]
    fn refuses_other_model_and_caps_templates() {
        let g = Gallery::new("m:1");
        assert!(g.enroll("a", None, "Alice", "m:2", vec![unit(&[1.0, 0.0])]).is_err());
        for _ in 0..MAX_TEMPLATES + 3 {
            g.enroll("a", None, "Alice", "m:1", vec![unit(&[1.0, 0.0])]).unwrap();
        }
        assert_eq!(g.list("a")[0].templates, MAX_TEMPLATES);
    }
}
