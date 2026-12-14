# face-rs API

Reference of the HTTP and WebSocket API of the `face-rs` service. To run the service and choose its options, see [Configuration](configuration.md); for the choice of model and liveness, ADRs [0001](adr/0001-face-recognition-model.md) and [0002](adr/0002-liveness.md).

Machine-readable descriptions, to generate a client or check an integration: [openapi.yaml](openapi.yaml) (OpenAPI 3.1, HTTP routes) and [asyncapi.yaml](asyncapi.yaml) (AsyncAPI 3.0, the `/v1/live` WebSocket). The service also serves them at `GET /openapi.yaml` and `GET /asyncapi.yaml`. A test checks that every route of the service is in the OpenAPI file.

- [Overview](#overview)
- [Authentication of calls](#authentication-of-calls)
- [HTTP routes](#http-routes)
- [Administration](#administration-v1admin)
- [Browser apps on another origin](#browser-apps-on-another-origin)
- [WebSocket `/v1/live`](#websocket-v1live)
- [Signed assertion](#signed-assertion)
- [Attempt limit](#attempt-limit)
- [Template update](#template-update)
- [Device proof](#device-proof)
- [Device trust](#device-trust)
- [Errors](#errors)

## Overview

| Method | Route | Purpose | Access |
|---|---|---|---|
| GET | `/health` | Status, model, thresholds | open |
| GET | `/v1/keys` | Public key of the assertions | open |
| POST | `/v1/analyze` | Analysis of one image | open (internal network) |
| GET | `/v1/live` | Live identification (WebSocket); enrolment from the camera | a [ticket](tickets.md) if `FACE_UNLOCK_TICKET_SECRET`; otherwise `device_token` if configured, admin token to enrol |
| GET | `/v1/stats` | Detailed monitoring (JSON) | admin token |
| GET | `/metrics` | Prometheus counters | admin token |
| GET | `/v1/admin/sites` | Sites, with their people and devices | admin token |
| GET | `/v1/admin/models` | Active model, thresholds, detector, passive liveness, available models | admin token |
| POST | `/v1/admin/models/{file}/download` | Downloads a published model, at its pinned version | admin token |
| GET | `/v1/admin/people?site=` | People of a site, with their devices | admin token |
| DELETE | `/v1/admin/people?site=` | Clears a whole site | admin token |
| DELETE | `/v1/admin/people/{person_id}?site=` | Deletes a person, their templates and devices | admin token |
| DELETE | `/v1/admin/people/{person_id}/recent?site=` | Clears their recent templates | admin token |
| DELETE | `/v1/admin/people/{person_id}/devices/{key_id}?site=` | Withdraws a device's trust | admin token |
| GET | `/v1/admin/settings` | Decision settings in use and at startup | admin token |
| PATCH | `/v1/admin/settings` | Changes some decision settings, at once | admin token |
| DELETE | `/v1/admin/settings` | Back to the startup settings | admin token |
| POST | `/v1/admin/tickets` | Issues a session ticket | admin token |
| GET | `/openapi.yaml`, `/asyncapi.yaml` | API descriptions | open |
| GET | `/demo/` | Demo app | demo only |

The service listens on `127.0.0.1:8092` by default: it is meant to stay behind the application's server, on the internal network. Responses are JSON (UTF-8), except `/metrics`. Scores are cosine similarities (−1 to 1) or probabilities (0 to 1); coordinates are in pixels of the image sent.

## Authentication of calls

- **Sessions:** with `FACE_UNLOCK_TICKET_SECRET` set, each `/v1/live` session needs a ticket signed by the application's server, used once (optional in demo mode). The ticket says the mode, the site and, to enrol, the person; it replaces the device token and the admin token in the `hello`. See [Session tickets](tickets.md).
- **Devices:** without tickets, if `FACE_UNLOCK_DEVICE_TOKEN` is set, the `hello` message of `/v1/live` must contain it (`device_token`). Otherwise any client can open a session; the service says so at startup.
- **Administration and monitoring:** `/v1/admin/*`, `/v1/stats` and `/metrics` require the header `Authorization: Bearer <FACE_UNLOCK_ADMIN_TOKEN>` (`401 admin_token_required` otherwise). Without `FACE_UNLOCK_ADMIN_TOKEN`, these routes only answer in demo mode (`FACE_UNLOCK_DEMO=1`), without a token; outside demo mode they answer `404`. Without tickets, enrolment from the camera requires the same token in the `hello` (`admin_token`), except in demo mode. The token is shared: the log does not say which administrator acted.
- **Browser origin:** with `FACE_UNLOCK_ALLOWED_ORIGINS` set, a browser opening `/v1/live` from another origin than the service's own and the listed ones gets `403 origin_not_allowed` (see [Browser apps on another origin](#browser-apps-on-another-origin)).
- **Demo:** `FACE_UNLOCK_DEMO=1` opens enrolment from the camera without a token, the choice of liveness mode per session, and administration without a token if `FACE_UNLOCK_ADMIN_TOKEN` is not set. Never in production.

The device ID (`device`) is only **claimed** by the client. To **prove** it, the client sends a public key (`device_key`) and signs a random number with the matching private key (see [Device proof](#device-proof)). Only a proven device can earn the trust that lightens the check (see [Device trust](#device-trust)).

## HTTP routes

### `GET /health`

```bash
curl -s http://127.0.0.1:8092/health
```

```json
{
  "status": "ok",
  "model_id": "edgeface_base:2fe24dc0775e",
  "engine": "tract",
  "suggested_threshold": 0.39,
  "margin": 0.1,
  "license": "CC BY-NC-SA 4.0 (évaluation seulement)",
  "liveness": "challenge",
  "passive_available": true,
  "passive_threshold": 0.9,
  "passive_frames": 3,
  "limits": { "window_s": 900, "max_device_failures": 5, "max_person_failures": 3 },
  "workers": 2,
  "threads_per_worker": 2,
  "gallery_persistent": true, "key_id": "1354b691",
  "tickets": "required"
}
```

| Field | Meaning |
|---|---|
| `model_id` | Recognition model and the hash of its weights. Templates from one model are useless to another. |
| `suggested_threshold` | Similarity threshold to accept a person. |
| `margin` | Minimum lead over the second candidate (1:N identification). |
| `liveness` | The service's liveness mode: `challenge`, `shadow`, `auto`, `passive` or `both`. |
| `passive_available` | MiniFASNet models present. |
| `passive_threshold`, `passive_frames` | Median passive score to reach, and over how many frames. |
| `limits` | Attempt limit (0: no limit). |
| `key_id` | ID of the signing key (`kid` of the assertions). |
| `engine` | Inference engine: `tract` (default, pure Rust) or `onnxruntime` (built with `--features ort`). |
| `gallery_persistent` | `true` if the gallery is stored in a database (`FACE_UNLOCK_DB`), `false` if it is lost on restart. |
| `tickets` | Session tickets: `off` (no `FACE_UNLOCK_TICKET_SECRET`), `optional` (demo) or `required`. |

### `GET /v1/keys`

```json
{ "keys": [{ "kid": "1354b691", "alg": "Ed25519", "public_key": "<32 bytes in base64url>" }] }
```

Without `FACE_UNLOCK_SIGNING_KEY`, the key is drawn at random at startup: assertions issued before a restart no longer verify.

### `POST /v1/analyze`

Analyses one image (JPEG or PNG, raw body, 5 MB at most, 4096 px per side at most): largest face, quality, template and passive score. For tools and tests; authentication goes through `/v1/live`.

```bash
curl -s --data-binary @face.jpg http://127.0.0.1:8092/v1/analyze
```

```json
{
  "model_id": "edgeface_base:2fe24dc0775e",
  "faces_count": 1,
  "face": {
    "box": { "x": 212.4, "y": 98.1, "w": 180.2, "h": 231.7 },
    "landmarks": [[260.1, 190.3], [340.8, 188.9], [301.2, 236.4], [268.5, 280.0], [333.9, 279.1]],
    "score": 0.9312
  },
  "quality": {
    "ok": true, "issues": [], "face_px": 180.2, "det_score": 0.93,
    "sharpness": 412.5, "brightness": 121.3, "yaw": 0.03, "pitch": 0.46, "roll_deg": -1.2
  },
  "embedding": [0.0213, -0.0458, "… 512 values (128 with SFace), unit norm"],
  "liveness": 0.9871,
  "timings_ms": { "detect": 4.1, "align": 0.2, "embed": 9.8, "liveness": 2.1, "total": 16.4 }
}
```

- `landmarks`: the eye on the left of the image, the eye on the right, nose, left and right mouth corners (image as sent, not mirrored).
- `quality.issues`: `too_small`, `low_confidence`, `blurry`, `too_dark`, `too_bright`, `not_frontal`, `tilted`.
- `quality.yaw`: positive when the person turns their head to **their** left; `pitch`: about 0.4 to 0.5 when frontal, lower with the chin up.
- Without a face: `faces_count: 0` and `face`, `quality`, `embedding` set to `null`.
- `liveness` is `null` if the MiniFASNet models are missing.

Errors: `400 invalid_image`, `413` (image too large), `503 busy` (all workers busy: retry), `500 worker_failed`.

### `GET /v1/stats`

Detailed monitoring for a dashboard. Same content as the demo's « Surveillance » tab.

```bash
curl -s -H "Authorization: Bearer $FACE_UNLOCK_ADMIN_TOKEN" http://127.0.0.1:8092/v1/stats
```

```json
{
  "liveness": "shadow",
  "passive_threshold": 0.9,
  "limits": { "window_s": 900, "max_device_failures": 5, "max_person_failures": 3 },
  "sessions": [
    { "mode": "identify", "liveness": "shadow", "outcome": "accepted", "count": 42 },
    { "mode": "identify", "liveness": "shadow", "outcome": "timeout", "count": 3 }
  ],
  "security_events": { "spoof_suspected": 1, "device_locked": 1 },
  "passive_scores": {
    "buckets": [0.1, 0.3, 0.5, 0.7, 0.8, 0.85, 0.9, 0.93, 0.95, 0.97, 0.99, 1.0],
    "front": { "accepted": { "counts": [0, 0, 0, 1, 1, 2, 4, 6, 9, 15, 30, 42], "sum": 39.6, "count": 42 } },
    "turn": {}
  },
  "devices": [
    { "site": "demo", "device": "web-42b01c8a", "sessions": 45, "accepted": 42,
      "spoof_suspected": 0, "passive_median": 0.981, "passive_p10": 0.902 }
  ],
  "blocked": [{ "kind": "device", "site": "demo", "id": "phone-x", "retry_after_s": 612 }]
}
```

| Field | Meaning |
|---|---|
| `sessions` | Finished sessions by mode, liveness mode and outcome (`accepted`, `enrolled`, `interrupted` or a [rejection reason](#rejection-reasons)). |
| `security_events` | `spoof_suspected`, `device_locked`, `person_locked`, `blocked_device_attempt`, `blocked_person_attempt`. |
| `passive_scores` | Median passive score per identification session, frontal (`front`) and during the movement (`turn`), for accepted sessions (`accepted`) and the others (`not_accepted`). **Cumulative** counts per bound of `buckets`, as in Prometheus. |
| `devices` | Per device: sessions, acceptances, suspicious frames, and the median and 10th percentile of the passive score over the last 50 accepted sessions. |
| `blocked` | Current lockouts (`device` or `person`) and seconds left. |

The counters live in memory: they start from zero on restart.

### `GET /metrics`

The same counters in the Prometheus text format (`text/plain; version=0.0.4`), same token as `/v1/stats`:

| Metric | Type | Labels |
|---|---|---|
| `face_sessions_total` | counter | `mode`, `liveness`, `outcome` |
| `face_security_events_total` | counter | `kind` |
| `face_passive_front` | histogram | `session` (`accepted`, `not_accepted`) |
| `face_passive_turn` | histogram | `session` |

## Administration (`/v1/admin/*`)

All these routes require `Authorization: Bearer <FACE_UNLOCK_ADMIN_TOKEN>`; the people routes take the site as a parameter (`?site=…`). Each change is logged as a security event (target `face::security`) and counted in `/v1/stats`. Enrolment goes through the WebSocket (see [`hello`](#hello-client-to-server)).

```bash
curl -H "Authorization: Bearer $FACE_UNLOCK_ADMIN_TOKEN" "http://127.0.0.1:8092/v1/admin/people?site=agence-lausanne"
```

### `GET /v1/admin/sites`

The sites that have at least one person (or device):

```json
{ "sites": [{ "site": "agence-lausanne", "people": 12, "templates": 72, "recent": 9,
              "devices": 14, "trusted_devices": 6 }] }
```

A site does not need to be created: it exists as soon as its first person is enrolled.

### `GET /v1/admin/models`

The engine, the active recognition model (with the applied and default thresholds), the detector, passive liveness, the known recognition models and whether they are in `FACE_UNLOCK_MODELS_DIR`, and the catalog of published models:

```json
{
  "engine": "tract", "workers": 2, "threads_per_worker": 2,
  "active": { "name": "edgeface_base", "file": "edgeface_base.onnx", "model_id": "edgeface_base:2fe24dc0775e",
              "license": "CC BY-NC-SA 4.0 (évaluation seulement)", "threshold": 0.39, "default_threshold": 0.39, "margin": 0.1 },
  "detector": { "file": "face_detection_yunet_2026may.onnx", "present": true, "size_bytes": 229738 },
  "passive_liveness": { "available": true, "threshold": 0.9, "frames": 3,
                        "models": [{ "file": "minifasnet_v2_2.7.onnx", "present": true, "size_bytes": 1957134, "crop_scale": 2.7 }, …] },
  "recognizers": [{ "name": "sface_2021dec", "file": "face_recognition_sface_2021dec.onnx", "license": "Apache-2.0",
                    "default_threshold": 0.52, "present": true, "size_bytes": 38696353, "active": false }, …],
  "catalog": [{ "file": "face_recognition_sface_2021dec.onnx", "role": "recognizer", "license": "Apache-2.0",
                "description": "SFace (OpenCV Zoo) : empreinte de 128 nombres.",
                "package": "ghcr.io/plivox/face-unlock/sface",
                "version": "2026.12.11-2", "digest": "sha256:…", "present": false, "size_bytes": null,
                "download": { "state": "running", "received_bytes": 12582912, "total_bytes": 38696353, "error": null } }, …]
}
```

The model is chosen at startup (`FACE_UNLOCK_RECOGNIZER`): changing it means enrolling everyone again, because templates from two models cannot be compared.

`catalog` lists the models of [models/catalog.json](../models/catalog.json), published as OCI packages (see [Published models](#published-models)): `version` and `digest` are the pinned version (`null` until it is published), `present` says whether the file is in `FACE_UNLOCK_MODELS_DIR`, and `download` gives the state of the last download since startup (`null` if there was none): `running`, `done` or `failed` (with `error`).

### `POST /v1/admin/models/{file}/download`

Downloads a catalog model missing from `FACE_UNLOCK_MODELS_DIR`, at its pinned version, in the background. Answers `202` with the download state, to follow in `GET /v1/admin/models`:

```bash
curl -s -X POST -H "Authorization: Bearer $FACE_UNLOCK_ADMIN_TOKEN" \
  http://127.0.0.1:8092/v1/admin/models/face_recognition_sface_2021dec.onnx/download
```

| Status | `detail` | Case |
|---|---|---|
| 404 | `unknown_model` | file not in the catalog |
| 409 | `model_not_published` | no pinned version yet |
| 409 | `model_present` | the file is already in the folder |
| 409 | `download_running` | this file is already being downloaded |

The model is used at the **next start**: the service does not reload its models while running. Before the first start, `face-rs pull-models` does the same from the command line (see [Models](models.md)).

#### Published models

Each model is an OCI artifact on `ghcr.io/plivox/face-unlock/<package>`, with a short package name such as `yunet` or `edgeface-base` (one package per model, one tag per version, plus `latest`), built by the CI ([.github/workflows/models.yml](../.github/workflows/models.yml)): download of the pinned weights, ONNX export checked against PyTorch, publication with a provenance attestation. The manifest has the artifact type `application/vnd.faceunlock.model.v1` and a single layer `application/vnd.faceunlock.model.onnx`, named after the file; its annotations give the licence, the source of the weights and the SHA-256 checksum.

The service does not follow tags: it asks for the manifest by the digest pinned in the catalog, checks that digest, the artifact type and the layer's name, then the digest and size of the file received. It writes the file next to the target (`.name.onnx.part`) and only renames it if it is exact. Moving to a new version means changing `pin` in the catalog: a reviewed change, not a click.

With `oras`, the same file can be fetched by hand:

```bash
oras pull ghcr.io/plivox/face-unlock/edgeface-base@sha256:… -o models/
```

### `GET /v1/admin/people?site=…`

The site's people, with their proven devices:

```json
{ "site": "agence-lausanne", "people": [{
  "person_id": "E-1042", "name": "Lena", "templates": 6, "recent": 2,
  "devices": [{ "key_id": "k-19ae10e94310", "level": "trusted", "successes": 11, "days": 4,
                "passive_successes": 23, "first_seen": 1797062400, "last_seen": 1797408000 }]
}] }
```

`templates` counts the enrolment templates, `recent` those added after safe identifications (see [Template update](#template-update)). Dates are Unix seconds.

### `DELETE /v1/admin/people/{person_id}?site=…`

Deletes a person: their enrolment and recent templates, and the trust of all their devices. This is the route for the **right to erasure**. Response: `{ "deleted": true, "deleted_devices": 1 }`; `404 unknown_person` if they do not exist.

### `DELETE /v1/admin/people?site=…`

Clears a whole site (people and devices). Response: `{ "deleted_people": 12, "deleted_devices": 9 }`.

### `DELETE /v1/admin/people/{person_id}/recent?site=…`

Clears a person's recent templates; their enrolment templates stay. Response: `{ "removed": 2 }`.

### `DELETE /v1/admin/people/{person_id}/devices/{key_id}?site=…`

Withdraws a device's trust for this person: it goes back to the `new` level. Response: `{ "revoked": true }`.

### `GET /v1/admin/settings`

The decision settings in use (`settings`), the startup values from the environment variables (`startup`), whether they were changed and saved (`saved`), and whether the change survives a restart (`persistent`, `false` with `FACE_UNLOCK_DB=:memory:`):

```json
{
  "settings": { "threshold": 0.45, "margin": 0.1, "liveness": "both", "passive_threshold": 0.9, "passive_frames": 3, "challenge_steps": 1 },
  "startup":  { "threshold": 0.39, "margin": 0.1, "liveness": "challenge", "passive_threshold": 0.9, "passive_frames": 3, "challenge_steps": 1 },
  "saved": true, "persistent": true
}
```

### `PATCH /v1/admin/settings`

Changes the settings given, and only those:

```bash
curl -s -X PATCH -H "Authorization: Bearer $FACE_UNLOCK_ADMIN_TOKEN" -H "Content-Type: application/json" \
  -d '{"threshold": 0.45, "liveness": "both"}' http://127.0.0.1:8092/v1/admin/settings
```

| Setting | Range | Environment variable at startup |
|---|---|---|
| `threshold` | 0 to 1 | `FACE_UNLOCK_THRESHOLD` (default: the model's) |
| `margin` | 0 to 1 | `FACE_UNLOCK_MARGIN` |
| `liveness` | `challenge`, `shadow`, `auto`, `passive`, `both` | `FACE_UNLOCK_LIVENESS` |
| `passive_threshold` | 0 to 1 | `FACE_UNLOCK_PASSIVE_THRESHOLD` |
| `passive_frames` | 1 to 10 | `FACE_UNLOCK_PASSIVE_FRAMES` |
| `challenge_steps` | 1 or 2 | `FACE_UNLOCK_CHALLENGE_STEPS` |

The change is checked whole before any of it applies. New sessions use it at once; a session in progress keeps the settings it started with. It is saved in the gallery database (`FACE_UNLOCK_DB`) and applied again at the next start, over the environment variables; each change is logged as a security event. Answers the same report as `GET`, or:

| Status | `detail` | Case |
|---|---|---|
| 400 | `invalid_settings` | unreadable body or unknown field |
| 400 | `invalid_setting` (+ `field`) | a value out of its range |
| 409 | `passive_liveness_unavailable` | a passive mode without the MiniFASNet models |

The recognition model is not a setting: templates from two models cannot be compared, so changing it means enrolling everyone again. It stays a startup choice (`FACE_UNLOCK_RECOGNIZER`).

### `DELETE /v1/admin/settings`

Forgets the saved settings and goes back to the startup values. Answers the same report as `GET`.

### `POST /v1/admin/tickets`

Issues a [session ticket](tickets.md), for an application server that would rather ask face-rs than sign tickets itself.

```json
{ "mode": "enroll", "site": "agence-lausanne", "person_id": "E-1042", "name": "Ada", "ttl_s": 120 }
```

`person_id` and `name` are required to enrol and not allowed to identify; `ttl_s` is optional (default 120 s, at most 600). The answer, `201`:

```json
{ "ticket": "ft1.…", "jti": "9c4e1f0b7a2d6e8f3b5c1a9d0e7f2b4c", "exp": 1797062520 }
```

| Status | `detail` | Cause |
|---|---|---|
| 400 | `invalid_ticket_request` | unreadable body or unknown field |
| 400 | `invalid_ticket_request` (+ `field`) | a wrong field: `site`, `person_id`, `name`, `ttl_s` |
| 409 | `tickets_not_enabled` | `FACE_UNLOCK_TICKET_SECRET` is not set |

## Browser apps on another origin

The demo app is served by the service itself. A web app hosted elsewhere (`https://app.example.com`) that calls the service from the browser needs its origin in `FACE_UNLOCK_ALLOWED_ORIGINS` (comma separated, exact origins):

- **HTTP routes:** the service answers CORS requests from those origins (methods `GET`, `POST`, `PATCH`, `DELETE`; headers `Authorization`, `Content-Type`). Without the variable, it sends no CORS headers, and only same-origin pages or servers can call it.
- **`/v1/live`:** a browser always sends `Origin` when opening a WebSocket, and CORS does not apply to it. With the variable set, the service accepts only its own origin and the listed ones (`403 origin_not_allowed` otherwise, logged as a security event). Clients without `Origin` (a server, a mobile app) are not concerned. Without the variable, any origin may connect: the session itself is protected by the tokens in the `hello`, not by cookies.

The admin token in a browser is visible to whoever uses that browser: for an app used by employees, call `/v1/admin/*` from your own server rather than from the page.

## WebSocket `/v1/live`

One connection is one identification session (or one enrolment). The client sends the front camera's frames; the server guides the person and returns a result.

```text
client                                   server
  │── hello (JSON text) ───────────────────▶│
  │◀──────────────── device_challenge ──────│  if hello.device_key
  │── device_proof ────────────────────────▶│
  │◀────────────────────────── ready ───────│
  │── JPEG frame (binary) ─────────────────▶│
  │◀────────────────────────── frame ───────│  one reply per frame
  │── JPEG frame ──────────────────────────▶│
  │◀──────────── challenge / pose_done … ───│  events, after the frame
  │◀────────────────────────── frame ───────│
  │                  …                      │
  │◀────────────────────────── result ──────│  then the server closes
```

**Frame rate:** only send the next frame after the `frame` reply to the previous one. The rate thus adapts to the server's load. The demo sends at most 15 frames per second, as 640 px wide JPEG at quality 0.8; 2 MB at most per frame.

**Time limits:** the `hello` must arrive within 5 s. The session ends with `timeout` after `timeout_s` (30 s for identification, 50 s for enrolment); the server closes a silent connection after `timeout_s + 5` s.

### `hello` (client to server)

With a [ticket](tickets.md), the ticket says the mode, the site and the person; the rest is optional:

```json
{
  "type": "hello",
  "ticket": "ft1.eyJqdGkiOi….Zk3q…",
  "device": "phone-7f3a",
  "lang": "en"
}
```

Without tickets:

```json
{
  "type": "hello",
  "site": "agence-lausanne",
  "device": "phone-7f3a",
  "device_token": "…",
  "mode": "identify"
}
```

| Field | Required | Meaning |
|---|---|---|
| `type` | yes | `"hello"` |
| `ticket` | if tickets are required | [Session ticket](tickets.md) signed by the application's server. With it, `site`, `mode`, `name` and `person_id` come from the ticket: the `hello` may repeat them, not change them. |
| `site` | without a ticket | Gallery to search (1:N identification per site). |
| `device` | no | Device ID, for the attempt limit and monitoring (`unknown` by default). |
| `device_token` | if `FACE_UNLOCK_DEVICE_TOKEN`, without a ticket | Shared device token. |
| `device_key` | no | The device's ECDSA P-256 public key (`raw` format, 65 bytes, base64url): see [Device proof](#device-proof). |
| `mode` | no | `identify` (default) or `enroll` (demo, or with `admin_token`). |
| `name` | with `enroll` | First name of the person to enrol. |
| `person_id` | no, with `enroll` | The person's ID in the caller's system (employee number…), 1 to 64 characters among `A-Z a-z 0-9 . _ -`. The assertion carries it in `sub`. Same ID: the person is completed and their first name updated. Without it, the person is found by first name or gets `pNNN`. |
| `admin_token` | for `enroll` outside demo, without tickets | `FACE_UNLOCK_ADMIN_TOKEN`. Prefer tickets: this token opens the whole admin API. |
| `liveness` | no | Demo only: liveness mode of this session. |
| `lang` | no | Language of `hint`, of the challenge `text` and of the result `text`: `fr` (default) or `en`. |

### `ready` (server to client)

```json
{
  "type": "ready", "session_id": "9f2c41d07ab3e815", "mode": "identify", "site": "agence-lausanne",
  "model_id": "edgeface_base:2fe24dc0775e", "threshold": 0.39, "timeout_s": 30,
  "challenge_steps": 1, "liveness": "challenge", "passive_threshold": 0.9, "passive_frames": 3,
  "targets": { "yaw": 0.25, "pitch_up": 0.04, "pitch_down": 0.06 },
  "device": { "key_id": "k-19ae10e94310", "passive_first": true, "spot_check": false }
}
```

`device`: the proven key (`null` without proof), whether this device gets the passive score first (trusted device of at least one person), and whether a spot check asks for the movement again.

`targets` gives the requested movements, as an offset from the reference pose: yaw to turn the head (0.18 for enrolment), pitch to raise or lower the chin. The demo uses them to draw the ring around the face.

If the device is locked, the server answers directly with a `too_many_attempts` `result` instead of `ready`.

### `frame` (server to client)

The reply to each frame:

```json
{
  "type": "frame",
  "phase": "challenge",
  "faces": 1,
  "face": { "box": { "x": 212, "y": 98, "w": 180, "h": 231 }, "landmarks": [[260, 190], "…"] },
  "yaw": 0.21, "pitch": 0.45,
  "liveness": 0.973,
  "quality": { "ok": true, "issues": [] },
  "hint": "Tournez la tête vers la gauche",
  "progress": { "captures": 2, "needed": 2, "step": 0, "steps": 1, "dir": "left", "armed": true,
                "hold": 0.4, "turn": 0.21, "passive_min": 0.95, "passive_median": 0.97 },
  "ms": 17.2
}
```

| Field | Meaning |
|---|---|
| `phase` | `framing`, `before` (frontal captures), `challenge` (head movement), `after` (confirmation capture), `poses` (enrolment circle), `done`. |
| `faces`, `face` | Faces seen; box and 5 landmarks of the largest. |
| `yaw`, `pitch` | Head orientation (see `/v1/analyze`). |
| `liveness` | Passive score of this frame, if it was computed. |
| `hint` | Instruction to display, in the `lang` of the `hello` (French by default). |
| `progress.captures` / `needed` | Frontal captures collected / needed. |
| `progress.step`, `steps`, `dir` | Current movement (from 0), number of movements, direction (`left`, `right`: **their** left, **their** right). |
| `progress.armed` | `false` between two movements: the head must come back to the centre. |
| `progress.hold` | Share of the pose held (0 to 1). |
| `progress.reach` | Enrolment: share of the requested movement already done for the current position (0 to 1). |
| `progress.turn`, `tilt` | Rotation relative to the reference pose (yaw, pitch). |
| `progress.poses` | Enrolment: `[{ "pose": "left", "status": "done" }, …]`, statuses `pending`, `done`, `skipped` (a template taken or not for each position). |
| `progress.coverage` | Enrolment, in the circle: 12 booleans, one per filled sector. The first is on the right of the screen, then clockwise (mirrored video: the person's left is on the left). |
| `progress.passive_min`, `passive_median`, `passive_turn` | Passive score: minimum and median of the frontal frames, median during the movement. |
| `ms` | Analysis time on the server. |

Two forms without analysis: `{ "type": "frame", "busy": true }` (server busy, send a frame again) and `{ "type": "frame", "error": "invalid_image" }`.

### Events (server to client)

Sent right after the `frame` that triggers them:

| Message | Meaning |
|---|---|
| `{ "type": "challenge", "step": 0, "dir": "left", "text": "Tournez la tête vers la gauche" }` | A movement starts. |
| `{ "type": "step_done", "step": 0 }` | Movement done. |
| `{ "type": "pose_done", "pose": "up" }` / `pose_skipped` | Enrolment: a template was taken for this position while turning the head, or (at the end of the circle) none was. |

### `result` (server to client), then close

**Accepted:**

```json
{
  "type": "result", "status": "accepted",
  "person": { "id": "p001", "name": "Lena" },
  "score": 0.71, "second_score": 0.18, "before_score": 0.70, "after_score": 0.69,
  "assertion": "face1.eyJpc3MiOi….MEUCIQ…",
  "template_update": { "status": "added", "recent": 1, "replaced": false, "anchor": 0.68 }
}
```

`score` is the best similarity, `second_score` that of the second candidate (or `null`), `before_score` and `after_score` the similarities before and after the movement. The client passes `assertion` to the application's server, which verifies it: see [Signed assertion](#signed-assertion).

From a proven device, the result also says where its trust stands:

```json
"trust": { "key_id": "k-19ae10e94310", "before": "known", "level": "trusted",
           "successes": 10, "days": 3, "needed_successes": 10, "needed_days": 3 },
"passive_first": false, "spot_check": false
```

`template_update` says whether a recent template was added to the person (`added`, with the number of recent templates, `replaced` if the oldest left, and `anchor`, the similarity to the closest enrolment template), or why not: `{ "status": "skipped", "reason": "too_soon" }`, with `no_head_turn`, `low_score`, `small_margin`, `too_soon`, `far_from_anchors`, `disabled` or `unknown_person`. The client has nothing to do with it; the demo shows it.

**Rejected:**

```json
{ "type": "result", "status": "rejected", "reason": "not_recognized", "text": "Visage non reconnu. Utilisez votre code PIN." }
```

With `too_many_attempts`, the `retry_after_s` field gives the remaining delay.

**Enrolled:**

```json
{ "type": "result", "status": "enrolled", "person": { "id": "p002", "name": "Marc" }, "templates": 7, "poses": ["left", "right", "down"] }
```

### Rejection reasons

| `reason` | When |
|---|---|
| `timeout` | Time is up (session or movement). |
| `liveness_failed` | Head movement not recognised. |
| `inconsistent` | The face changed during the session (another person, a swapped photo). During enrolment, a position that looks slightly less like the frontal view is not kept (then skipped); only a clearly different face stops everything. |
| `not_recognized` | Best similarity below the threshold. |
| `ambiguous` | Two people too close (lead below `margin`). |
| `empty_gallery` | Nobody is enrolled on this site. |
| `poses_incomplete` | Enrolment: fewer than 2 of 4 positions with a template at the end of the circle. |
| `spoof_suspected` | The passive score sees a photo or a screen (`auto`, `passive`, `both` modes). |
| `too_many_attempts` | Too many recent failures for this device or this person. |

`text` is a sentence ready to display, in the `lang` of the `hello` (French by default), pointing to the PIN code when useful.

### Liveness modes

| Mode | Head movement | Passive score |
|---|---|---|
| `challenge` | always | not computed |
| `shadow` | always | measured and recorded, does not decide |
| `auto` | only if the passive score is doubtful | decides if it is good |
| `passive` | never | decides alone |
| `both` | always | must pass too, frontal and during the movement |

The passive score decides on the **median** of `passive_frames` frontal frames (and of all the movement frames in `both`), not on a single frame.

## Signed assertion

Format: `face1.<payload>.<signature>`, in base64url without padding. The Ed25519 signature covers the string `face1.<payload>`.

```json
{
  "iss": "face-rs", "aud": "kiosk", "kid": "1354b691",
  "sub": "p001", "site": "agence-lausanne", "device": "phone-7f3a",
  "sid": "9f2c41d07ab3e815", "jti": "4b1f0c9e2d7a5e3c8f6a1b2d",
  "score": 0.71, "model_id": "edgeface_base:2fe24dc0775e",
  "liveness": "head_turn", "device_key": "k-19ae10e94310", "trust": "known",
  "iat": 1797062400, "exp": 1797062460,
  "ticket": "9c4e1f0b7a2d6e8f3b5c1a9d0e7f2b4c"
}
```

`ticket` is only there when the session was opened with a [ticket](tickets.md): it is the ticket's `jti`.

`liveness` says how liveness was checked: `head_turn` (head movement) or `passive` (passive score alone, trusted device). `device_key` is the proven key (or `null`), `trust` its level for this person. **For a sensitive action, the application can require `liveness = head_turn`.**

The application's server must:

1. split the three parts and check the `face1` prefix;
2. verify the signature with the key from `GET /v1/keys` whose `kid` matches;
3. check `exp` (60 s after `iat`), `aud`, `site` and `device`;
4. accept each `jti` only once;
5. with tickets, check that `ticket` is the `jti` it issued for this login attempt;
6. only then open the session of `sub`.

Example in Node.js, without dependencies (`node:crypto`); the full version, with the checks, is in [Verifying assertions](assertions.md):

```js
import { createPublicKey, verify } from "node:crypto"

const [prefix, payload, signature] = assertion.split(".")
const key = createPublicKey({ key: { kty: "OKP", crv: "Ed25519", x: publicKey }, format: "jwk" })
const valid = prefix === "face1" &&
  verify(null, Buffer.from(`${prefix}.${payload}`), key, Buffer.from(signature, "base64url"))
const claims = valid ? JSON.parse(Buffer.from(payload, "base64url").toString("utf8")) : null
// then: exp > now, aud === "kiosk", expected site and device, jti never seen
```

## Attempt limit

Failed identifications are counted over a sliding window (`FACE_UNLOCK_LIMIT_WINDOW_S`, 15 min by default):

- **per device** (`FACE_UNLOCK_LIMIT_DEVICE`, 5): the device gets `too_many_attempts` right at the `hello`;
- **per targeted person** (`FACE_UNLOCK_LIMIT_PERSON`, 3): the person recognised before the decision; the session stops as soon as they are recognised, from any device.

Failures are: every rejection except `empty_gallery` and `too_many_attempts`, and a session cut after the captures started. A success clears the counter of the device and that of the recognised person. The counters are up to date before the client receives the result.

## Template update

After a **safe** identification, the session's template (the mean of the frontal captures) is added to the person's **recent** templates. The enrolment templates remain **anchors** and are never replaced automatically. Identification compares against both.

Conditions, all required:

- a successful head movement in the session (not in `auto` without a gesture, nor in `passive`);
- a score of at least the threshold + 0.2, and a lead of at least twice `FACE_UNLOCK_MARGIN` over the second candidate;
- a similarity of at least the threshold + 0.2 to **an anchor**: a recent template is not enough, so a profile cannot drift step by step towards another face;
- at least `FACE_UNLOCK_UPDATE_INTERVAL_S` (10 min) since the last addition for this person.

At most `FACE_UNLOCK_UPDATE_RECENT` (4) recent templates per person: the oldest leaves when a new one comes in. `FACE_UNLOCK_UPDATE_RECENT=0` disables the update. Each addition is logged as a security event and counted (`template_added`).

## Device proof

The browser creates a **non-extractable ECDSA P-256** key once with WebCrypto (`generateKey(…, false, ["sign", "verify"])`) and keeps it in IndexedDB: the script can use it to sign, but nobody can read it. WebCrypto only exists on a secure page (HTTPS or `localhost`).

1. `hello` contains `device_key`: the public key (`exportKey("raw")`, base64url).
2. The server answers `{ "type": "device_challenge", "nonce": "…" }`.
3. The client signs `face1-device|<site>|<nonce>` (ECDSA, SHA-256; 64-byte IEEE P1363 signature, base64url) and sends `{ "type": "device_proof", "signature": "…" }` within 5 s.
4. The server verifies the signature: the device is then named by its key ID, `k-` + 12 hex characters of its SHA-256 hash (attempt limit, monitoring, trust). A wrong or missing proof closes the session (`invalid_device_proof`).

Copying a device's ID or public key is useless without its private key, and a signature is only valid for its own random number.

## Device trust

One entry per person + proven device pair, stored with the gallery. Only successful identifications **with a head movement** raise the level:

| Level | When | Check |
|---|---|---|
| `new` | device never seen for this person, or trust withdrawn | head movement |
| `known` | at least 3 successes | head movement |
| `trusted` | at least `FACE_UNLOCK_TRUST_SUCCESSES` (10) successes, on at least `FACE_UNLOCK_TRUST_DAYS` (3) different days | **passive score first**: no gesture if the median of 3 frames is clear, head movement otherwise |

- Only in `challenge` mode (the service's mode): in `shadow` (pilot) and `both`, trust changes nothing.
- **Spot check:** about one trusted session in `1 / FACE_UNLOCK_TRUST_SPOT_CHECK` (one in five) still asks for the movement.
- **Trust withdrawn** (back to `new`): on the first failure targeting the person from this device, on a suspicious frame on the device (for all people), on the person's lockout (on all their devices), after `FACE_UNLOCK_TRUST_EXPIRY_DAYS` (30) days without use, or by an administrator.
- Each move to `trusted` and each withdrawal is logged as a security event (`device_trusted`, `trust_revoked`).
- `FACE_UNLOCK_TRUST=0` disables the lighter check; the device proof remains.

## Errors

**HTTP:** body `{ "detail": "<code>" }`.

| Status | `detail` |
|---|---|
| 400 | `invalid_image`, `invalid_settings`, `invalid_setting` (+ `field`), `invalid_ticket_request` (+ `field`) |
| 401 | `admin_token_required` |
| 403 | `origin_not_allowed` (`/v1/live` from an origin not allowed) |
| 404 | `not_found` (administration closed), `unknown_person`, `unknown_model` |
| 409 | `model_not_published`, `model_present`, `download_running`, `passive_liveness_unavailable`, `tickets_not_enabled` |
| 503 | `busy` |
| 500 | `worker_failed`, `settings_not_saved` |

**WebSocket:** before `ready`, the server may answer `{ "type": "error", "detail": "<code>" }` and close:

| `detail` | Cause |
|---|---|
| `hello_expected` | First message other than a `hello`. |
| `ticket_required` | Tickets are required and the `hello` has none. |
| `invalid_ticket` | Not a ticket, a wrong signature or field, or `exp` more than 10 minutes ahead. |
| `ticket_expired` | The ticket's `exp` is past. |
| `ticket_already_used` | The ticket was already used. |
| `ticket_mismatch` | `mode`, `site`, `name` or `person_id` differs from the ticket's. |
| `tickets_not_enabled` | A ticket without `FACE_UNLOCK_TICKET_SECRET`. |
| `site_required` | No `site`, and no ticket. |
| `invalid_device_token` | `device_token` missing or wrong (sessions without a ticket). |
| `invalid_device_proof` | `device_key` given, but the signature is missing, wrong or late. |
| `enroll_not_allowed` | `enroll` without a ticket, outside demo and without a valid `admin_token`, or without `name`. |
| `invalid_person_id` | `person_id` empty, too long or with other characters. |
| `unknown_mode` | Unknown `mode`. |
| `liveness_override_not_allowed` | `liveness` outside demo. |
| `unknown_liveness_mode` | Unknown `liveness`. |
| `passive_liveness_unavailable` | Passive mode requested without the MiniFASNet models. |

An unreadable `hello`, or none after 5 s, closes the connection without a message.
