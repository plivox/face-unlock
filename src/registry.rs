//! Models published as OCI artifacts, and their download from the administration.
//!
//! `models/catalog.json` lists the models the service can use. CI
//! (`.github/workflows/models.yml`) publishes them to ghcr.io, one package per
//! model; the catalogue pins each version by its manifest
//! digest (`pin.digest`). The service only downloads those manifests:
//! never an address or a tag taken from a request.
//!
//! Checks: the manifest digest, its artifact type, a single
//! ONNX layer named after the expected file, then the digest and size of the
//! layer. The file is written alongside (`.name.onnx.part`) and renamed only
//! if it is correct. A downloaded model is used from the next startup.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use reqwest::{
    StatusCode,
    header::{ACCEPT, WWW_AUTHENTICATE},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

pub const ARTIFACT_TYPE: &str = "application/vnd.faceunlock.model.v1";
pub const LAYER_TYPE: &str = "application/vnd.faceunlock.model.onnx";
const MANIFEST_TYPE: &str = "application/vnd.oci.image.manifest.v1+json";
const TITLE: &str = "org.opencontainers.image.title";
const MAX_MANIFEST_BYTES: usize = 64 * 1024;
const MAX_MODEL_BYTES: u64 = 1 << 30;

// --- Catalogue -----------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
pub struct Catalog {
    /// Default registry, for example `ghcr.io`.
    pub registry: String,
    /// Package prefix: packages are `<namespace>/<package>`.
    pub namespace: String,
    pub models: Vec<CatalogModel>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CatalogModel {
    /// Short package name (`yunet`, `edgeface-base`…); the file keeps its full name.
    pub package: String,
    pub file: String,
    /// detector, recognizer or liveness.
    pub role: String,
    /// SPDX identifier (or NOASSERTION).
    pub license: String,
    pub description: String,
    /// Published and pinned version; absent until CI has built it.
    pub pin: Option<Pin>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Pin {
    pub version: String,
    /// Manifest digest, `sha256:…`.
    pub digest: String,
}

impl Catalog {
    /// The catalogue compiled into the service: changing a pin is a reviewed change.
    pub fn builtin() -> Catalog {
        serde_json::from_str(include_str!("../models/catalog.json")).expect("models/catalog.json illisible")
    }

    pub fn find(&self, file: &str) -> Option<&CatalogModel> {
        self.models.iter().find(|m| m.file == file)
    }

    /// A model by its file name or its package name.
    pub fn find_any(&self, name: &str) -> Option<&CatalogModel> {
        self.models.iter().find(|m| m.file == name || m.package == name)
    }

    pub fn repository(&self, m: &CatalogModel) -> String {
        format!("{}/{}", self.namespace, m.package)
    }
}

fn valid_digest(d: &str) -> bool {
    d.strip_prefix("sha256:").is_some_and(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

fn sha256_digest(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

// --- OCI client (read-only) ---------------------------------------------------------

#[derive(Debug, Deserialize)]
struct Manifest {
    #[serde(rename = "artifactType")]
    artifact_type: Option<String>,
    config: Descriptor,
    layers: Vec<Descriptor>,
}

#[derive(Debug, Clone, Deserialize)]
struct Descriptor {
    #[serde(rename = "mediaType")]
    media_type: String,
    digest: String,
    size: u64,
    #[serde(default)]
    annotations: HashMap<String, String>,
}

/// The `WWW-Authenticate: Bearer realm="…",service="…",scope="…"` challenge.
fn parse_challenge(header: &str) -> Option<HashMap<String, String>> {
    let rest = header.trim().strip_prefix("Bearer ")?;
    let mut out = HashMap::new();
    let mut chars = rest.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| *c == ',' || c.is_whitespace()) {
            chars.next();
        }
        let key: String = chars.by_ref().take_while(|c| *c != '=').collect();
        if key.is_empty() {
            break;
        }
        let value: String = if chars.peek() == Some(&'"') {
            chars.next();
            chars.by_ref().take_while(|c| *c != '"').collect()
        } else {
            chars.by_ref().take_while(|c| *c != ',').collect()
        };
        out.insert(key.trim().to_owned(), value);
    }
    out.contains_key("realm").then_some(out)
}

pub struct Registry {
    http: reqwest::Client,
    /// `https://ghcr.io`, or another origin (mirror, tests).
    base: String,
    /// Personal token for a private package (`read:packages`); anonymous otherwise.
    credentials: Option<String>,
}

impl Registry {
    /// `host`: `ghcr.io` (https) or a full origin, `http://127.0.0.1:5000`.
    pub fn new(host: &str, credentials: Option<String>) -> Result<Registry> {
        let base = if host.contains("://") { host.trim_end_matches('/').to_owned() } else { format!("https://{host}") };
        let http = reqwest::Client::builder()
            .user_agent(concat!("face-rs/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(60))
            .build()?;
        Ok(Registry { http, base, credentials })
    }

    pub fn host(&self) -> &str {
        self.base.split_once("://").map_or(&self.base, |(_, h)| h)
    }

    /// GET with the registry token, requested on the first 401.
    async fn get(&self, path: &str, accept: Option<&str>, token: &mut Option<String>) -> Result<reqwest::Response> {
        let url = format!("{}{path}", self.base);
        let send = |token: &Option<String>| {
            let mut r = self.http.get(&url);
            if let Some(a) = accept {
                r = r.header(ACCEPT, a);
            }
            if let Some(t) = token {
                r = r.bearer_auth(t);
            }
            r.send()
        };
        let mut resp = send(token).await?;
        if resp.status() == StatusCode::UNAUTHORIZED && token.is_none() {
            let challenge = resp
                .headers()
                .get(WWW_AUTHENTICATE)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_challenge)
                .ok_or_else(|| anyhow!("le registre demande une authentification inconnue"))?;
            *token = Some(self.token(&challenge).await?);
            resp = send(token).await?;
        }
        let status = resp.status();
        ensure!(status.is_success(), "{path} : réponse {status} du registre");
        Ok(resp)
    }

    async fn token(&self, challenge: &HashMap<String, String>) -> Result<String> {
        let realm = &challenge["realm"];
        let mut req = self.http.get(realm).query(
            &challenge.iter().filter(|(k, _)| *k != "realm").map(|(k, v)| (k.as_str(), v.as_str())).collect::<Vec<_>>(),
        );
        // The personal token is only sent to the registry itself.
        if let Some(c) = &self.credentials {
            ensure!(realm.starts_with(&format!("{}/", self.base)), "jeton du registre demandé ailleurs : {realm}");
            req = req.basic_auth("face-rs", Some(c));
        }
        let resp = req.send().await?;
        ensure!(resp.status().is_success(), "jeton du registre refusé : {}", resp.status());
        let body: Value = resp.json().await?;
        body.get("token")
            .or_else(|| body.get("access_token"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| anyhow!("réponse du registre sans jeton"))
    }

    /// The pinned manifest, verified, and the ONNX layer it declares for `file`.
    async fn layer(&self, repo: &str, digest: &str, file: &str, token: &mut Option<String>) -> Result<Descriptor> {
        let resp = self.get(&format!("/v2/{repo}/manifests/{digest}"), Some(MANIFEST_TYPE), token).await?;
        let bytes = resp.bytes().await?;
        ensure!(bytes.len() <= MAX_MANIFEST_BYTES, "manifeste trop grand");
        ensure!(sha256_digest(&bytes) == digest, "le manifeste reçu n'a pas l'empreinte épinglée");
        let m: Manifest = serde_json::from_slice(&bytes).context("manifeste illisible")?;
        let kind = m.artifact_type.as_deref().unwrap_or(&m.config.media_type);
        ensure!(kind == ARTIFACT_TYPE, "artefact d'un autre type : {kind}");
        let [layer] = m.layers.as_slice() else { bail!("{} couches au lieu d'une", m.layers.len()) };
        ensure!(layer.media_type == LAYER_TYPE, "couche d'un autre type : {}", layer.media_type);
        ensure!(layer.annotations.get(TITLE).map(String::as_str) == Some(file), "la couche ne porte pas le nom {file}");
        ensure!(valid_digest(&layer.digest), "empreinte de couche invalide");
        ensure!(layer.size <= MAX_MODEL_BYTES, "couche trop grande : {} octets", layer.size);
        Ok(layer.clone())
    }

    /// Downloads the pinned file into `dest` (written alongside, then renamed).
    pub async fn fetch(&self, repo: &str, digest: &str, dest: &Path, progress: &Progress) -> Result<()> {
        let file = dest.file_name().and_then(|f| f.to_str()).context("nom de fichier")?;
        let mut token = None;
        let layer = self.layer(repo, digest, file, &mut token).await?;
        progress.total.store(layer.size, Ordering::Relaxed);
        let part = dest.with_file_name(format!(".{file}.part"));
        let result = async {
            let mut resp = self.get(&format!("/v2/{repo}/blobs/{}", layer.digest), None, &mut token).await?;
            let mut out = tokio::fs::File::create(&part).await?;
            let mut hash = Sha256::new();
            let mut received = 0u64;
            while let Some(chunk) = resp.chunk().await? {
                received += chunk.len() as u64;
                ensure!(received <= layer.size, "le registre envoie plus que la taille annoncée");
                hash.update(&chunk);
                out.write_all(&chunk).await?;
                progress.received.store(received, Ordering::Relaxed);
            }
            ensure!(received == layer.size, "fichier incomplet : {received} octets sur {}", layer.size);
            ensure!(format!("sha256:{:x}", hash.finalize()) == layer.digest, "le fichier reçu n'a pas l'empreinte annoncée");
            out.sync_all().await?;
            drop(out);
            tokio::fs::rename(&part, dest).await?;
            Ok(())
        }
        .await;
        if result.is_err() {
            let _ = tokio::fs::remove_file(&part).await;
        }
        result
    }
}

// --- Downloads in progress ---------------------------------------------------------

#[derive(Default)]
pub struct Progress {
    pub received: AtomicU64,
    pub total: AtomicU64,
}

enum JobState {
    Running,
    Done,
    Failed(String),
}

struct Job {
    state: JobState,
    progress: Arc<Progress>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum StartError {
    Unknown,
    NotPublished,
    Present,
    Running,
}

pub struct ModelStore {
    /// The service's models directory (FACE_UNLOCK_MODELS_DIR).
    pub dir: PathBuf,
    pub catalog: Catalog,
    pub registry: Registry,
    jobs: Mutex<HashMap<String, Job>>,
}

impl ModelStore {
    pub fn new(dir: PathBuf, catalog: Catalog, registry: Registry) -> ModelStore {
        ModelStore { dir, catalog, registry, jobs: Mutex::default() }
    }

    /// Starts downloading a model missing from the directory.
    pub fn start(self: &Arc<Self>, file: &str) -> Result<(), StartError> {
        let model = self.catalog.find(file).ok_or(StartError::Unknown)?;
        let pin = model.pin.clone().filter(|p| valid_digest(&p.digest)).ok_or(StartError::NotPublished)?;
        if self.dir.join(file).exists() {
            return Err(StartError::Present);
        }
        let progress = Arc::new(Progress::default());
        {
            let mut jobs = self.jobs.lock().unwrap();
            if jobs.get(file).is_some_and(|j| matches!(j.state, JobState::Running)) {
                return Err(StartError::Running);
            }
            jobs.insert(file.to_owned(), Job { state: JobState::Running, progress: progress.clone() });
        }
        let repo = self.catalog.repository(model);
        let (store, file) = (self.clone(), file.to_owned());
        tracing::info!(file, reference = %format!("{}/{repo}@{}", store.registry.host(), pin.digest), version = pin.version, "téléchargement d'un modèle");
        tokio::spawn(async move {
            let result = store.registry.fetch(&repo, &pin.digest, &store.dir.join(&file), &progress).await;
            let state = match result {
                Ok(()) => {
                    tracing::info!(file, bytes = progress.received.load(Ordering::Relaxed), "modèle téléchargé");
                    JobState::Done
                }
                Err(e) => {
                    tracing::warn!(file, error = %format!("{e:#}"), "téléchargement du modèle échoué");
                    JobState::Failed(format!("{e:#}"))
                }
            };
            if let Some(job) = store.jobs.lock().unwrap().get_mut(&file) {
                job.state = state;
            }
        });
        Ok(())
    }

    /// Status of the last download of `file` since startup.
    pub fn status(&self, file: &str) -> Value {
        let jobs = self.jobs.lock().unwrap();
        let Some(job) = jobs.get(file) else { return Value::Null };
        let (state, error) = match &job.state {
            JobState::Running => ("running", None),
            JobState::Done => ("done", None),
            JobState::Failed(e) => ("failed", Some(e.clone())),
        };
        json!({
            "state": state,
            "received_bytes": job.progress.received.load(Ordering::Relaxed),
            "total_bytes": job.progress.total.load(Ordering::Relaxed),
            "error": error,
        })
    }

    /// The catalogue models, whether they are in the directory, and their download.
    pub fn report(&self) -> Vec<Value> {
        self.catalog
            .models
            .iter()
            .map(|m| {
                let size = std::fs::metadata(self.dir.join(&m.file)).ok().map(|md| md.len());
                let repo = self.catalog.repository(m);
                json!({
                    "file": m.file,
                    "role": m.role,
                    "license": m.license,
                    "description": m.description,
                    "package": format!("{}/{repo}", self.registry.host()),
                    "version": m.pin.as_ref().map(|p| &p.version),
                    "digest": m.pin.as_ref().map(|p| &p.digest),
                    "present": size.is_some(),
                    "size_bytes": size,
                    "download": self.status(&m.file),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_builtin_catalog_is_valid() {
        let c = Catalog::builtin();
        assert!(!c.models.is_empty());
        let mut packages = std::collections::HashSet::new();
        for m in &c.models {
            assert!(m.file.ends_with(".onnx"), "{}", m.file);
            // OCI repository name component: lowercase letters, digits and single dashes.
            assert!(!m.package.is_empty() && m.package.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'), "{}", m.package);
            assert!(packages.insert(m.package.as_str()), "duplicate package {}", m.package);
            assert!(["detector", "recognizer", "liveness"].contains(&m.role.as_str()), "{}", m.role);
            if let Some(p) = &m.pin {
                assert!(valid_digest(&p.digest), "{} : {}", m.file, p.digest);
            }
        }
        // Every model known to the service has its package.
        for r in crate::models::RECOGNIZERS {
            assert!(c.find(r.file).is_some(), "{}", r.file);
        }
        assert!(c.find(crate::models::DETECTOR_FILE).is_some());
        for (f, _) in crate::liveness::MODELS {
            assert!(c.find(f).is_some(), "{f}");
        }
    }

    #[test]
    fn a_bearer_challenge_is_parsed() {
        let c = parse_challenge(r#"Bearer realm="https://ghcr.io/token",service="ghcr.io",scope="repository:a/b:pull""#).unwrap();
        assert_eq!(c["realm"], "https://ghcr.io/token");
        assert_eq!(c["service"], "ghcr.io");
        assert_eq!(c["scope"], "repository:a/b:pull");
        assert!(parse_challenge("Basic realm=\"x\"").is_none());
    }

    #[test]
    fn only_sha256_digests_are_accepted() {
        assert!(valid_digest(&sha256_digest(b"x")));
        assert!(!valid_digest("sha256:abc"));
        assert!(!valid_digest("sha512:00"));
        assert!(!valid_digest(&sha256_digest(b"x").to_uppercase()));
    }
}
