//! End to end: the real server, the real models, a WebSocket client.
//!
//! Without a camera, the "head turn" is simulated with the same photo and
//! its mirror image (yaw +0.17 and −0.12: YuNet's landmarks are not
//! perfectly symmetrical). Before the challenge, the client alternates both: the
//! reference lands near 0, and each image deviates from it by about ±0.15. The
//! challenge thresholds are lowered accordingly for this test. A still photo,
//! however, must fail the challenge: its rotation relative to itself stays zero.

use std::{path::Path, sync::Arc, time::Duration};

use axum::body::Body;
use face_rs::{
    assertion::{Signer, verify},
    gallery::Gallery,
    limits::{LimitConfig, Limiter},
    live::Config,
    metrics::Metrics,
    models::recognizer_spec,
    pool::Pool,
    registry::{Catalog, CatalogModel, ModelStore, Pin, Registry},
    settings::LiveSettings,
    server::{AppState, router},
    tickets::{Ticket, TicketMode, Tickets},
    trust::{TrustRules, TrustStore},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD as B64URL};
use futures_util::{SinkExt, StreamExt};
use p256::ecdsa::{SigningKey, signature::Signer as _};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;
use tower::ServiceExt;

fn png_as_jpeg(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/data/{name}.png"));
    let img = image::open(path).unwrap().to_rgb8();
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

fn state(device_token: Option<&str>) -> Arc<AppState> {
    state_with(device_token, true, None)
}

/// `demo`: `FACE_UNLOCK_DEMO=1`; `admin_token`: `FACE_UNLOCK_ADMIN_TOKEN`.
fn state_with(device_token: Option<&str>, demo: bool, admin_token: Option<&str>) -> Arc<AppState> {
    build_state(device_token, demo, admin_token, None)
}

/// `models`: a test catalogue and download directory; otherwise the real ones.
fn build_state(device_token: Option<&str>, demo: bool, admin_token: Option<&str>, models: Option<ModelStore>) -> Arc<AppState> {
    Arc::new(base_state(device_token, demo, admin_token, models))
}

fn base_state(device_token: Option<&str>, demo: bool, admin_token: Option<&str>, models: Option<ModelStore>) -> AppState {
    let spec = recognizer_spec("edgeface_base").unwrap();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("models");
    let pool = Pool::start(dir.clone(), spec, 1, 2, 4).unwrap();
    let models = models.unwrap_or_else(|| ModelStore::new(dir, Catalog::builtin(), Registry::new("ghcr.io", None).unwrap()));
    let mut live = Config::new(spec.threshold);
    live.turn_yaw = 0.10;
    live.center_yaw = 0.15;
    live.hold_s = 0.2;
    live.step_timeout_s = 2.0;
    live.total_timeout_s = 6.0;
    // Circle enrolment: left and right simulated by the photo and its
    // mirror image; the chin does not move on a photo, up and down are
    // skipped when the timeout expires.
    live.enroll_spacing_s = 0.0; // capture the photo and its mirror image: reference near 0
    live.enroll_turn_yaw = 0.10;
    live.enroll_circle_timeout_s = 1.5;
    live.enroll_still_yaw = 1.0; // the photo and its mirror image alternate: "still" on average
    live.enroll_still_pitch = 1.0;
    live.enroll_timeout_s = 6.0;
    AppState {
        gallery: Gallery::new(pool.model_id.clone()),
        pool,
        signer: Signer::from_seed([3; 32]),
        live: LiveSettings::memory(live),
        allowed_origins: vec!["https://app.example".into()],
        device_token: device_token.map(str::to_owned),
        demo,
        limiter: Limiter::new(LimitConfig { window_s: 60, max_device_failures: 2, max_person_failures: 0 }),
        metrics: Metrics::default(),
        admin_token: admin_token.map(str::to_owned),
        web_dir: "web/dist".into(),
        trust: TrustStore::memory(TrustRules { successes: 2, days: 1, spot_check: 0.0, ..TrustRules::default() }),
        models: Arc::new(models),
        tickets: None,
    }
}

async fn serve(state: Arc<AppState>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
    format!("ws://{addr}/v1/live")
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn recv(ws: &mut Ws) -> Value {
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(10), ws.next()).await.unwrap().unwrap().unwrap();
        if let Message::Text(t) = msg {
            return serde_json::from_str(&t).unwrap();
        }
    }
}

/// Opens a session, then sends the images chosen by `next_frame`, until the result.
async fn session(url: &str, hello: Value, next_frame: impl FnMut(&Value) -> Vec<u8>) -> (Vec<Value>, Value) {
    session_as(url, hello, None, next_frame).await
}

/// Test device key, and its public key as the browser sends it.
fn device_key(seed: u8) -> (SigningKey, String) {
    let sk = SigningKey::from_slice(&[seed; 32]).unwrap();
    (sk.clone(), B64URL.encode(sk.verifying_key().to_sec1_point(false).as_bytes()))
}

/// Like `session`, from a device that proves its key (`device_key`). The
/// boolean: sign with a key other than the announced one. `ready` is the
/// first message seen.
async fn session_as(
    url: &str,
    mut hello: Value,
    device: Option<(&SigningKey, &str, bool)>,
    mut next_frame: impl FnMut(&Value) -> Vec<u8>,
) -> (Vec<Value>, Value) {
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    if let Some((_, public_key, _)) = device {
        hello["device_key"] = json!(public_key);
    }
    ws.send(Message::Text(hello.to_string().into())).await.unwrap();
    let mut ready = recv(&mut ws).await;
    if ready["type"] == "device_challenge" {
        let (sk, _, forge) = device.expect("défi sans clé");
        let msg = face_rs::device::message(hello["site"].as_str().unwrap(), ready["nonce"].as_str().unwrap());
        let signer = if forge { SigningKey::from_slice(&[99; 32]).unwrap() } else { sk.clone() };
        let sig: p256::ecdsa::Signature = signer.sign(msg.as_bytes());
        let proof = json!({ "type": "device_proof", "signature": B64URL.encode(sig.to_bytes()) });
        ws.send(Message::Text(proof.to_string().into())).await.unwrap();
        ready = recv(&mut ws).await;
    }
    if ready["type"] != "ready" {
        return (vec![], ready);
    }
    let mut seen = vec![ready];
    let mut last = json!({});
    loop {
        ws.send(Message::Binary(next_frame(&last).into())).await.unwrap();
        loop {
            let m = recv(&mut ws).await;
            match m["type"].as_str().unwrap() {
                "result" => return (seen, m),
                "frame" => {
                    last = m.clone();
                    seen.push(m);
                    break;
                }
                _ => seen.push(m),
            }
        }
    }
}

/// Chooses the next image: during a challenge movement, the requested side;
/// in the enrolment circle, the photo then its mirror image in runs of
/// three (head to the left, then to the right); otherwise both alternately
/// (frontal, on average).
fn head_turn<'a>(lena: &'a [u8], flip: &'a [u8]) -> impl FnMut(&Value) -> Vec<u8> + 'a {
    let mut n = 0;
    move |last| {
        n += 1;
        // Reply to the previous image: current step and challenge direction.
        let phase = last["phase"].as_str();
        let dir = last["progress"]["dir"].as_str();
        match (phase, dir) {
            (Some("challenge"), Some("left")) => lena.to_vec(),
            (Some("challenge"), Some("right")) => flip.to_vec(),
            (Some("poses"), _) if (n / 3) % 2 == 0 => lena.to_vec(),
            (Some("poses"), _) => flip.to_vec(),
            _ if n % 2 == 0 => lena.to_vec(),
            _ => flip.to_vec(),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn enroll_then_identify_with_head_turn() {
    let app = state(None);
    let public_key = app.signer.public_key();
    let url = serve(app.clone()).await;
    let (lena, lena_flip, messi) = (png_as_jpeg("lena"), png_as_jpeg("lena_flip"), png_as_jpeg("messi"));

    // Circle enrolment (demo): frontal, left, right; up and down skipped.
    let (seen, result) = session(&url, json!({"type": "hello", "site": "s1", "mode": "enroll", "name": "Lena"}),
                                 head_turn(&lena, &lena_flip)).await;
    let trace: Vec<String> = seen.iter().map(|m| format!("{} {} {} yaw={} p={}", m["type"], m["phase"], m["pose"], m["yaw"], m["progress"])).collect();
    assert_eq!(result["status"], "enrolled", "{result}\n{}", trace.join("\n"));
    assert_eq!(result["poses"], json!(["left", "right"]));
    assert_eq!(result["templates"], 4);
    let skipped: Vec<_> = seen.iter().filter(|m| m["type"] == "pose_skipped").map(|m| m["pose"].clone()).collect();
    assert_eq!(skipped, vec![json!("up"), json!("down")]);
    // A second person, so that the margin matters.
    let (_, result) = session(&url, json!({"type": "hello", "site": "s1", "mode": "enroll", "name": "Lionel"}),
                              |_| messi.clone()).await;
    // Messi's face is too small (insufficient quality): enrolment does not complete, it expires.
    assert_ne!(result["status"], "enrolled");

    // Identification: frontal, then the challenge (left = yaw +, right = yaw −), then frontal.
    let (seen, result) = session(&url, json!({"type": "hello", "site": "s1", "device": "t1", "mode": "identify"}),
        head_turn(&lena, &lena_flip)).await;
    let challenges: Vec<_> = seen.iter().filter(|m| m["type"] == "challenge").collect();
    assert_eq!(challenges.len(), 1, "un seul mouvement par défaut : {seen:?}");
    assert_eq!(seen.iter().filter(|m| m["type"] == "step_done").count(), 1);
    let trace: Vec<String> = seen.iter().map(|m| format!("{} {} yaw={} q={} hint={}", m["type"], m["phase"], m["yaw"], m["quality"], m["hint"])).collect();
    assert_eq!(result["status"], "accepted", "{result}\n{}", trace.join("\n"));
    assert_eq!(result["person"]["name"], "Lena");

    // The assertion is signed by the service and carries the site and the device.
    let claims = verify(result["assertion"].as_str().unwrap(), &public_key).unwrap();
    assert_eq!(claims["sub"], result["person"]["id"]);
    assert_eq!(claims["site"], "s1");
    assert_eq!(claims["device"], "t1");
    assert_eq!(claims["exp"].as_u64().unwrap() - claims["iat"].as_u64().unwrap(), 60);

    // Confident identification, with a head turn: a recent template is added.
    assert_eq!(result["template_update"]["status"], "added", "{result}");
    let lena_info = app.gallery.list("s1").into_iter().find(|p| p.name == "Lena").unwrap();
    assert_eq!((lena_info.templates, lena_info.recent), (4, 1));
    // Right after, a second one: too soon (one per person every 10 minutes).
    let (_, result) = session(&url, json!({"type": "hello", "site": "s1", "device": "t1", "mode": "identify"}),
        head_turn(&lena, &lena_flip)).await;
    assert_eq!(result["status"], "accepted", "{result}");
    assert_eq!(result["template_update"], json!({"status": "skipped", "reason": "too_soon"}));

    // On another site, nobody is enrolled.
    let (_, result) = session(&url, json!({"type": "hello", "site": "s2", "mode": "identify"}),
        head_turn(&lena, &lena_flip)).await;
    assert_eq!(result["reason"], "empty_gallery", "{result}");
    assert_eq!(result["text"], "Personne n'est enrôlé sur ce site.");

    // In English: instructions and messages follow the `lang` of the hello.
    let (seen, result) = session(&url, json!({"type": "hello", "site": "s2", "mode": "identify", "lang": "en"}),
        head_turn(&lena, &lena_flip)).await;
    assert_eq!(result["text"], "Nobody is enrolled on this site.", "{result}");
    let hints: Vec<&str> = seen.iter().filter_map(|m| m["hint"].as_str()).collect();
    assert!(hints.contains(&"Hold the pose…"), "{hints:?}");
    assert!(!hints.iter().any(|h| h.contains("Tenez") || h.contains("Regardez")), "{hints:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn still_photo_fails_the_challenge() {
    let app = state(None);
    let url = serve(app.clone()).await;
    let (lena, lena_flip) = (png_as_jpeg("lena"), png_as_jpeg("lena_flip"));
    let (_, r) = session(&url, json!({"type": "hello", "site": "s1", "mode": "enroll", "name": "Lena"}),
                         head_turn(&lena, &lena_flip)).await;
    assert_eq!(r["status"], "enrolled", "{r}");

    // Always the same photo, even during the challenge: the head "does not turn".
    // Rotation is measured relative to the yaw of the photo itself: it stays zero.
    let (seen, result) = session(&url, json!({"type": "hello", "site": "s1", "mode": "identify"}), |_| lena.clone()).await;
    assert!(seen.iter().any(|m| m["type"] == "challenge"));
    assert_eq!(result["status"], "rejected");
    assert_eq!(result["reason"], "liveness_failed", "{result}");
}

#[tokio::test(flavor = "multi_thread")]
async fn passive_liveness_modes() {
    let app = state(None);
    let url = serve(app.clone()).await;
    let (lena, lena_flip) = (png_as_jpeg("lena"), png_as_jpeg("lena_flip"));
    let spoof = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/spoof_f2.png")).unwrap();
    let (_, r) = session(&url, json!({"type": "hello", "site": "s1", "mode": "enroll", "name": "Lena"}),
                         head_turn(&lena, &lena_flip)).await;
    assert_eq!(r["status"], "enrolled", "{r}");

    // "auto": the digital photo has a clear passive score (≈ 0.99): recognised with no gesture at all.
    let (seen, r) = session(&url, json!({"type": "hello", "site": "s1", "mode": "identify", "liveness": "auto"}),
                            |_| lena.clone()).await;
    assert_eq!(r["status"], "accepted", "{r}");
    assert!(!seen.iter().any(|m| m["type"] == "challenge"), "aucun défi demandé");
    // Without a head turn, templates are not updated.
    assert_eq!(r["template_update"], json!({"status": "skipped", "reason": "no_head_turn"}));
    assert!(seen.iter().filter_map(|m| m["liveness"].as_f64()).all(|s| s > 0.9));

    // "passive": a photo of a photo (score ≈ 0.002) is rejected, with no gesture requested.
    let (seen, r) = session(&url, json!({"type": "hello", "site": "s1", "mode": "identify", "liveness": "passive"}),
                            |_| spoof.clone()).await;
    assert_eq!(r["reason"], "spoof_suspected", "{r}");
    assert!(!seen.iter().any(|m| m["type"] == "challenge"));
}

#[tokio::test(flavor = "multi_thread")]
async fn repeated_failures_lock_the_device_and_show_in_monitoring() {
    let app = state(None); // at most 2 failures per device
    let url = serve(app.clone()).await;
    let (lena, lena_flip) = (png_as_jpeg("lena"), png_as_jpeg("lena_flip"));
    let (_, r) = session(&url, json!({"type": "hello", "site": "s1", "mode": "enroll", "name": "Lena"}),
                         head_turn(&lena, &lena_flip)).await;
    assert_eq!(r["status"], "enrolled", "{r}");

    // Shadow mode: the head turn decides, the passive score is only measured.
    let (seen, r) = session(&url, json!({"type": "hello", "site": "s1", "device": "phone-a", "liveness": "shadow"}),
                            head_turn(&lena, &lena_flip)).await;
    assert_eq!(r["status"], "accepted", "{r}");
    assert!(seen.iter().any(|m| m["type"] == "challenge"));
    assert!(seen.iter().any(|m| m["liveness"].as_f64().is_some()), "score passif calculé");

    // Two still photos from the same phone: two failures, then lockout.
    let hello = json!({"type": "hello", "site": "s1", "device": "phone-x"});
    for _ in 0..2 {
        let (_, r) = session(&url, hello.clone(), |_| lena.clone()).await;
        assert_eq!(r["reason"], "liveness_failed", "{r}");
    }
    let (_, r) = session(&url, hello.clone(), |_| lena.clone()).await;
    assert_eq!(r["reason"], "too_many_attempts", "{r}");
    assert!(r["retry_after_s"].as_u64().unwrap() > 0);
    // Another phone is not affected.
    let (_, r) = session(&url, json!({"type": "hello", "site": "s1", "device": "phone-a"}), head_turn(&lena, &lena_flip)).await;
    assert_eq!(r["status"], "accepted", "{r}");

    // Monitoring (demo: no token).
    let get = |path: &'static str| {
        let app = app.clone();
        async move {
            let res = router(app).oneshot(axum::http::Request::get(path).body(Body::empty()).unwrap()).await.unwrap();
            assert_eq!(res.status(), 200);
            String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap()
        }
    };
    let stats: Value = serde_json::from_str(&get("/v1/stats").await).unwrap();
    assert_eq!(stats["security_events"]["device_locked"], 1, "{stats}");
    assert_eq!(stats["security_events"]["blocked_device_attempt"], 1, "{stats}");
    assert_eq!(stats["blocked"][0]["id"], "phone-x", "{stats}");
    let accepted_shadow = stats["sessions"].as_array().unwrap().iter().find(|s| {
        s["mode"] == "identify" && s["liveness"] == "shadow" && s["outcome"] == "accepted"
    });
    assert_eq!(accepted_shadow.map(|s| s["count"].clone()), Some(json!(1)), "{stats}");
    let x = stats["devices"].as_array().unwrap().iter().find(|d| d["device"] == "phone-x").unwrap();
    assert_eq!((x["sessions"].as_u64(), x["accepted"].as_u64()), (Some(2), Some(0)));
    let text = get("/metrics").await;
    assert!(text.contains(r#"face_sessions_total{mode="identify",liveness="shadow",outcome="accepted"} 1"#), "{text}");
    assert!(text.contains(r#"face_passive_front_count{session="accepted"} 1"#), "{text}");
    assert!(text.contains(r#"face_sessions_total{mode="identify",liveness="challenge",outcome="liveness_failed"} 2"#), "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn device_token_and_enroll_are_checked() {
    let url = serve(state(Some("s3cret"))).await;
    let (_, r) = session(&url, json!({"type": "hello", "site": "s1"}), |_| vec![]).await;
    assert_eq!(r["detail"], "invalid_device_token");
    let (_, r) = session(&url, json!({"type": "hello", "site": "s1", "device_token": "s3cret", "mode": "enroll"}), |_| vec![]).await;
    assert_eq!(r["detail"], "enroll_not_allowed", "un nom est exigé");
}

#[tokio::test(flavor = "multi_thread")]
async fn analyze_endpoint_matches_python() {
    let app = state(None);
    let golden: Value = serde_json::from_str(
        &std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/golden.json")).unwrap(),
    )
    .unwrap();
    let png = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/lena.png")).unwrap();
    let res = router(app)
        .oneshot(axum::http::Request::post("/v1/analyze").body(Body::from(png)).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let body: Value = serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let want = &golden["edgeface_base"]["cases"]["lena"]["embedding"];
    let cos: f64 = body["embedding"].as_array().unwrap().iter().zip(want.as_array().unwrap())
        .map(|(a, b)| a.as_f64().unwrap() * b.as_f64().unwrap()).sum();
    assert!(cos > 0.9999, "{cos}");
    assert_eq!(body["faces_count"], 1);
    assert_eq!(body["quality"]["ok"], true);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_proven_device_earns_trust_then_loses_it() {
    let app = state(None); // trust after 2 successes with movement, over 1 day; no surprise check
    let url = serve(app.clone()).await;
    let (lena, lena_flip) = (png_as_jpeg("lena"), png_as_jpeg("lena_flip"));
    let (_, r) = session(&url, json!({"type": "hello", "site": "s1", "mode": "enroll", "name": "Lena"}),
                         head_turn(&lena, &lena_flip)).await;
    assert_eq!(r["status"], "enrolled", "{r}");
    let (sk, pk) = device_key(5);
    let identify = || json!({"type": "hello", "site": "s1", "device": "phone-a", "mode": "identify"});

    // A signature that does not match the announced key: rejected.
    let (_, r) = session_as(&url, identify(), Some((&sk, &pk, true)), |_| lena.clone()).await;
    assert_eq!(r["detail"], "invalid_device_proof", "{r}");

    // Two identifications with a head turn: the device becomes trusted.
    for expected in ["new", "trusted"] {
        let (seen, r) = session_as(&url, identify(), Some((&sk, &pk, false)), head_turn(&lena, &lena_flip)).await;
        assert_eq!(r["status"], "accepted", "{r}");
        assert!(seen.iter().any(|m| m["type"] == "challenge"), "mouvement demandé");
        assert_eq!(r["trust"]["level"], expected, "{r}");
        let claims = verify(r["assertion"].as_str().unwrap(), &app.signer.public_key()).unwrap();
        assert_eq!(claims["liveness"], "head_turn");
        assert_eq!(claims["device_key"], r["trust"]["key_id"]);
    }

    // Trusted device: the sharp photo passes on the passive score, with no gesture.
    let (seen, r) = session_as(&url, identify(), Some((&sk, &pk, false)), |_| lena.clone()).await;
    assert_eq!(seen[0]["device"]["passive_first"], true, "{}", seen[0]);
    assert_eq!(r["status"], "accepted", "{r}");
    assert!(!seen.iter().any(|m| m["type"] == "challenge"), "aucun geste");
    let claims = verify(r["assertion"].as_str().unwrap(), &app.signer.public_key()).unwrap();
    assert_eq!((claims["liveness"].as_str(), claims["trust"].as_str()), (Some("passive"), Some("trusted")));

    // Same device announced, without the key: nothing is relaxed.
    let (seen, r) = session(&url, identify(), |_| lena.clone()).await;
    assert!(seen.iter().any(|m| m["type"] == "challenge"));
    assert_eq!(r["reason"], "liveness_failed", "{r}");

    // A failure targeting Lena from the trusted device ("both": gesture required): trust withdrawn.
    let mut both = identify();
    both["liveness"] = json!("both");
    let (_, r) = session_as(&url, both, Some((&sk, &pk, false)), |_| lena.clone()).await;
    assert_eq!(r["reason"], "liveness_failed", "{r}");
    let (seen, _) = session_as(&url, identify(), Some((&sk, &pk, false)), head_turn(&lena, &lena_flip)).await;
    assert_eq!(seen[0]["device"]["passive_first"], false, "plus de passif d'abord");
    assert!(seen.iter().any(|m| m["type"] == "challenge"));

    // The device has started again from zero, then has one success.
    let devices = app.trust.list("s1", face_rs::trust::now());
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].entry.successes, 1);
}

/// HTTP call to the API, with or without the admin token.
async fn http(app: &Arc<AppState>, method: &str, path: &str, token: Option<&str>) -> (u16, Value) {
    let mut req = axum::http::Request::builder().method(method).uri(path);
    if let Some(t) = token {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    let res = router(app.clone()).oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
    let status = res.status().as_u16();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_admin_api_enrols_lists_and_deletes_people_outside_demo() {
    let app = state_with(None, false, Some("adm"));
    let url = serve(app.clone()).await;
    let (lena, lena_flip) = (png_as_jpeg("lena"), png_as_jpeg("lena_flip"));
    let enroll = |token: Option<&str>, id: &str| {
        json!({"type": "hello", "site": "s1", "mode": "enroll", "name": "Lena", "person_id": id, "admin_token": token})
    };

    // Outside the demo, enrolment requires the admin token and a valid identifier.
    let (_, r) = session(&url, enroll(None, "E-1042"), |_| lena.clone()).await;
    assert_eq!(r["detail"], "enroll_not_allowed", "{r}");
    let (_, r) = session(&url, enroll(Some("faux"), "E-1042"), |_| lena.clone()).await;
    assert_eq!(r["detail"], "enroll_not_allowed", "{r}");
    let (_, r) = session(&url, enroll(Some("adm"), "E 1042"), |_| lena.clone()).await;
    assert_eq!(r["detail"], "invalid_person_id", "{r}");
    let (_, r) = session(&url, enroll(Some("adm"), "E-1042"), head_turn(&lena, &lena_flip)).await;
    assert_eq!((r["status"].as_str(), r["person"]["id"].as_str()), (Some("enrolled"), Some("E-1042")), "{r}");

    // The assertion designates the person by the caller's identifier.
    let (sk, pk) = device_key(8);
    let identify = json!({"type": "hello", "site": "s1", "device": "phone-a", "mode": "identify"});
    let (_, r) = session_as(&url, identify.clone(), Some((&sk, &pk, false)), head_turn(&lena, &lena_flip)).await;
    assert_eq!(r["status"], "accepted", "{r}");
    let claims = verify(r["assertion"].as_str().unwrap(), &app.signer.public_key()).unwrap();
    assert_eq!(claims["sub"], "E-1042");

    // Admin routes require the token; the old demo routes no longer exist.
    assert_eq!(http(&app, "GET", "/v1/admin/people?site=s1", None).await.0, 401);
    assert_eq!(http(&app, "GET", "/v1/admin/people?site=s1", Some("faux")).await.0, 401);
    assert_eq!(http(&app, "GET", "/v1/demo/gallery?site=s1", None).await.0, 404);
    // Sites and models.
    assert_eq!(http(&app, "GET", "/v1/admin/sites", None).await.0, 401);
    let (_, sites) = http(&app, "GET", "/v1/admin/sites", Some("adm")).await;
    assert_eq!(sites["sites"][0]["site"], "s1", "{sites}");
    assert_eq!((sites["sites"][0]["people"].as_u64(), sites["sites"][0]["devices"].as_u64()), (Some(1), Some(1)), "{sites}");
    let (_, models) = http(&app, "GET", "/v1/admin/models", Some("adm")).await;
    assert_eq!(models["active"]["name"], "edgeface_base", "{models}");
    assert_eq!(models["detector"]["present"], true);
    assert_eq!(models["passive_liveness"]["available"], true);
    let edgeface = models["recognizers"].as_array().unwrap().iter().find(|r| r["active"] == true).unwrap();
    assert_eq!((edgeface["present"].as_bool(), edgeface["name"].as_str()), (Some(true), Some("edgeface_base")));
    let (status, list) = http(&app, "GET", "/v1/admin/people?site=s1", Some("adm")).await;
    assert_eq!(status, 200);
    let lena_row = &list["people"][0];
    assert_eq!((lena_row["person_id"].as_str(), lena_row["templates"].as_u64()), (Some("E-1042"), Some(4)), "{list}");
    let key_id = lena_row["devices"][0]["key_id"].as_str().unwrap().to_owned();
    assert_eq!(lena_row["devices"][0]["level"], "new");

    // Withdraw a device's trust, erase recent templates.
    let (_, r) = http(&app, "DELETE", &format!("/v1/admin/people/E-1042/devices/{key_id}?site=s1"), Some("adm")).await;
    assert_eq!(r["revoked"], true);
    let (status, _) = http(&app, "DELETE", "/v1/admin/people/E-1042/recent?site=s1", Some("adm")).await;
    assert_eq!(status, 200);

    // Delete the person: they are no longer recognised.
    assert_eq!(http(&app, "DELETE", "/v1/admin/people/E-1042?site=s1", None).await.0, 401);
    let (status, r) = http(&app, "DELETE", "/v1/admin/people/E-1042?site=s1", Some("adm")).await;
    assert_eq!((status, r["deleted"].as_bool()), (200, Some(true)), "{r}");
    assert_eq!(http(&app, "DELETE", "/v1/admin/people/E-1042?site=s1", Some("adm")).await.0, 404);
    assert_eq!(http(&app, "GET", "/v1/admin/people?site=s1", Some("adm")).await.1["people"], json!([]));
    let (_, r) = session(&url, identify, head_turn(&lena, &lena_flip)).await;
    assert_eq!(r["reason"], "empty_gallery", "{r}");
}

/// A minimal OCI registry: token on the first 401, manifest, layer served via
/// a redirect (like ghcr.io). `served`: what the redirect actually returns.
async fn fake_registry(blob: &[u8], served: Vec<u8>) -> (String, String) {
    use axum::{
        Router,
        http::{HeaderMap, StatusCode, header},
        response::IntoResponse,
        routing::get,
    };
    use sha2::{Digest, Sha256};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let layer = format!("sha256:{:x}", Sha256::digest(blob));
    let manifest = serde_json::to_vec(&json!({
        "schemaVersion": 2,
        "mediaType": "application/vnd.oci.image.manifest.v1+json",
        "artifactType": face_rs::registry::ARTIFACT_TYPE,
        "config": {"mediaType": "application/vnd.oci.empty.v1+json", "digest": "sha256:44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a", "size": 2},
        "layers": [{"mediaType": face_rs::registry::LAYER_TYPE, "digest": layer, "size": blob.len(),
                    "annotations": {"org.opencontainers.image.title": "fake.onnx"}}],
    }))
    .unwrap();
    let digest = format!("sha256:{:x}", Sha256::digest(&manifest));
    let authorized = |h: &HeaderMap| h.get(header::AUTHORIZATION).is_some_and(|v| v == "Bearer t1");
    let challenge = format!(r#"Bearer realm="{base}/token",service="fake",scope="repository:test/models/fake:pull""#);
    let deny = move || (StatusCode::UNAUTHORIZED, [(header::WWW_AUTHENTICATE, challenge.clone())]).into_response();
    let (deny2, served) = (deny.clone(), Arc::new(served));
    let app = Router::new()
        .route("/token", get(|| async { axum::Json(json!({"token": "t1"})) }))
        .route("/v2/test/models/fake/manifests/{d}", get(move |h: HeaderMap| async move {
            if authorized(&h) { manifest.clone().into_response() } else { deny() }
        }))
        .route("/v2/test/models/fake/blobs/{d}", get(move |h: HeaderMap| async move {
            if authorized(&h) { (StatusCode::TEMPORARY_REDIRECT, [(header::LOCATION, "/storage")]).into_response() } else { deny2() }
        }))
        .route("/storage", get(move || async move { served.as_ref().clone() }));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, digest)
}

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
    let dir = std::env::temp_dir().join(format!("face-rs-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn test_catalog(base: &str, digest: &str) -> Catalog {
    let model = |file: &str, pin: Option<Pin>| CatalogModel {
        package: file.trim_end_matches(".onnx").into(),
        file: file.into(), role: "recognizer".into(), license: "MIT".into(), description: String::new(), pin,
    };
    Catalog {
        registry: base.into(),
        namespace: "test/models".into(),
        models: vec![model("fake.onnx", Some(Pin { version: "1".into(), digest: digest.into() })), model("unpublished.onnx", None)],
    }
}

async fn wait_download(app: &Arc<AppState>, file: &str) -> Value {
    for _ in 0..100 {
        let (_, r) = http(app, "GET", "/v1/admin/models", Some("adm")).await;
        let entry = r["catalog"].as_array().unwrap().iter().find(|m| m["file"] == file).unwrap().clone();
        if entry["download"]["state"] != "running" {
            return entry;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("téléchargement de {file} sans fin");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_admin_api_downloads_a_pinned_model_and_checks_it() {
    let blob = b"modele onnx de test".repeat(1000);
    let (base, digest) = fake_registry(&blob, blob.clone()).await;
    let dir = temp_dir("models");
    let store = ModelStore::new(dir.clone(), test_catalog(&base, &digest), Registry::new(&base, None).unwrap());
    let app = build_state(None, false, Some("adm"), Some(store));

    assert_eq!(http(&app, "POST", "/v1/admin/models/fake.onnx/download", None).await.0, 401);
    assert_eq!(http(&app, "POST", "/v1/admin/models/autre.onnx/download", Some("adm")).await.0, 404);
    let (status, r) = http(&app, "POST", "/v1/admin/models/unpublished.onnx/download", Some("adm")).await;
    assert_eq!((status, r["detail"].as_str()), (409, Some("model_not_published")));

    let (status, _) = http(&app, "POST", "/v1/admin/models/fake.onnx/download", Some("adm")).await;
    assert_eq!(status, 202);
    let entry = wait_download(&app, "fake.onnx").await;
    assert_eq!(entry["download"]["state"], "done", "{entry}");
    assert_eq!(entry["present"], true);
    assert_eq!(entry["version"], "1");
    assert_eq!(std::fs::read(dir.join("fake.onnx")).unwrap(), blob);
    let (status, r) = http(&app, "POST", "/v1/admin/models/fake.onnx/download", Some("adm")).await;
    assert_eq!((status, r["detail"].as_str()), (409, Some("model_present")));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tampered_model_is_refused_and_leaves_nothing() {
    let blob = b"modele onnx de test".repeat(1000);
    let mut tampered = blob.clone();
    tampered[10] ^= 1;
    let (base, digest) = fake_registry(&blob, tampered).await;
    let dir = temp_dir("tampered");
    let store = ModelStore::new(dir.clone(), test_catalog(&base, &digest), Registry::new(&base, None).unwrap());
    let app = build_state(None, false, Some("adm"), Some(store));

    assert_eq!(http(&app, "POST", "/v1/admin/models/fake.onnx/download", Some("adm")).await.0, 202);
    let entry = wait_download(&app, "fake.onnx").await;
    assert_eq!(entry["download"]["state"], "failed", "{entry}");
    assert!(entry["download"]["error"].as_str().unwrap().contains("empreinte"), "{entry}");
    assert_eq!(entry["present"], false);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "fichier partiel laissé");

    // A catalogue pinned to another digest rejects the manifest itself.
    let other = "sha256:".to_owned() + &"0".repeat(64);
    let store = ModelStore::new(dir.clone(), test_catalog(&base, &other), Registry::new(&base, None).unwrap());
    let app = build_state(None, false, Some("adm"), Some(store));
    assert_eq!(http(&app, "POST", "/v1/admin/models/fake.onnx/download", Some("adm")).await.0, 202);
    let entry = wait_download(&app, "fake.onnx").await;
    assert!(entry["download"]["error"].as_str().unwrap().contains("manifeste"), "{entry}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A request with a JSON body and extra headers; returns the status, headers and JSON.
async fn http_full(
    app: &Arc<AppState>,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> (u16, axum::http::HeaderMap, Value) {
    let mut req = axum::http::Request::builder().method(method).uri(path);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let body = body.map_or(Body::empty(), |b| Body::from(b.to_string()));
    let res = router(app.clone()).oneshot(req.body(body).unwrap()).await.unwrap();
    let (status, headers) = (res.status().as_u16(), res.headers().clone());
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, headers, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_admin_api_changes_the_decision_settings_at_run_time() {
    let app = state_with(None, false, Some("adm"));
    let auth = [("authorization", "Bearer adm"), ("content-type", "application/json")];
    let (status, _, _) = http_full(&app, "GET", "/v1/admin/settings", &[], None).await;
    assert_eq!(status, 401);

    let (_, _, r) = http_full(&app, "GET", "/v1/admin/settings", &auth, None).await;
    assert_eq!(r["settings"], r["startup"], "{r}");
    assert_eq!(r["saved"], false);

    let (status, _, r) = http_full(&app, "PATCH", "/v1/admin/settings", &auth,
                                   Some(json!({"threshold": 0.5, "challenge_steps": 2}))).await;
    assert_eq!(status, 200, "{r}");
    assert_eq!((r["settings"]["threshold"].as_f64(), r["settings"]["challenge_steps"].as_u64()), (Some(0.5), Some(2)));
    assert_eq!(r["saved"], true);
    // New sessions and /health see them at once.
    assert_eq!(http(&app, "GET", "/health", None).await.1["suggested_threshold"], 0.5);

    // Validated whole: nothing changes on an invalid value or an unknown field.
    let (status, _, r) = http_full(&app, "PATCH", "/v1/admin/settings", &auth,
                                   Some(json!({"margin": 0.2, "passive_frames": 0}))).await;
    assert_eq!((status, r["detail"].as_str(), r["field"].as_str()), (400, Some("invalid_setting"), Some("passive_frames")));
    let (status, _, r) = http_full(&app, "PATCH", "/v1/admin/settings", &auth, Some(json!({"model": "sface"}))).await;
    assert_eq!((status, r["detail"].as_str()), (400, Some("invalid_settings")));
    let (_, _, r) = http_full(&app, "GET", "/v1/admin/settings", &auth, None).await;
    assert_eq!(r["settings"]["margin"].as_f64(), r["startup"]["margin"].as_f64());

    let (status, _, r) = http_full(&app, "DELETE", "/v1/admin/settings", &auth, None).await;
    assert_eq!(status, 200);
    assert_eq!(r["settings"], r["startup"]);
    assert_eq!(r["saved"], false);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_allowed_origins_get_cors_and_the_websocket() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let app = state_with(None, true, None);
    // CORS preflight: the listed origin is allowed, another one is not.
    let preflight = |origin: &'static str| {
        [("origin", origin), ("access-control-request-method", "PATCH"), ("access-control-request-headers", "authorization")]
    };
    let (_, h, _) = http_full(&app, "OPTIONS", "/v1/admin/settings", &preflight("https://app.example"), None).await;
    assert_eq!(h.get("access-control-allow-origin").map(|v| v.to_str().unwrap()), Some("https://app.example"));
    let (_, h, _) = http_full(&app, "OPTIONS", "/v1/admin/settings", &preflight("https://evil.example"), None).await;
    assert!(h.get("access-control-allow-origin").is_none());
    // The API descriptions are served.
    let (status, h, _) = http_full(&app, "GET", "/openapi.yaml", &[], None).await;
    assert_eq!((status, h["content-type"].to_str().unwrap()), (200, "application/yaml; charset=utf-8"));

    // WebSocket: an unlisted origin is refused; a listed one, the service's own and none are accepted.
    let url = serve(app).await;
    let connect = |origin: Option<String>| {
        let url = url.clone();
        async move {
            let mut req = url.into_client_request().unwrap();
            if let Some(o) = origin {
                req.headers_mut().insert("origin", o.parse().unwrap());
            }
            tokio_tungstenite::connect_async(req).await.map(|_| ()).map_err(|e| e.to_string())
        }
    };
    let err = connect(Some("https://evil.example".into())).await.unwrap_err();
    assert!(err.contains("403"), "{err}");
    connect(Some("https://app.example".into())).await.unwrap();
    let own = format!("http://{}", url.trim_start_matches("ws://").trim_end_matches("/v1/live"));
    connect(Some(own)).await.unwrap();
    connect(None).await.unwrap();
}

#[test]
fn every_route_is_in_the_openapi_description() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let server = std::fs::read_to_string(root.join("src/server.rs")).unwrap();
    let spec = std::fs::read_to_string(root.join("docs/openapi.yaml")).unwrap();
    let routes: Vec<&str> = server
        .split(".route(\"")
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .filter(|r| !r.starts_with("/demo"))
        .collect();
    assert!(routes.len() >= 15, "{routes:?}");
    for r in routes {
        assert!(spec.contains(&format!("\n  {r}:\n")), "{r} missing from docs/openapi.yaml");
    }
}

const TICKET_SECRET: &[u8] = b"test secret shared with ecoPro, 32+ bytes";

/// The first reply to a hello: `ready`, or the refusal.
async fn first_reply(url: &str, hello: Value) -> Value {
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    ws.send(Message::Text(hello.to_string().into())).await.unwrap();
    recv(&mut ws).await
}

#[tokio::test(flavor = "multi_thread")]
async fn tickets_decide_who_is_enrolled_and_bind_the_assertion() {
    // Outside demo, with a shared device token: the ticket replaces it.
    let mut s = base_state(Some("shared"), false, Some("adm"), None);
    s.tickets = Some(Tickets::new(TICKET_SECRET).unwrap());
    let app = Arc::new(s);
    let url = serve(app.clone()).await;
    let (lena, lena_flip) = (png_as_jpeg("lena"), png_as_jpeg("lena_flip"));
    assert_eq!(http(&app, "GET", "/health", None).await.1["tickets"], "required");

    // Without a ticket, nothing opens: neither the device token nor the admin token is enough.
    let r = first_reply(&url, json!({"type": "hello", "site": "s1", "device_token": "shared"})).await;
    assert_eq!(r["detail"], "ticket_required", "{r}");
    let r = first_reply(&url, json!({"type": "hello", "site": "s1", "device_token": "shared", "mode": "enroll",
                                     "name": "Lena", "person_id": "E-7", "admin_token": "adm"})).await;
    assert_eq!(r["detail"], "ticket_required", "{r}");

    // The admin API issues tickets: token required, fields checked.
    let auth = [("authorization", "Bearer adm"), ("content-type", "application/json")];
    let issue = |body: Value| {
        let app = app.clone();
        async move { http_full(&app, "POST", "/v1/admin/tickets", &auth, Some(body)).await }
    };
    let (status, _, _) = http_full(&app, "POST", "/v1/admin/tickets", &[], Some(json!({"mode": "identify", "site": "s1"}))).await;
    assert_eq!(status, 401);
    let (status, _, r) = issue(json!({"mode": "enroll", "site": "s1", "name": "Lena"})).await;
    assert_eq!((status, r["field"].as_str()), (400, Some("person_id")), "{r}");
    let (status, _, r) = issue(json!({"mode": "identify", "site": "s1", "ttl_s": 3600})).await;
    assert_eq!((status, r["field"].as_str()), (400, Some("ttl_s")), "{r}");
    let (status, _, r) = issue(json!({"mode": "enroll", "site": "s1", "person_id": "E-7", "name": "Lena"})).await;
    assert_eq!(status, 201, "{r}");
    let enrol = r["ticket"].as_str().unwrap().to_owned();

    // The page may not change the person, the site or the mode; the ticket is used anyway.
    let r = first_reply(&url, json!({"type": "hello", "ticket": enrol, "person_id": "E-8"})).await;
    assert_eq!(r["detail"], "ticket_mismatch", "{r}");
    let r = first_reply(&url, json!({"type": "hello", "ticket": enrol})).await;
    assert_eq!(r["detail"], "ticket_already_used", "{r}");

    // A valid ticket enrols the person it names, with nothing else in the hello.
    let (_, _, r) = issue(json!({"mode": "enroll", "site": "s1", "person_id": "E-7", "name": "Lena"})).await;
    let enrol = r["ticket"].as_str().unwrap().to_owned();
    let (_, r) = session(&url, json!({"type": "hello", "ticket": enrol, "mode": "enroll"}), head_turn(&lena, &lena_flip)).await;
    assert_eq!((r["status"].as_str(), r["person"]["id"].as_str(), r["person"]["name"].as_str()),
               (Some("enrolled"), Some("E-7"), Some("Lena")), "{r}");
    let r = first_reply(&url, json!({"type": "hello", "ticket": enrol})).await;
    assert_eq!(r["detail"], "ticket_already_used", "{r}");

    // Changed, foreign or expired tickets are refused.
    let tickets = Tickets::new(TICKET_SECRET).unwrap();
    let identify = |jti: &str, exp: u64| Ticket {
        jti: jti.into(), mode: TicketMode::Identify, site: "s1".into(), person_id: None, name: None, exp,
    };
    let now = face_rs::tickets::now();
    let good = tickets.issue(&identify("t-1", now + 120));
    // Same signature, another site.
    let sig = good.rsplit_once('.').unwrap().1;
    let other_site = Ticket { site: "s2".into(), ..identify("t-1", now + 120) };
    let forged = format!("ft1.{}.{sig}", B64URL.encode(serde_json::to_vec(&other_site).unwrap()));
    assert_eq!(first_reply(&url, json!({"type": "hello", "ticket": forged})).await["detail"], "invalid_ticket");
    let foreign = Tickets::new(b"not the secret shared with face-rs!!").unwrap().issue(&identify("t-2", now + 120));
    assert_eq!(first_reply(&url, json!({"type": "hello", "ticket": foreign})).await["detail"], "invalid_ticket");
    let expired = tickets.issue(&identify("t-3", now - 1));
    assert_eq!(first_reply(&url, json!({"type": "hello", "ticket": expired})).await["detail"], "ticket_expired");

    // Identification: the assertion carries the ticket back.
    let (sk, pk) = device_key(9);
    let (_, r) = session_as(&url, json!({"type": "hello", "ticket": good, "site": "s1", "device": "phone-a"}),
                            Some((&sk, &pk, false)), head_turn(&lena, &lena_flip)).await;
    assert_eq!(r["status"], "accepted", "{r}");
    let claims = verify(r["assertion"].as_str().unwrap(), &app.signer.public_key()).unwrap();
    assert_eq!((claims["sub"].as_str(), claims["site"].as_str(), claims["ticket"].as_str()),
               (Some("E-7"), Some("s1"), Some("t-1")), "{claims}");

    let req = axum::http::Request::get("/metrics").header("authorization", "Bearer adm").body(Body::empty()).unwrap();
    let body = router(app.clone()).oneshot(req).await.unwrap().into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8(body.to_vec()).unwrap();
    for kind in ["ticket_missing", "ticket_mismatch", "ticket_replayed", "ticket_bad_signature", "ticket_expired"] {
        assert!(text.contains(&format!(r#"face_security_events_total{{kind="{kind}"}}"#)), "{kind}\n{text}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn tickets_are_optional_in_demo_and_refused_when_not_enabled() {
    let mut s = base_state(None, true, None, None);
    s.tickets = Some(Tickets::new(TICKET_SECRET).unwrap());
    let app = Arc::new(s);
    assert_eq!(http(&app, "GET", "/health", None).await.1["tickets"], "optional");
    let url = serve(app).await;
    let r = first_reply(&url, json!({"type": "hello", "site": "s1"})).await;
    assert_eq!(r["type"], "ready", "{r}");

    // Without a secret, a ticket cannot be checked: refused rather than ignored.
    let app = state(None);
    assert_eq!(http(&app, "GET", "/health", None).await.1["tickets"], "off");
    let url = serve(app).await;
    let r = first_reply(&url, json!({"type": "hello", "site": "s1", "ticket": "ft1.e30.AAAA"})).await;
    assert_eq!(r["detail"], "tickets_not_enabled", "{r}");
    let r = first_reply(&url, json!({"type": "hello"})).await;
    assert_eq!(r["detail"], "site_required", "{r}");
}
