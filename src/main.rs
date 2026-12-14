//! face-rs: face analysis and live authentication service.
//!
//! `face-rs pull-models [--all | FILE or PACKAGE…]` downloads the published models
//! (models/catalog.json) missing from FACE_UNLOCK_MODELS_DIR, then exits. Without
//! arguments: the detector, the FACE_UNLOCK_RECOGNIZER model and MiniFASNet.
//!
//! Environment variables:
//!   FACE_UNLOCK_ADDR           listen address (default 127.0.0.1:8092; internal network only)
//!   FACE_UNLOCK_MODELS_DIR     ONNX models directory (default models)
//!   FACE_UNLOCK_MODELS_REGISTRY  registry of published models (default: the one in models/catalog.json,
//!                              ghcr.io); a mirror is given by its host or its origin
//!   FACE_UNLOCK_REGISTRY_TOKEN registry read token, for private packages (read:packages)
//!   FACE_UNLOCK_PULL_MODELS    1: download the missing models (as `pull-models`) before starting
//!   FACE_UNLOCK_RECOGNIZER     sface_2021dec (default), edgeface_base, edgeface_xs_gamma_06, adaface_ir101_webface4m
//!   FACE_UNLOCK_WORKERS        inference workers (default 2)
//!   FACE_UNLOCK_THREADS        ONNX Runtime threads per worker (default 2)
//!   FACE_UNLOCK_THRESHOLD      acceptance threshold (default: the model's, measured on LFW)
//!   FACE_UNLOCK_MARGIN         minimum gap to the second candidate (default 0.10)
//!   FACE_UNLOCK_CHALLENGE_STEPS  head turns in the challenge: 1 (default, faster) or 2
//!   FACE_UNLOCK_LIVENESS       challenge (default: head turn), shadow (head turn,
//!                              passive score measured without deciding), auto (passive liveness, head turn
//!                              only if it is doubtful), passive (no gesture), both (both).
//!                              All except challenge require the MiniFASNet models.
//!   FACE_UNLOCK_PASSIVE_THRESHOLD  median passive score to reach (default 0.90)
//!   FACE_UNLOCK_PASSIVE_FRAMES frontal images whose median decides in auto and passive (default 3)
//!   FACE_UNLOCK_LIMIT_WINDOW_S attempt limit window, in seconds (default 900)
//!   FACE_UNLOCK_LIMIT_DEVICE   failures allowed per device within the window (default 5; 0: no limit)
//!   FACE_UNLOCK_LIMIT_PERSON   failures allowed per targeted person within the window (default 3; 0: none)
//!   FACE_UNLOCK_UPDATE_RECENT  recent templates added after a confident identification,
//!                              kept per person (default 4; 0: no update)
//!   FACE_UNLOCK_UPDATE_INTERVAL_S  minimum delay between two additions for one person (default 600)
//!   FACE_UNLOCK_DB             gallery redb database (default data/gallery.redb;
//!                              empty or :memory:: in memory, lost on restart)
//!   FACE_UNLOCK_TRUST          1 (default): a trusted device goes through the passive score
//!                              first; 0: always the service's liveness mode
//!   FACE_UNLOCK_TRUST_SUCCESSES, FACE_UNLOCK_TRUST_DAYS  successes with a head turn, over how many
//!                              different days, for a device to become trusted (10, 3)
//!   FACE_UNLOCK_TRUST_SPOT_CHECK  share of trusted sessions that ask for the head turn again (0.2)
//!   FACE_UNLOCK_TRUST_EXPIRY_DAYS  days without use before starting from scratch (30)
//!   FACE_UNLOCK_ADMIN_TOKEN    token (Bearer) for /v1/admin/*, /metrics and /v1/stats; without it, demo only
//!   FACE_UNLOCK_ALLOWED_ORIGINS  browser origins allowed to call the API (CORS) and to open
//!                              /v1/live, comma separated (https://app.example.com); empty: no
//!                              CORS, and /v1/live accepts any origin
//!   FACE_UNLOCK_TICKET_SECRET  secret shared with the calling application, at least 32 bytes: each
//!                              /v1/live session then needs a ticket it signed (optional in demo)
//!   FACE_UNLOCK_DEVICE_TOKEN   if set, required in the /v1/live hello (sessions without a ticket)
//!   FACE_UNLOCK_SIGNING_KEY    Ed25519 key (32 bytes in base64url); otherwise a random key
//!   FACE_UNLOCK_DEMO           1: /demo/ application and enrolment via the camera
//!   FACE_UNLOCK_WEB_DIR        compiled demo application (default web/dist)

use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering},
};

use anyhow::{Context, Result, bail};
use face_rs::{
    assertion::Signer,
    gallery::Gallery,
    limits::{LimitConfig, Limiter},
    live::Config,
    metrics::Metrics,
    models::{RECOGNIZERS, recognizer_spec},
    pool::Pool,
    registry::{Catalog, ModelStore, Registry},
    settings::LiveSettings,
    tickets::Tickets,
    server::{AppState, router},
    trust::{TrustRules, TrustStore},
};
use tracing_subscriber::EnvFilter;

fn env_or<T: std::str::FromStr>(key: &str, default: T) -> Result<T> {
    match std::env::var(key) {
        Ok(v) => v.parse().map_err(|_| anyhow::anyhow!("{key} : valeur invalide « {v} »")),
        Err(_) => Ok(default),
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,ort=warn")))
        .init();

    let addr: String = env_or("FACE_UNLOCK_ADDR", "127.0.0.1:8092".to_string())?;
    let models_dir: PathBuf = env_or("FACE_UNLOCK_MODELS_DIR", PathBuf::from("models"))?;
    let name: String = env_or("FACE_UNLOCK_RECOGNIZER", "sface_2021dec".to_string())?;
    let Some(spec) = recognizer_spec(&name) else {
        let known: Vec<_> = RECOGNIZERS.iter().map(|s| s.name).collect();
        bail!("FACE_UNLOCK_RECOGNIZER inconnu : {name} (connus : {known:?})");
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("pull-models") => return pull_models(&models_dir, spec.file, &args[1..]).await,
        Some(other) => bail!("commande inconnue : {other} (seule commande : pull-models)"),
        None => {}
    }
    // In a container (no shell to run `pull-models`), fetch the missing models before loading them.
    if std::env::var("FACE_UNLOCK_PULL_MODELS").is_ok_and(|v| v == "1") {
        pull_models(&models_dir, spec.file, &[]).await?;
    }
    let workers: usize = env_or("FACE_UNLOCK_WORKERS", 2)?;
    let threads: usize = env_or("FACE_UNLOCK_THREADS", 2)?;
    let mut live = Config::new(env_or("FACE_UNLOCK_THRESHOLD", spec.threshold)?);
    live.margin = env_or("FACE_UNLOCK_MARGIN", live.margin)?;
    live.challenge_steps = env_or("FACE_UNLOCK_CHALLENGE_STEPS", live.challenge_steps)?;
    live.liveness = std::env::var("FACE_UNLOCK_LIVENESS")
        .map(|v| v.parse().map_err(|e: String| anyhow::anyhow!(e)))
        .unwrap_or(Ok(live.liveness))?;
    live.passive_threshold = env_or("FACE_UNLOCK_PASSIVE_THRESHOLD", live.passive_threshold)?;
    live.passive_frames = env_or("FACE_UNLOCK_PASSIVE_FRAMES", live.passive_frames)?.max(1);
    live.update_recent = env_or("FACE_UNLOCK_UPDATE_RECENT", live.update_recent)?;
    live.update_interval_s = env_or("FACE_UNLOCK_UPDATE_INTERVAL_S", live.update_interval_s)?;
    let defaults = LimitConfig::default();
    let limits = LimitConfig {
        window_s: env_or("FACE_UNLOCK_LIMIT_WINDOW_S", defaults.window_s)?,
        max_device_failures: env_or("FACE_UNLOCK_LIMIT_DEVICE", defaults.max_device_failures)?,
        max_person_failures: env_or("FACE_UNLOCK_LIMIT_PERSON", defaults.max_person_failures)?,
    };
    let admin_token = std::env::var("FACE_UNLOCK_ADMIN_TOKEN").ok().filter(|t| !t.is_empty());
    let demo = std::env::var("FACE_UNLOCK_DEMO").is_ok_and(|v| v == "1");
    let device_token = std::env::var("FACE_UNLOCK_DEVICE_TOKEN").ok().filter(|t| !t.is_empty());

    let pool = Pool::start(models_dir.clone(), spec, workers, threads, workers * 4)
        .with_context(|| format!("chargement des modèles depuis {}", models_dir.display()))?;
    let (signer, persistent_key) = Signer::from_env()?;
    if !persistent_key {
        tracing::warn!("FACE_UNLOCK_SIGNING_KEY absente : clé de signature aléatoire, valable jusqu'au redémarrage");
    }
    let tickets = Tickets::from_env()?;
    match (&tickets, &device_token) {
        (Some(_), _) if !demo => tracing::info!("tickets de session obligatoires (FACE_UNLOCK_TICKET_SECRET)"),
        (Some(_), _) => tracing::info!("tickets de session acceptés, facultatifs en démo"),
        (None, None) => tracing::warn!(
            "ni FACE_UNLOCK_TICKET_SECRET ni FACE_UNLOCK_DEVICE_TOKEN : n'importe quel client peut ouvrir une session"
        ),
        (None, Some(_)) => tracing::warn!(
            "FACE_UNLOCK_DEVICE_TOKEN seul : jeton partagé connu de chaque page ; préférez les tickets (FACE_UNLOCK_TICKET_SECRET)"
        ),
    }
    if live.liveness.uses_passive() && !pool.has_liveness {
        bail!("FACE_UNLOCK_LIVENESS={:?} demande les modèles MiniFASNet (minifasnet_*.onnx) dans {}", live.liveness, models_dir.display());
    }
    tracing::info!(
        engine = face_rs::engine::Engine::NAME,
        model = %pool.model_id, license = spec.license, threshold = live.threshold, workers, threads, demo,
        liveness = ?live.liveness, passive_available = pool.has_liveness,
        "modèles chargés"
    );

    tracing::info!(window_s = limits.window_s, device = limits.max_device_failures, person = limits.max_person_failures,
                   monitoring = if admin_token.is_some() { "jeton" } else if demo { "démo, sans jeton" } else { "fermée" },
                   "limite des essais");
    let db = std::env::var("FACE_UNLOCK_DB").unwrap_or_else(|_| "data/gallery.redb".into());
    let gallery = if db.is_empty() || db == ":memory:" {
        tracing::warn!("FACE_UNLOCK_DB vide : galerie en mémoire, perdue au redémarrage");
        Gallery::new(pool.model_id.clone())
    } else {
        let g = Gallery::open(pool.model_id.clone(), Path::new(&db))?;
        let (people, templates) = g.counts();
        tracing::info!(db = %db, people, templates, "galerie chargée");
        g
    };
    let defaults = TrustRules::default();
    let rules = TrustRules {
        enabled: env_or("FACE_UNLOCK_TRUST", 1u8)? == 1,
        successes: env_or("FACE_UNLOCK_TRUST_SUCCESSES", defaults.successes)?.max(1),
        days: env_or("FACE_UNLOCK_TRUST_DAYS", defaults.days)?,
        spot_check: env_or("FACE_UNLOCK_TRUST_SPOT_CHECK", defaults.spot_check)?.clamp(0.0, 1.0),
        expiry_days: env_or("FACE_UNLOCK_TRUST_EXPIRY_DAYS", defaults.expiry_days)?,
        ..defaults
    };
    let trust = TrustStore::open(gallery.database(), rules)?;
    tracing::info!(enabled = trust.rules.enabled, successes = trust.rules.successes, days = trust.rules.days,
                   spot_check = trust.rules.spot_check, "confiance des appareils");
    let catalog = Catalog::builtin();
    let registry = registry_for(&catalog)?;
    let published = catalog.models.iter().filter(|m| m.pin.is_some()).count();
    tracing::info!(registry = registry.host(), published, known = catalog.models.len(), "catalogue des modèles");
    let models = Arc::new(ModelStore::new(pool.models_dir.clone(), catalog, registry));
    let live = LiveSettings::open(live, gallery.database(), pool.has_liveness)?;
    let allowed_origins: Vec<String> = std::env::var("FACE_UNLOCK_ALLOWED_ORIGINS")
        .unwrap_or_default()
        .split(',')
        .map(|o| o.trim().trim_end_matches('/').to_owned())
        .filter(|o| !o.is_empty())
        .collect();
    if !allowed_origins.is_empty() {
        tracing::info!(origins = ?allowed_origins, "origines autorisées (CORS et /v1/live)");
    }
    let state = Arc::new(AppState {
        gallery, pool, signer, live, device_token, demo, trust, models, allowed_origins, tickets,
        limiter: Limiter::new(limits), metrics: Metrics::default(), admin_token,
        web_dir: env_or("FACE_UNLOCK_WEB_DIR", PathBuf::from("web/dist"))?,
    });
    let listener = tokio::net::TcpListener::bind(&addr).await.with_context(|| format!("écoute sur {addr}"))?;
    tracing::info!("à l'écoute sur http://{addr}{}", if demo { " (démo : /demo/)" } else { "" });
    axum::serve(listener, router(state))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}

fn registry_for(catalog: &Catalog) -> Result<Registry> {
    let host = std::env::var("FACE_UNLOCK_MODELS_REGISTRY").ok().filter(|h| !h.is_empty()).unwrap_or_else(|| catalog.registry.clone());
    Registry::new(&host, std::env::var("FACE_UNLOCK_REGISTRY_TOKEN").ok().filter(|t| !t.is_empty()))
}

/// `face-rs pull-models`: downloads the missing published models, before the first startup.
async fn pull_models(dir: &Path, recognizer: &str, args: &[String]) -> Result<()> {
    let catalog = Catalog::builtin();
    let files: Vec<String> = if args.iter().any(|a| a == "--all") {
        catalog.models.iter().map(|m| m.file.clone()).collect()
    } else if !args.is_empty() {
        args.to_vec()
    } else {
        let mut f = vec![face_rs::models::DETECTOR_FILE.to_owned(), recognizer.to_owned()];
        f.extend(face_rs::liveness::MODELS.iter().map(|(m, _)| m.to_string()));
        f
    };
    let registry = registry_for(&catalog)?;
    std::fs::create_dir_all(dir).with_context(|| format!("création de {}", dir.display()))?;
    let mut failed = 0;
    for file in &files {
        let Some(model) = catalog.find_any(file) else { bail!("{file} n'est pas dans models/catalog.json") };
        let file = &model.file;
        let Some(pin) = &model.pin else { bail!("{file} n'est pas encore publié") };
        let dest = dir.join(file);
        if dest.exists() {
            println!("{file} : déjà présent");
            continue;
        }
        println!("{file} : {}/{}@{} ({})", registry.host(), catalog.repository(model), pin.digest, pin.version);
        let progress = face_rs::registry::Progress::default();
        let repo = catalog.repository(model);
        let fetch = registry.fetch(&repo, &pin.digest, &dest, &progress);
        tokio::pin!(fetch);
        let every = std::time::Duration::from_secs(2);
        let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
        let result = loop {
            tokio::select! {
                r = &mut fetch => break r,
                _ = tick.tick() => {
                    let (got, total) = (progress.received.load(Ordering::Relaxed), progress.total.load(Ordering::Relaxed));
                    if total > 0 && got < total {
                        println!("  {:.0} % de {:.1} Mo", 100.0 * got as f64 / total as f64, total as f64 / 1e6);
                    }
                }
            }
        };
        match result {
            Ok(()) => println!("  vérifié et écrit : {} ({:.1} Mo)", dest.display(), progress.total.load(Ordering::Relaxed) as f64 / 1e6),
            Err(e) => {
                eprintln!("  échec : {e:#}");
                failed += 1;
            }
        }
    }
    if failed > 0 {
        bail!("{failed} modèle(s) non téléchargé(s)");
    }
    Ok(())
}
