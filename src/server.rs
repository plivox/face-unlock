//! HTTP and WebSocket API.
//!
//!   GET  /health        status, model, initial threshold
//!   GET  /v1/keys       Ed25519 public key for assertions
//!   POST /v1/analyze    image (JPEG/PNG as raw body) -> box, quality, template
//!   GET  /v1/live       WebSocket: authentication on the camera stream
//!   GET  /demo/         demo application, compiled into web/dist (FACE_UNLOCK_DEMO=1)
//!   GET  /v1/admin/sites                         sites, people and devices           } FACE_UNLOCK_ADMIN_TOKEN
//!   GET  /v1/admin/models                        active and available models         }
//!   GET, DELETE /v1/admin/people?site=          people of a site, clear the site     }
//!   DELETE /v1/admin/people/{id}?site=           delete a person                     } (Bearer),
//!   DELETE /v1/admin/people/{id}/recent?site=    erase their recent templates        } or demo
//!   DELETE /v1/admin/people/{id}/devices/{key}   revoke a device's trust             } only
//!   GET, PATCH, DELETE /v1/admin/settings        decision settings                   }
//!   POST /v1/admin/tickets                       issue a session ticket              }
//!   GET  /metrics       counters in Prometheus format      } FACE_UNLOCK_ADMIN_TOKEN (Bearer),
//!   GET  /v1/stats      per-device detail, lockouts (JSON) } or demo only
//!
//! /v1/live protocol:
//!   1. the client sends {"type":"hello","ticket":…,"device":…} where the ticket, signed by the
//!      calling application, says the mode, the site and, to enrol, the person (src/tickets.rs);
//!      without tickets: {"type":"hello","site":…,"device":…,"device_token":…,"mode":"identify"}
//!      ("enroll" mode with "name": demo, or the admin token);
//!   2. the server replies {"type":"ready",…};
//!   3. the client sends a JPEG image (binary message) and waits for the reply
//!      {"type":"frame",…} before sending the next one: the rate adapts by itself;
//!   4. the server also sends {"type":"challenge",…} then a final {"type":"result",…}.

use std::{
    io::Cursor,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{
        DefaultBodyLimit, Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{
        HeaderMap, HeaderValue, Method, StatusCode,
        header::{AUTHORIZATION, CONTENT_TYPE, HOST, ORIGIN},
    },
    response::{Html, IntoResponse, Response},
    routing::get,
};
use image::{ImageReader, Limits, RgbImage};
use rand::RngCore;
use serde::Deserialize;
use serde_json::{Value, json};
use tower_http::{
    cors::{AllowOrigin, CorsLayer},
    services::{ServeDir, ServeFile},
};

use crate::{
    assertion::Signer,
    device,
    gallery::{Gallery, Ranked, Update, UpdateRules},
    limits::{Limiter, Lockout},
    live::{Dir, Event, LiveSession, Mode, Observation, Phase, RejectReason},
    metrics::{Metrics, SessionEnd},
    trust::{self, Level, TrustStore},
    pipeline::{Analysis, EmbedWhen, Pick},
    i18n::{Lang, localize},
    settings::{LiveSettings, Patch, SettingError},
    pool::{Pool, PoolError},
    registry::{ModelStore, StartError},
    tickets::{self, Ticket, TicketMode, Tickets},
};

const NOT_BUILT: &str = "<!doctype html><meta charset=utf-8><title>face-rs</title><p>The demo app is not built. In <code>web/</code>: <code>bun install &amp;&amp; bun run build</code>, then reload.";

pub const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;
pub const MAX_FRAME_BYTES: usize = 2 * 1024 * 1024;
const MAX_SIDE: u32 = 4096;
const ASSERTION_TTL_S: u64 = 60;

pub struct AppState {
    pub pool: Pool,
    pub gallery: Gallery,
    pub signer: Signer,
    /// Decision settings: startup values, changeable by the admin API.
    pub live: LiveSettings,
    pub device_token: Option<String>,
    pub demo: bool,
    pub limiter: Limiter,
    pub metrics: Metrics,
    /// Token for the monitoring routes; without it, they are only served in demo mode.
    pub admin_token: Option<String>,
    /// Compiled demo application (`bun run build` in web/).
    pub web_dir: PathBuf,
    /// Trust per person + proven device pair.
    pub trust: TrustStore,
    /// Origins allowed to call the API from a browser (CORS) and to open
    /// `/v1/live` (`FACE_UNLOCK_ALLOWED_ORIGINS`); empty: no CORS, any origin.
    pub allowed_origins: Vec<String>,
    /// Catalogue of published models and their downloads.
    pub models: Arc<ModelStore>,
    /// Session tickets (`FACE_UNLOCK_TICKET_SECRET`): required outside demo when set.
    pub tickets: Option<Tickets>,
}

impl AppState {
    /// `off` (no secret), `optional` (secret, demo) or `required`.
    pub fn tickets_policy(&self) -> &'static str {
        match (&self.tickets, self.demo) {
            (None, _) => "off",
            (Some(_), true) => "optional",
            (Some(_), false) => "required",
        }
    }
}

pub fn router(state: Arc<AppState>) -> Router {
    let mut r = Router::new()
        .route("/health", get(health))
        .route("/v1/keys", get(keys))
        .route("/v1/analyze", axum::routing::post(analyze).layer(DefaultBodyLimit::max(MAX_IMAGE_BYTES)))
        .route("/v1/live", get(live))
        .route("/metrics", get(metrics))
        .route("/v1/stats", get(stats))
        .route("/v1/admin/sites", get(admin_sites))
        .route("/v1/admin/models", get(admin_models))
        .route("/v1/admin/models/{file}/download", axum::routing::post(admin_download_model))
        .route("/v1/admin/people", get(admin_people).delete(admin_clear_site))
        .route("/v1/admin/people/{person_id}", axum::routing::delete(admin_delete_person))
        .route("/v1/admin/people/{person_id}/recent", axum::routing::delete(admin_forget_recent))
        .route("/v1/admin/people/{person_id}/devices/{key_id}", axum::routing::delete(admin_revoke_device))
        .route("/v1/admin/tickets", axum::routing::post(admin_issue_ticket))
        .route("/v1/admin/settings", get(admin_settings).patch(admin_patch_settings).delete(admin_reset_settings))
        .route("/openapi.yaml", get(|| async { yaml(include_str!("../docs/openapi.yaml")) }))
        .route("/asyncapi.yaml", get(|| async { yaml(include_str!("../docs/asyncapi.yaml")) }));
    if state.demo {

        let index = state.web_dir.join("index.html");
        if index.is_file() {
            // The application's routes fall back to index.html.
            r = r.nest_service("/demo", ServeDir::new(&state.web_dir).fallback(ServeFile::new(index)));
        } else {
            tracing::warn!("{} missing: run `bun install && bun run build` in web/", index.display());
            r = r.route("/demo", get(|| async { Html(NOT_BUILT) })).route("/demo/{*rest}", get(|| async { Html(NOT_BUILT) }));
        }
    }
    let cors = cors_layer(&state.allowed_origins);
    let r = r.with_state(state);
    match cors {
        Some(layer) => r.layer(layer),
        None => r,
    }
}

fn yaml(body: &'static str) -> Response {
    ([(CONTENT_TYPE, "application/yaml; charset=utf-8")], body).into_response()
}

/// CORS for the listed origins only: a web app on another origin can then call
/// the API from the browser (with the admin token in `Authorization`).
fn cors_layer(origins: &[String]) -> Option<CorsLayer> {
    if origins.is_empty() {
        return None;
    }
    let list: Vec<HeaderValue> = origins.iter().filter_map(|o| HeaderValue::from_str(o).ok()).collect();
    Some(
        CorsLayer::new()
            .allow_origin(AllowOrigin::list(list))
            .allow_methods([Method::GET, Method::POST, Method::PATCH, Method::DELETE])
            .allow_headers([AUTHORIZATION, CONTENT_TYPE])
            .max_age(Duration::from_secs(600)),
    )
}

/// A browser opening `/v1/live` sends `Origin`: with allowed origins configured,
/// only the service's own origin and the listed ones may connect. Clients without
/// `Origin` (servers, mobile apps) are not concerned.
fn origin_allowed(app: &AppState, headers: &HeaderMap) -> bool {
    if app.allowed_origins.is_empty() {
        return true;
    }
    let Some(origin) = headers.get(ORIGIN).and_then(|v| v.to_str().ok()) else { return true };
    if app.allowed_origins.iter().any(|o| o == origin) {
        return true;
    }
    let host = headers.get(HOST).and_then(|v| v.to_str().ok());
    let origin_host = origin.split_once("://").map(|(_, h)| h);
    host.is_some() && origin_host == host
}

async fn health(State(app): State<Arc<AppState>>) -> Json<Value> {
    let live = app.live.get();
    Json(json!({
        "status": "ok",
        "model_id": app.pool.model_id,
        "engine": crate::engine::Engine::NAME,
        "suggested_threshold": round(live.threshold as f64, 3),
        "margin": round(live.margin as f64, 3),
        "license": app.pool.spec.license,
        "liveness": live.liveness,
        "passive_available": app.pool.has_liveness,
        "passive_threshold": round(live.passive_threshold as f64, 3),
        "passive_frames": live.passive_frames,
        "limits": app.limiter.cfg,
        "workers": app.pool.workers,
        "threads_per_worker": app.pool.threads,
        "key_id": app.signer.key_id,
        "gallery_persistent": app.gallery.persistent(),
        "tickets": app.tickets_policy(),
        "trust": {
            "enabled": app.trust.rules.enabled,
            "successes": app.trust.rules.successes,
            "days": app.trust.rules.days,
            "spot_check": app.trust.rules.spot_check,
            "expiry_days": app.trust.rules.expiry_days,
        },
    }))
}

async fn keys(State(app): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({ "keys": [{ "kid": app.signer.key_id, "alg": "Ed25519", "public_key": app.signer.public_key() }] }))
}

/// Monitoring routes: admin token, or demo without a token.
fn admin_allowed(app: &AppState, headers: &HeaderMap) -> Result<(), Response> {
    match &app.admin_token {
        Some(expected) => {
            let given = headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "));
            if given.is_some_and(|t| constant_time_eq(t, expected)) {
                Ok(())
            } else {
                Err(error(StatusCode::UNAUTHORIZED, "admin_token_required"))
            }
        }
        None if app.demo => Ok(()),
        None => Err(error(StatusCode::NOT_FOUND, "not_found")),
    }
}

async fn metrics(State(app): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = admin_allowed(&app, &headers) {
        return r;
    }
    ([(axum::http::header::CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8")], app.metrics.render()).into_response()
}

async fn stats(State(app): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let live = app.live.get();
    if let Err(r) = admin_allowed(&app, &headers) {
        return r;
    }
    let blocked: Vec<Value> = app
        .limiter
        .blocked(Instant::now())
        .into_iter()
        .map(|(kind, site, id, secs)| json!({ "kind": kind, "site": site, "id": id, "retry_after_s": secs }))
        .collect();
    Json(json!({
        "liveness": live.liveness,
        "passive_threshold": live.passive_threshold,
        "limits": app.limiter.cfg,
        "sessions": app.metrics.sessions(),
        "security_events": app.metrics.security_counts(),
        "passive_scores": app.metrics.histograms(),
        "devices": app.metrics.devices(),
        "blocked": blocked,
    }))
    .into_response()
}

fn error(status: StatusCode, detail: &str) -> Response {
    (status, Json(json!({ "detail": detail }))).into_response()
}

pub fn decode(bytes: &[u8]) -> Result<RgbImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    Ok(reader.decode().context("unreadable image")?.to_rgb8())
}

fn round(v: f64, digits: i32) -> f64 {
    let k = 10f64.powi(digits);
    (v * k).round() / k
}

pub fn analysis_json(model_id: &str, r: &Analysis) -> Value {
    let t = &r.timings;
    let timings = json!({
        "detect": round(t.detect_ms, 2), "align": round(t.align_ms, 2),
        "embed": round(t.embed_ms, 2), "liveness": round(t.liveness_ms, 2), "total": round(t.total_ms, 2),
    });
    let Some(face) = &r.face else {
        return json!({ "model_id": model_id, "faces_count": 0, "face": null, "quality": null,
                       "embedding": null, "timings_ms": timings });
    };
    let [x, y, w, h] = face.bbox.map(|v| round(v as f64, 1));
    json!({
        "model_id": model_id,
        "faces_count": r.faces_count,
        "face": {
            "box": { "x": x, "y": y, "w": w, "h": h },
            "landmarks": face.landmarks.map(|p| [round(p[0] as f64, 1), round(p[1] as f64, 1)]),
            "score": round(face.score as f64, 4),
        },
        "quality": r.quality,
        "embedding": r.embedding.as_ref().map(|e| e.iter().map(|v| round(*v as f64, 6)).collect::<Vec<_>>()),
        "liveness": r.liveness.map(|v| round(v as f64, 4)),
        "timings_ms": timings,
    })
}

async fn analyze(State(app): State<Arc<AppState>>, body: Bytes) -> Response {
    let result = app
        .pool
        .run(move |a| -> Result<Analysis> { a.analyze_with(&decode(&body)?, Pick::Largest, EmbedWhen::Always, true) })
        .await;
    match result {
        Ok(Ok(r)) => Json(analysis_json(&app.pool.model_id, &r)).into_response(),
        Ok(Err(_)) => error(StatusCode::BAD_REQUEST, "invalid_image"),
        Err(PoolError::Busy) => error(StatusCode::SERVICE_UNAVAILABLE, "busy"),
        Err(PoolError::Gone) => error(StatusCode::INTERNAL_SERVER_ERROR, "worker_failed"),
    }
}

#[derive(Deserialize)]
struct SiteQuery {
    site: String,
}

// --- Administration -----------------------------------------------------------
//
// All these routes require `Authorization: Bearer <FACE_UNLOCK_ADMIN_TOKEN>` (in
// demo without a token, they are open; outside demo without a token, `404`). Every
// change is logged as a security event. The token is shared:
// the log does not say which administrator acted.

/// The sites that have people or devices, with their counts.
async fn admin_sites(State(app): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = admin_allowed(&app, &headers) {
        return r;
    }
    let mut devices = app.trust.sites(trust::now());
    let mut sites: Vec<Value> = app
        .gallery
        .sites()
        .into_iter()
        .map(|(site, people, templates, recent)| {
            let (known, trusted) = devices.remove(&site).unwrap_or_default();
            json!({ "site": site, "people": people, "templates": templates, "recent": recent,
                    "devices": known, "trusted_devices": trusted })
        })
        .collect();
    // A site with no people but with devices (people deleted in the meantime): rare, but visible.
    for (site, (known, trusted)) in devices {
        sites.push(json!({ "site": site, "people": 0, "templates": 0, "recent": 0,
                           "devices": known, "trusted_devices": trusted }));
    }
    sites.sort_by(|a, b| a["site"].as_str().cmp(&b["site"].as_str()));
    Json(json!({ "sites": sites })).into_response()
}

/// The models: the one running, its thresholds, and those available.
async fn admin_models(State(app): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let live = app.live.get();
    if let Err(r) = admin_allowed(&app, &headers) {
        return r;
    }
    let dir = &app.pool.models_dir;
    let file = |name: &str| {
        let size = std::fs::metadata(dir.join(name)).ok().map(|m| m.len());
        json!({ "file": name, "present": size.is_some(), "size_bytes": size })
    };
    let spec = app.pool.spec;
    let recognizers: Vec<Value> = crate::models::RECOGNIZERS
        .iter()
        .map(|r| {
            let mut v = file(r.file);
            v["name"] = json!(r.name);
            v["license"] = json!(r.license);
            v["default_threshold"] = json!(round(r.threshold as f64, 3));
            v["active"] = json!(r.name == spec.name);
            v
        })
        .collect();
    let liveness: Vec<Value> = crate::liveness::MODELS
        .iter()
        .map(|(f, scale)| {
            let mut v = file(f);
            v["crop_scale"] = json!(scale);
            v
        })
        .collect();
    Json(json!({
        "engine": crate::engine::Engine::NAME,
        "workers": app.pool.workers,
        "threads_per_worker": app.pool.threads,
        "active": {
            "name": spec.name, "file": spec.file, "model_id": app.pool.model_id, "license": spec.license,
            "threshold": round(live.threshold as f64, 3),
            "default_threshold": round(spec.threshold as f64, 3),
            "margin": round(live.margin as f64, 3),
        },
        "detector": file(crate::models::DETECTOR_FILE),
        "passive_liveness": {
            "available": app.pool.has_liveness,
            "threshold": round(live.passive_threshold as f64, 3),
            "frames": live.passive_frames,
            "models": liveness,
        },
        "recognizers": recognizers,
        "catalog": app.models.report(),
    }))
    .into_response()
}

/// The decision settings in use, the startup ones and whether they are saved.
async fn admin_settings(State(app): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = admin_allowed(&app, &headers) {
        return r;
    }
    Json(app.live.report()).into_response()
}

/// Changes some decision settings: new sessions use them at once.
async fn admin_patch_settings(State(app): State<Arc<AppState>>, headers: HeaderMap, body: Bytes) -> Response {
    if let Err(r) = admin_allowed(&app, &headers) {
        return r;
    }
    let patch: Patch = match serde_json::from_slice(&body) {
        Ok(p) => p,
        Err(_) => return error(StatusCode::BAD_REQUEST, "invalid_settings"),
    };
    match app.live.apply(&patch) {
        Ok(()) => {
            tracing::info!(target: "face::security", settings = %app.live.report()["settings"], "settings changed by an administrator");
            Json(app.live.report()).into_response()
        }
        Err(SettingError::Invalid(field)) => {
            (StatusCode::BAD_REQUEST, Json(json!({ "detail": "invalid_setting", "field": field }))).into_response()
        }
        Err(SettingError::PassiveUnavailable) => error(StatusCode::CONFLICT, "passive_liveness_unavailable"),
        Err(SettingError::Storage(e)) => {
            tracing::error!(error = %e, "settings not saved");
            error(StatusCode::INTERNAL_SERVER_ERROR, "settings_not_saved")
        }
    }
}

/// Back to the startup settings (environment variables).
async fn admin_reset_settings(State(app): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = admin_allowed(&app, &headers) {
        return r;
    }
    if let Err(e) = app.live.reset() {
        tracing::error!(error = %format!("{e:#}"), "settings not reset");
        return error(StatusCode::INTERNAL_SERVER_ERROR, "settings_not_saved");
    }
    tracing::info!(target: "face::security", "startup settings restored by an administrator");
    Json(app.live.report()).into_response()
}

/// Downloads a catalogue model, at the pinned version; it is used from the next startup.
async fn admin_download_model(State(app): State<Arc<AppState>>, headers: HeaderMap, axum::extract::Path(file): axum::extract::Path<String>) -> Response {
    if let Err(r) = admin_allowed(&app, &headers) {
        return r;
    }
    match app.models.start(&file) {
        Ok(()) => (StatusCode::ACCEPTED, Json(json!({ "file": file, "download": app.models.status(&file) }))).into_response(),
        Err(StartError::Unknown) => error(StatusCode::NOT_FOUND, "unknown_model"),
        Err(StartError::NotPublished) => error(StatusCode::CONFLICT, "model_not_published"),
        Err(StartError::Present) => error(StatusCode::CONFLICT, "model_present"),
        Err(StartError::Running) => error(StatusCode::CONFLICT, "download_running"),
    }
}

/// The people of a site, with their proven devices and their trust level.
async fn admin_people(State(app): State<Arc<AppState>>, headers: HeaderMap, Query(q): Query<SiteQuery>) -> Response {
    if let Err(r) = admin_allowed(&app, &headers) {
        return r;
    }
    let devices = app.trust.list(&q.site, trust::now());
    let people: Vec<Value> = app
        .gallery
        .list(&q.site)
        .into_iter()
        .map(|p| {
            let mine: Vec<_> = devices.iter().filter(|d| d.entry.person_id == p.person_id).collect();
            let mut v = serde_json::to_value(&p).unwrap_or_default();
            v["devices"] = json!(mine);
            v
        })
        .collect();
    Json(json!({ "site": q.site, "people": people })).into_response()
}

/// Erases all the people of a site, with their devices.
async fn admin_clear_site(State(app): State<Arc<AppState>>, headers: HeaderMap, Query(q): Query<SiteQuery>) -> Response {
    if let Err(r) = admin_allowed(&app, &headers) {
        return r;
    }
    let people = app.gallery.list(&q.site).len();
    app.gallery.clear(&q.site);
    let devices = app.trust.clear_site(&q.site);
    app.metrics.security("admin_site_cleared");
    tracing::warn!(target: "face::security", site = %q.site, people, devices, "site emptied by an administrator");
    Json(json!({ "deleted_people": people, "deleted_devices": devices })).into_response()
}

/// Deletes a person: their templates (enrolment and recent) and their devices.
/// This is what the right to erasure requires.
async fn admin_delete_person(
    State(app): State<Arc<AppState>>,
    headers: HeaderMap,
    axum::extract::Path(person_id): axum::extract::Path<String>,
    Query(q): Query<SiteQuery>,
) -> Response {
    if let Err(r) = admin_allowed(&app, &headers) {
        return r;
    }
    let deleted = match app.gallery.remove(&q.site, &person_id) {
        Ok(d) => d,
        Err(e) => {
            tracing::error!(site = %q.site, person = %person_id, "delete failed: {e:#}");
            return error(StatusCode::INTERNAL_SERVER_ERROR, "storage_failed");
        }
    };
    if !deleted {
        return error(StatusCode::NOT_FOUND, "unknown_person");
    }
    let devices = app.trust.revoke_person(&q.site, &person_id);
    app.metrics.security("admin_person_deleted");
    tracing::warn!(target: "face::security", site = %q.site, person = %person_id, devices,
                   "person removed by an administrator");
    Json(json!({ "deleted": true, "deleted_devices": devices })).into_response()
}

/// Erases a person's recent templates; their enrolment templates remain.
async fn admin_forget_recent(
    State(app): State<Arc<AppState>>,
    headers: HeaderMap,
    axum::extract::Path(person_id): axum::extract::Path<String>,
    Query(q): Query<SiteQuery>,
) -> Response {
    if let Err(r) = admin_allowed(&app, &headers) {
        return r;
    }
    let removed = app.gallery.forget_recent(&q.site, &person_id);
    tracing::info!(target: "face::security", site = %q.site, person = %person_id, removed,
                   "recent templates cleared by an administrator");
    Json(json!({ "removed": removed })).into_response()
}

/// Revokes a device's trust for a person (back to the `new` level).
async fn admin_revoke_device(
    State(app): State<Arc<AppState>>,
    headers: HeaderMap,
    axum::extract::Path((person_id, key_id)): axum::extract::Path<(String, String)>,
    Query(q): Query<SiteQuery>,
) -> Response {
    if let Err(r) = admin_allowed(&app, &headers) {
        return r;
    }
    let revoked = app.trust.revoke(&q.site, &person_id, &key_id);
    if revoked {
        app.metrics.security("trust_revoked");
        tracing::warn!(target: "face::security", site = %q.site, person = %person_id, device = %key_id,
                       "trust revoked by an administrator");
    }
    Json(json!({ "revoked": revoked })).into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TicketRequest {
    mode: TicketMode,
    site: String,
    #[serde(default)]
    person_id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    /// Lifetime in seconds (default 120, at most `tickets::MAX_TTL_S`).
    #[serde(default)]
    ttl_s: Option<u64>,
}

/// Issues a session ticket, for an application server that would rather ask
/// the service than sign tickets itself (and for the demo's admin tab).
async fn admin_issue_ticket(State(app): State<Arc<AppState>>, headers: HeaderMap, body: Bytes) -> Response {
    if let Err(r) = admin_allowed(&app, &headers) {
        return r;
    }
    let Some(tickets) = &app.tickets else {
        return error(StatusCode::CONFLICT, "tickets_not_enabled");
    };
    let req: TicketRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(_) => return error(StatusCode::BAD_REQUEST, "invalid_ticket_request"),
    };
    let ttl = req.ttl_s.unwrap_or(120);
    if ttl == 0 || ttl > tickets::MAX_TTL_S {
        return (StatusCode::BAD_REQUEST, Json(json!({ "detail": "invalid_ticket_request", "field": "ttl_s" }))).into_response();
    }
    let ticket = Ticket {
        jti: random_hex(16),
        mode: req.mode,
        site: req.site.trim().to_owned(),
        person_id: req.person_id.map(|p| p.trim().to_owned()),
        name: req.name.map(|n| n.trim().to_owned()),
        exp: tickets::now() + ttl,
    };
    if let Err(field) = ticket.check() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "detail": "invalid_ticket_request", "field": field }))).into_response();
    }
    tracing::info!(target: "face::security", ticket = %ticket.jti, mode = ticket.mode.as_str(), site = %ticket.site,
                   person = ?ticket.person_id, "ticket issued");
    let token = tickets.issue(&ticket);
    (StatusCode::CREATED, Json(json!({ "ticket": token, "jti": ticket.jti, "exp": ticket.exp }))).into_response()
}

// --- Live authentication ------------------------------------------------------

#[derive(Deserialize)]
struct Hello {
    r#type: String,
    /// Required without a ticket; with one, absent or equal to the ticket's.
    #[serde(default)]
    site: Option<String>,
    #[serde(default)]
    device: Option<String>,
    #[serde(default)]
    device_token: Option<String>,
    /// `identify` (default) or `enroll`; with a ticket, absent or equal to its mode.
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    name: Option<String>,
    /// Enrolment: the person's identifier at the caller (employee number…).
    #[serde(default)]
    person_id: Option<String>,
    /// Enrolment outside demo: `FACE_UNLOCK_ADMIN_TOKEN`. Replaced by tickets.
    #[serde(default)]
    admin_token: Option<String>,
    /// Session ticket signed by the calling application (`ft1.…`).
    #[serde(default)]
    ticket: Option<String>,
    /// Demo only: choose the liveness mode for this session.
    #[serde(default)]
    liveness: Option<String>,
    /// Language of the instructions and messages: `fr` (default) or `en`.
    #[serde(default)]
    lang: Option<String>,
    /// The device's P-256 public key (`raw`, base64url): the service then
    /// sends a `device_challenge` to sign before `ready`.
    #[serde(default)]
    device_key: Option<String>,
}

#[derive(Deserialize)]
struct DeviceProof {
    r#type: String,
    signature: String,
}

async fn live(State(app): State<Arc<AppState>>, headers: HeaderMap, ws: WebSocketUpgrade) -> Response {
    if !origin_allowed(&app, &headers) {
        let origin = headers.get(ORIGIN).and_then(|v| v.to_str().ok()).unwrap_or_default();
        tracing::warn!(target: "face::security", origin, "connection refused: origin not allowed");
        return error(StatusCode::FORBIDDEN, "origin_not_allowed");
    }
    ws.max_message_size(MAX_FRAME_BYTES).on_upgrade(move |mut socket| async move {
        if let Err(e) = live_session(&mut socket, app).await {
            tracing::debug!("session ended: {e:#}");
        }
        // Close cleanly: a frame the client sent before reading the result
        // must not turn the end of the session into a connection reset.
        let _ = socket.send(Message::Close(None)).await;
        let drain = async { while let Some(Ok(m)) = socket.recv().await { if matches!(m, Message::Close(_)) { break; } } };
        let _ = tokio::time::timeout(Duration::from_secs(1), drain).await;
    })
}

async fn send(socket: &mut WebSocket, v: Value) -> Result<()> {
    socket.send(Message::Text(v.to_string().into())).await?;
    Ok(())
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn random_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    rand::rng().fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Summary of a session, logged at its end whatever it is (result,
/// client gone, error): enough to understand why a session fails.
/// No image or template appears in it. This is also where the end of a session
/// is counted (monitoring, attempt limit): a client that cuts the
/// connection mid-challenge does not escape it.
struct SessionLog {
    app: Arc<AppState>,
    id: String,
    mode: String,
    site: String,
    device: String,
    started: Instant,
    frames: u32,
    with_face: u32,
    quality_ok: u32,
    issues: std::collections::BTreeMap<&'static str, u32>,
    yaw: Option<(f32, f32)>,
    pitch: Option<(f32, f32)>,
    passive: Option<(f32, f32)>,
    liveness: String,
    /// Result code: accepted, enrolled, interrupted, or the refusal reason.
    code: String,
    outcome: String,
    /// A frontal capture took place (otherwise an interrupted session does not count).
    captured: bool,
    candidate: Option<String>,
    accepted: Option<String>,
    passive_front: Option<f32>,
    passive_turn: Option<f32>,
    /// Directions requested for the challenge, and successful movements.
    challenge: Vec<Dir>,
    steps_done: usize,
    /// Template update after an acceptance.
    update: Option<Update>,
    /// Proven device key (then `device` is its identifier).
    device_key: Option<String>,
    /// Passive first (trusted device), or spot check drawn.
    passive_first: bool,
    spot_check: bool,
    trust: Option<trust::Report>,
}

impl SessionLog {
    fn new(app: Arc<AppState>, id: &str, mode: &str, site: &str, device: &str) -> Self {
        Self {
            app, id: id.into(), mode: mode.into(), site: site.into(), device: device.into(), started: Instant::now(),
            frames: 0, with_face: 0, quality_ok: 0, issues: Default::default(), yaw: None, pitch: None,
            passive: None, liveness: String::new(),
            code: "interrupted".into(),
            outcome: "interrupted (client left or error)".into(),
            captured: false, candidate: None, accepted: None, passive_front: None, passive_turn: None,
            challenge: Vec::new(), steps_done: 0, update: None,
            device_key: None, passive_first: false, spot_check: false, trust: None,
        }
    }

    fn frame(&mut self, obs: &Observation) {
        self.frames += 1;
        if obs.bbox.is_some() {
            self.with_face += 1;
        }
        if obs.quality_ok {
            self.quality_ok += 1;
        }
        for i in &obs.issues {
            *self.issues.entry(i).or_default() += 1;
        }
        let widen = |range: Option<(f32, f32)>, v: f32| Some(range.map_or((v, v), |(lo, hi)| (lo.min(v), hi.max(v))));
        if let Some(y) = obs.yaw {
            self.yaw = widen(self.yaw, y);
        }
        if let Some(p) = obs.pitch {
            self.pitch = widen(self.pitch, p);
        }
        if let Some(l) = obs.liveness {
            self.passive = widen(self.passive, l);
        }
    }

    /// Picks up the session state after each image.
    fn track(&mut self, session: &LiveSession) {
        self.captured |= session.phase != Phase::Framing;
        if self.candidate.is_none() {
            self.candidate = session.candidate().map(str::to_owned);
        }
        (self.passive_front, self.passive_turn) = session.passive_summary();
    }

    fn rejected(&mut self, reason: RejectReason) {
        self.code = reason_code(reason);
        self.outcome = format!("rejected: {reason:?}");
    }

    /// A failure that counts towards the attempt limit.
    fn is_failure(&self) -> bool {
        self.mode == "identify"
            && !matches!(self.code.as_str(), "accepted" | "empty_gallery" | "too_many_attempts")
            && (self.code != "interrupted" || self.captured)
    }
}

/// After an acceptance: adds the session template to the person's recent
/// templates, only if the identification is confident (clear score,
/// clear margin over the second candidate, successful head turn). The gallery
/// still checks the similarity with the anchors and the spacing of additions.
fn update_templates(app: &AppState, site: &str, best: &Ranked, second: Option<f32>, turned: bool, embedding: &[f32]) -> Update {
    let cfg = app.live.get();
    if !turned {
        return Update::Skipped { reason: "no_head_turn" };
    }
    if best.score < cfg.update_min_score {
        return Update::Skipped { reason: "low_score" };
    }
    if second.is_some_and(|s| best.score - s < 2.0 * cfg.margin) {
        return Update::Skipped { reason: "small_margin" };
    }
    let rules = UpdateRules {
        max_recent: cfg.update_recent,
        min_anchor: cfg.update_min_anchor,
        min_interval: Duration::from_secs_f64(cfg.update_interval_s.max(0.0)),
    };
    app.gallery.update(site, &best.person_id, embedding, &rules)
}

fn reason_code(reason: RejectReason) -> String {
    serde_json::to_value(reason).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

impl Drop for SessionLog {
    fn drop(&mut self) {
        let fmt3 = |v: Option<f32>| v.map_or("-".into(), |v| format!("{v:.3}"));
        tracing::info!(
            session = %self.id, mode = %self.mode, site = %self.site, device = %self.device,
            secs = format!("{:.1}", self.started.elapsed().as_secs_f64()),
            frames = self.frames, with_face = self.with_face, quality_ok = self.quality_ok,
            issues = ?self.issues,
            yaw = %self.yaw.map_or("-".into(), |(lo, hi)| format!("{lo:+.2}..{hi:+.2}")),
            pitch = %self.pitch.map_or("-".into(), |(lo, hi)| format!("{lo:.2}..{hi:.2}")),
            liveness = %self.liveness,
            passive = %self.passive.map_or("-".into(), |(lo, hi)| format!("{lo:.3}..{hi:.3}")),
            passive_front = %fmt3(self.passive_front), passive_turn = %fmt3(self.passive_turn),
            challenge = ?self.challenge, steps_done = self.steps_done,
            update = %self.update.as_ref().map_or("-".into(), |u| format!("{u:?}")),
            device_key = ?self.device_key, passive_first = self.passive_first, spot_check = self.spot_check,
            trust = %self.trust.as_ref().map_or("-".into(), |t| format!("{:?} → {:?} ({} successes, {} days)", t.before, t.level, t.successes, t.days)),
            "session ended: {}", self.outcome
        );
        let app = self.app.clone();
        app.metrics.session(&SessionEnd {
            mode: &self.mode, liveness: &self.liveness, outcome: &self.code, site: &self.site, device: &self.device,
            passive_front: self.passive_front, passive_turn: self.passive_turn,
        });
        if self.code == "spoof_suspected" {
            app.metrics.security("spoof_suspected");
            tracing::warn!(target: "face::security", session = %self.id, site = %self.site, device = %self.device,
                           candidate = ?self.candidate, passive_front = %fmt3(self.passive_front),
                           passive_turn = %fmt3(self.passive_turn), "suspicious image (photo or screen)");
        }
        if let Some(person) = &self.accepted {
            app.limiter.success(&self.site, &self.device, person);
        } else if self.is_failure() {
            self.lose_trust();
            for lock in app.limiter.failure(&self.site, &self.device, self.candidate.as_deref(), Instant::now()) {
                let (kind, who) = match &lock {
                    Lockout::Device => ("device_locked", self.device.as_str()),
                    Lockout::Person(p) => ("person_locked", p.as_str()),
                };
                if let Lockout::Person(p) = &lock {
                    let n = app.trust.revoke_person(&self.site, p);
                    if n > 0 {
                        tracing::warn!(target: "face::security", site = %self.site, person = %p, devices = n,
                                       "trust revoked: person locked");
                    }
                }
                app.metrics.security(kind);
                tracing::warn!(target: "face::security", session = %self.id, site = %self.site, device = %self.device,
                               blocked = %who, window_s = app.limiter.cfg.window_s,
                               "too many failures: {kind}");
            }
        }
    }
}

impl SessionLog {
    /// A failure from a proven device: it loses the trust of the targeted
    /// person; a suspicious image makes it lose everyone's trust.
    fn lose_trust(&self) {
        let Some(key) = &self.device_key else { return };
        let app = &self.app;
        let n = match (&self.candidate, self.code.as_str()) {
            (Some(person), _) => usize::from(app.trust.revoke(&self.site, person, key)),
            (None, "spoof_suspected") => app.trust.revoke_device(&self.site, key),
            _ => 0,
        };
        if n > 0 {
            app.metrics.security("trust_revoked");
            tracing::warn!(target: "face::security", session = %self.id, site = %self.site, device = %key,
                           candidate = ?self.candidate, reason = %self.code, revoked = n, "trust revoked after a failure");
        }
    }
}

/// Immediate refusal for too many attempts.
fn too_many_attempts(lang: Lang, retry_after_s: u64) -> Value {
    let reason = RejectReason::TooManyAttempts;
    json!({ "type": "result", "status": "rejected", "reason": reason, "text": localize(lang, reason.text()), "retry_after_s": retry_after_s })
}

async fn live_session(socket: &mut WebSocket, app: Arc<AppState>) -> Result<()> {
    // 1. The device introduces itself.
    let first = tokio::time::timeout(Duration::from_secs(5), socket.recv()).await.context("no hello")?;
    let hello: Hello = match first {
        Some(Ok(Message::Text(t))) => serde_json::from_str(&t).context("invalid hello")?,
        _ => anyhow::bail!("hello expected"),
    };
    let reject = |detail: &'static str| json!({ "type": "error", "detail": detail });
    let lang = Lang::parse(hello.lang.as_deref());
    if hello.r#type != "hello" {
        return send(socket, reject("hello_expected")).await;
    }
    // Ticket: what the calling application allowed for this session, used once.
    let ticket: Option<Ticket> = match (&app.tickets, &hello.ticket) {
        (Some(tickets), Some(token)) => match tickets.redeem(token, tickets::now()) {
            Ok(t) => Some(t),
            Err(e) => {
                app.metrics.security(e.metric());
                tracing::warn!(target: "face::security", site = ?hello.site, device = ?hello.device,
                               reason = e.metric(), "ticket refused");
                return send(socket, reject(e.code())).await;
            }
        },
        (None, Some(_)) => return send(socket, reject("tickets_not_enabled")).await,
        (Some(_), None) if !app.demo => {
            app.metrics.security("ticket_missing");
            return send(socket, reject("ticket_required")).await;
        }
        _ => None,
    };
    // The ticket replaces the shared device token.
    if ticket.is_none()
        && let Some(expected) = &app.device_token
        && !hello.device_token.as_deref().is_some_and(|t| constant_time_eq(t, expected))
    {
        return send(socket, reject("invalid_device_token")).await;
    }
    // Enrolment: with a ticket, in demo, or with the admin token.
    let admin = match (&app.admin_token, &hello.admin_token) {
        (Some(expected), Some(given)) => constant_time_eq(given, expected),
        _ => false,
    };
    let (mode, site, person_id) = match &ticket {
        Some(t) => {
            // The page may repeat what the ticket says, never change it.
            let differs = |given: &Option<String>, signed: Option<&str>| {
                given.as_deref().is_some_and(|g| Some(g.trim()) != signed.map(str::trim))
            };
            if differs(&hello.mode, Some(t.mode.as_str()))
                || differs(&hello.site, Some(t.site.as_str()))
                || (t.mode == TicketMode::Enroll
                    && (differs(&hello.name, t.name.as_deref()) || differs(&hello.person_id, t.person_id.as_deref())))
            {
                app.metrics.security("ticket_mismatch");
                tracing::warn!(target: "face::security", ticket = %t.jti, site = %t.site,
                               "hello differs from the ticket");
                return send(socket, reject("ticket_mismatch")).await;
            }
            let mode = match t.mode {
                TicketMode::Identify => Mode::Identify,
                TicketMode::Enroll => Mode::Enroll { name: t.name.clone().unwrap_or_default().trim().to_owned() },
            };
            (mode, t.site.clone(), t.person_id.clone())
        }
        None => {
            let Some(site) = hello.site.clone().filter(|s| !s.trim().is_empty()) else {
                return send(socket, reject("site_required")).await;
            };
            let mode = match (hello.mode.as_deref().unwrap_or("identify"), hello.name.clone()) {
                ("identify", _) => Mode::Identify,
                ("enroll", Some(name)) if (app.demo || admin) && !name.trim().is_empty() => {
                    Mode::Enroll { name: name.trim().to_owned() }
                }
                ("enroll", _) => return send(socket, reject("enroll_not_allowed")).await,
                _ => return send(socket, reject("unknown_mode")).await,
            };
            let person_id = hello.person_id.clone().filter(|_| matches!(mode, Mode::Enroll { .. }));
            if person_id.as_deref().is_some_and(|id| !crate::gallery::valid_id(id)) {
                return send(socket, reject("invalid_person_id")).await;
            }
            (mode, site, person_id)
        }
    };
    let mode_name = if matches!(mode, Mode::Enroll { .. }) { "enroll" } else { "identify" };
    let enrolled_by = if ticket.is_some() { "ticket" } else if admin { "admin" } else { "demo" };
    let ticket_id = ticket.map(|t| t.jti);
    // Liveness mode: the service's, or the one requested by the demo.
    let live = app.live.get();
    let mut cfg = live.clone();
    if let Some(requested) = &hello.liveness {
        if !app.demo {
            return send(socket, reject("liveness_override_not_allowed")).await;
        }
        match requested.parse() {
            Ok(m) => cfg.liveness = m,
            Err(_) => return send(socket, reject("unknown_liveness_mode")).await,
        }
    }
    if cfg.liveness.uses_passive() && !app.pool.has_liveness {
        return send(socket, reject("passive_liveness_unavailable")).await;
    }
    // Device proof: sign a random number with the non-exportable key.
    let device_key = match &hello.device_key {
        None => None,
        Some(public_key) => {
            let nonce = random_hex(16);
            send(socket, json!({ "type": "device_challenge", "nonce": nonce })).await?;
            let proof = match tokio::time::timeout(Duration::from_secs(5), socket.recv()).await {
                Ok(Some(Ok(Message::Text(t)))) => serde_json::from_str::<DeviceProof>(&t).ok(),
                _ => None,
            };
            let verified = proof
                .filter(|p| p.r#type == "device_proof")
                .ok_or_else(|| anyhow::anyhow!("proof missing"))
                .and_then(|p| device::verify(public_key, &device::message(&site, &nonce), &p.signature));
            match verified {
                Ok(key_id) => Some(key_id),
                Err(e) => {
                    app.metrics.security("device_proof_invalid");
                    tracing::warn!(target: "face::security", site = %site, device = ?hello.device,
                                   "device proof refused: {e:#}");
                    return send(socket, reject("invalid_device_proof")).await;
                }
            }
        }
    };
    // A proven device is identified by its key; otherwise by what it announces.
    let device = device_key.clone().or(hello.device).unwrap_or_else(|| "unknown".into());
    if matches!(mode, Mode::Identify)
        && let Some(secs) = app.limiter.device_retry_after(&site, &device, Instant::now())
    {
        app.metrics.security("blocked_device_attempt");
        tracing::warn!(target: "face::security", site = %site, device = %device, retry_after_s = secs,
                       "attempt from a locked device");
        return send(socket, too_many_attempts(lang, secs)).await;
    }
    let session_id = random_hex(8);
    let liveness_mode = cfg.liveness;
    let mut session = LiveSession::new(mode.clone(), cfg, rand::random::<bool>());
    let mut log = SessionLog::new(app.clone(), &session_id, mode_name, &site, &device);
    log.device_key = device_key.clone();
    // Trusted device: passive score first, unless a spot check.
    if let (Some(key), Mode::Identify) = (&device_key, &mode)
        && liveness_mode == crate::live::LivenessMode::Challenge
    {
        let people = app.trust.trusted_people(&site, key, trust::now());
        if !people.is_empty() {
            log.spot_check = rand::random::<f64>() < app.trust.rules.spot_check;
            log.passive_first = !log.spot_check;
            if log.passive_first {
                session.relax_for(people);
            }
        }
    }
    log.liveness = serde_json::to_value(liveness_mode)?.as_str().unwrap_or_default().to_owned();
    tracing::info!(session = %session_id, mode = mode_name, site = %site, device = %device, ticket = ?ticket_id,
                   liveness = ?liveness_mode, "session opened");
    send(socket, json!({
        "type": "ready", "session_id": session_id, "mode": mode_name, "site": site,
        "model_id": app.pool.model_id, "threshold": round(live.threshold as f64, 3),
        "timeout_s": live.timeout_for(&mode),
        "challenge_steps": live.challenge_steps,
        "liveness": liveness_mode,
        "passive_threshold": round(live.passive_threshold as f64, 3),
        "passive_frames": live.passive_frames,
        "device": { "key_id": device_key, "passive_first": log.passive_first, "spot_check": log.spot_check },
        // Requested movements (offset from the reference), to draw the progress.
        "targets": {
            "yaw": round(if mode_name == "enroll" { live.enroll_turn_yaw } else { live.turn_yaw } as f64, 3),
            "pitch_up": round(live.enroll_pitch_up as f64, 3),
            "pitch_down": round(live.enroll_pitch as f64, 3),
        },
    }))
    .await?;

    // 2. One image at a time.
    let started = Instant::now();
    loop {
        let wait = Duration::from_secs_f64(live.timeout_for(&mode) + 5.0);
        let msg = match tokio::time::timeout(wait, socket.recv()).await {
            Ok(Some(Ok(m))) => m,
            _ => return Ok(()),
        };
        let bytes = match msg {
            Message::Binary(b) => b,
            Message::Close(_) => return Ok(()),
            _ => continue,
        };
        let embed = session
            .embed_max_yaw()
            .map_or(EmbedWhen::Never, |y| EmbedWhen::IfGood { max_yaw_milli: (y * 1000.0) as u32 });
        // Passive liveness is also measured during enrolment, for information (log, demo).
        let live = session.wants_liveness() || (matches!(mode, Mode::Enroll { .. }) && app.pool.has_liveness);
        let analysis = app
            .pool
            .run(move |a| -> Result<Analysis> { a.analyze_with(&decode(&bytes)?, Pick::Largest, embed, live) })
            .await;
        let r = match analysis {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => {
                send(socket, json!({ "type": "frame", "error": "invalid_image" })).await?;
                continue;
            }
            Err(PoolError::Busy) => {
                send(socket, json!({ "type": "frame", "busy": true })).await?;
                continue;
            }
            Err(PoolError::Gone) => anyhow::bail!("worker stopped"),
        };

        let obs = Observation {
            t: started.elapsed().as_secs_f64(),
            faces: r.faces_count,
            bbox: r.face.map(|f| f.bbox),
            yaw: r.quality.as_ref().map(|q| q.yaw),
            pitch: r.quality.as_ref().map(|q| q.pitch),
            quality_ok: r.quality.as_ref().is_some_and(|q| q.ok),
            issues: r.quality.as_ref().map(|q| q.issues.clone()).unwrap_or_default(),
            embedding: r.embedding.clone(),
            liveness: r.liveness,
        };
        log.frame(&obs);
        let events = session.step(obs, &|e| app.gallery.identify(&site, e));
        let had_candidate = log.candidate.is_some();
        log.track(&session);
        // Is the recognised person blocked (too many failures in their name, from any device)?
        if !had_candidate
            && let Some(person) = log.candidate.clone()
            && let Some(secs) = app.limiter.person_retry_after(&site, &person, Instant::now())
        {
            app.metrics.security("blocked_person_attempt");
            tracing::warn!(target: "face::security", session = %session_id, site = %site, device = %device,
                           person = %person, retry_after_s = secs, "attempt on a locked person");
            log.rejected(RejectReason::TooManyAttempts);
            drop(log); // counted before the client sees the result
            return send(socket, too_many_attempts(lang, secs)).await;
        }

        let face = r.face.map(|f| json!({
            "box": { "x": f.bbox[0], "y": f.bbox[1], "w": f.bbox[2], "h": f.bbox[3] },
            "landmarks": f.landmarks,
        }));
        send(socket, json!({
            "type": "frame",
            "phase": session.phase,
            "faces": r.faces_count,
            "face": face,
            "yaw": r.quality.as_ref().map(|q| q.yaw),
            "pitch": r.quality.as_ref().map(|q| q.pitch),
            "liveness": r.liveness.map(|v| round(v as f64, 3)),
            "quality": r.quality.as_ref().map(|q| json!({ "ok": q.ok, "issues": q.issues })),
            "hint": session.hint.as_deref().map(|h| localize(lang, h)),
            "progress": session.progress(),
            "ms": round(r.timings.total_ms, 1),
        }))
        .await?;

        for ev in events {
            match ev {
                Event::Challenge { step, dir } => {
                    log.challenge.push(dir);
                    send(socket, json!({ "type": "challenge", "step": step, "dir": dir, "text": localize(lang, dir.text()) })).await?;
                }
                Event::StepDone { step } => {
                    log.steps_done += 1;
                    send(socket, json!({ "type": "step_done", "step": step })).await?;
                }
                Event::PoseDone { pose } => {
                    send(socket, json!({ "type": "pose_done", "pose": pose })).await?;
                }
                Event::PoseSkipped { pose } => {
                    send(socket, json!({ "type": "pose_skipped", "pose": pose })).await?;
                }
                Event::Accepted { best, second_score, before_score, after_score, embedding } => {
                    let update = update_templates(&app, &site, &best, second_score, log.steps_done > 0, &embedding);
                    if let Update::Added { recent, replaced, anchor } = &update {
                        app.metrics.security("template_added");
                        tracing::info!(target: "face::security", session = %session_id, site = %site, device = %device,
                                       person = %best.person_id, recent, replaced, anchor = format!("{anchor:.3}"),
                                       "recent template added");
                    }
                    log.update = Some(update.clone());
                    let head_turn = log.steps_done > 0;
                    let (passive_first, spot_check) = (log.passive_first, log.spot_check);
                    let trust = device_key
                        .as_ref()
                        .map(|key| app.trust.record_success(&site, &best.person_id, key, head_turn, trust::now()));
                    if let Some(t) = &trust
                        && t.level != t.before
                    {
                        tracing::info!(target: "face::security", session = %session_id, site = %site, device = %t.key_id,
                                       person = %best.person_id, before = ?t.before, level = ?t.level, "trust level");
                        if t.level == Level::Trusted {
                            app.metrics.security("device_trusted");
                        }
                    }
                    log.trust = trust.clone();
                    let iat = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
                    let mut claims = json!({
                        "iss": "face-rs", "aud": "kiosk", "kid": app.signer.key_id,
                        "sub": best.person_id, "site": site, "device": device,
                        "sid": session_id, "jti": random_hex(12),
                        "score": round(best.score as f64, 4), "model_id": app.pool.model_id,
                        // How liveness was verified, and on which proven device:
                        // the application can require a head turn for a sensitive action.
                        "liveness": if head_turn { "head_turn" } else { "passive" },
                        "device_key": device_key, "trust": trust.as_ref().map(|t| t.level),
                        "iat": iat, "exp": iat + ASSERTION_TTL_S,
                    });
                    // The application checks that the assertion answers its own ticket.
                    if let Some(jti) = &ticket_id {
                        claims["ticket"] = json!(jti);
                    }
                    log.code = "accepted".into();
                    log.accepted = Some(best.person_id.clone());
                    log.outcome = format!("recognised {} (score {:.3}, 2nd {:?})", best.person_id, best.score, second_score);
                    drop(log); // counted before the client sees the result
                    send(socket, json!({
                        "type": "result", "status": "accepted",
                        "person": { "id": best.person_id, "name": best.name },
                        "score": best.score, "second_score": second_score,
                        "before_score": before_score, "after_score": after_score,
                        "assertion": app.signer.sign(&claims),
                        "template_update": update,
                        "trust": trust, "passive_first": passive_first, "spot_check": spot_check,
                    }))
                    .await?;
                    return Ok(());
                }
                Event::Rejected(reason) => {
                    log.rejected(reason);
                    drop(log);
                    send(socket, json!({
                        "type": "result", "status": "rejected", "reason": reason, "text": localize(lang, reason.text()),
                    }))
                    .await?;
                    return Ok(());
                }
                Event::Enrolled { embeddings, poses } => {
                    let Mode::Enroll { name } = &mode else { unreachable!() };
                    let n = embeddings.len();
                    let id = app.gallery.enroll(&site, person_id.as_deref(), name, &app.pool.model_id, embeddings)?;
                    app.metrics.security("person_enrolled");
                    tracing::info!(target: "face::security", session = %session_id, site = %site, person = %id,
                                   by = enrolled_by, ticket = ?ticket_id, templates = n, "person enrolled");
                    log.code = "enrolled".into();
                    log.outcome = format!("enrolled {id} ({n} templates, poses {poses:?})");
                    drop(log);
                    send(socket, json!({
                        "type": "result", "status": "enrolled",
                        "person": { "id": id, "name": name }, "templates": n, "poses": poses,
                    }))
                    .await?;
                    return Ok(());
                }
            }
        }
    }
}
