# Configuration

## Running

```bash
(cd web && bun install --frozen-lockfile && bun run build)   # demo app, in web/dist
cargo build --release
target/release/face-rs pull-models                            # ONNX files, see models.md
FACE_UNLOCK_DEMO=1 FACE_UNLOCK_RECOGNIZER=edgeface_base target/release/face-rs
```

Open <http://127.0.0.1:8092/demo/>. The **Administration** tab lists the sites, enrols a person on the chosen site (first name and, if needed, their ID in your application), manages their templates and devices, and describes and downloads the models. The **Monitoring** tab shows the counters of `/v1/stats`: outcomes, suspicious frames, lockouts, passive score per device. **Technical details** show the yaw, the passive score and the signed assertion live.

## Changing the decision settings while running

The threshold, the margin, the liveness mode, the passive threshold and frames, and the number of head turns can change without a restart: in the **Administration** tab (Settings), or with `PATCH /v1/admin/settings` ([API reference](api.md#patch-v1adminsettings)). The variables above give the startup values; changed settings are saved in the gallery database and applied again over them at the next start, until « Startup values » (`DELETE /v1/admin/settings`). The recognition model stays a startup choice.

## In a container

The [Dockerfile](../Dockerfile) builds a distroless image (Debian 12 runtime with glibc, non-root user, no shell). It sets `FACE_UNLOCK_ADDR=0.0.0.0:8092`, `FACE_UNLOCK_MODELS_DIR=/models`, `FACE_UNLOCK_DB=/data/gallery.redb`, `FACE_UNLOCK_WEB_DIR=/app/web` and `FACE_UNLOCK_PULL_MODELS=1`, and declares `/models` and `/data` as volumes:

```bash
docker run -p 8092:8092 -e FACE_UNLOCK_DEMO=1 -v face-models:/models -v face-data:/data ghcr.io/plivox/face-unlock
```

The CI ([.github/workflows/image.yml](../.github/workflows/image.yml)) builds it on native amd64 and arm64 runners and publishes `main` for the main branch, and `1.2.3`, `1.2` and `latest` for a `v1.2.3` tag, with a provenance attestation. Releases ([.github/workflows/release.yml](../.github/workflows/release.yml)) attach a binary archive per OS to the same tag.

## Inference engines

The service is Rust end to end: the ONNX models run with **tract** (Sonos) and the gallery is stored in a **redb** database, both pure Rust. Nothing is downloaded at build time or installed next to the binary. To compare with **ONNX Runtime** on another machine:

```bash
cargo build --release --no-default-features --features ort
```

With this option, `ort` downloads ONNX Runtime (about 30 MB) on the first build. Both engines give the same results (reference test); `/health` and the startup log say which one runs (`engine`).

## Environment variables

| Variable | Default | Purpose |
|---|---|---|
| `FACE_UNLOCK_ADDR` | `127.0.0.1:8092` | listen address, internal network only |
| `FACE_UNLOCK_MODELS_DIR` | `models` | folder of the ONNX models |
| `FACE_UNLOCK_MODELS_REGISTRY` | `ghcr.io` | registry of the published models (a mirror: its host or origin) |
| `FACE_UNLOCK_REGISTRY_TOKEN` | none | registry read token, only for private packages |
| `FACE_UNLOCK_PULL_MODELS` | off (`1` in the image) | `1`: download the missing models (like `pull-models`) before starting |
| `FACE_UNLOCK_RECOGNIZER` | `sface_2021dec` | or `edgeface_base`, `edgeface_xs_gamma_06`, `adaface_ir101_webface4m` |
| `FACE_UNLOCK_WORKERS` | `2` | inference workers (each with its own sessions) |
| `FACE_UNLOCK_THREADS` | `2` | compute threads per worker, ONNX Runtime only; tract uses one core per frame, parallelism comes from `FACE_UNLOCK_WORKERS` |
| `FACE_UNLOCK_THRESHOLD` | per model | SFace 0.52, EdgeFace Base 0.39 (measured on LFW, to recalibrate) |
| `FACE_UNLOCK_MARGIN` | `0.10` | minimum lead over the second candidate |
| `FACE_UNLOCK_CHALLENGE_STEPS` | `1` | head movements in the challenge (1 or 2) |
| `FACE_UNLOCK_LIVENESS` | `challenge` | `shadow`, `auto`, `passive` or `both`: passive liveness with MiniFASNet, see [How it works](how-it-works.md#passive-liveness) |
| `FACE_UNLOCK_PASSIVE_THRESHOLD` | `0.90` | median passive score to reach |
| `FACE_UNLOCK_PASSIVE_FRAMES` | `3` | frontal frames whose median decides (`auto`, `passive`) |
| `FACE_UNLOCK_LIMIT_WINDOW_S` | `900` | window of the attempt limit (15 min) |
| `FACE_UNLOCK_LIMIT_DEVICE` | `5` | failures allowed per device in the window (`0`: no limit) |
| `FACE_UNLOCK_LIMIT_PERSON` | `3` | failures allowed per targeted person in the window (`0`: no limit) |
| `FACE_UNLOCK_DB` | `data/gallery.redb` | redb gallery database (opened by one service at a time): people, enrolment templates and recent templates, written on every change and read at startup. Empty or `:memory:`: in memory, lost on restart. A database built with another model is refused at startup |
| `FACE_UNLOCK_UPDATE_RECENT` | `4` | recent templates added per person after safe identifications (`0`: no update) |
| `FACE_UNLOCK_UPDATE_INTERVAL_S` | `600` | minimum delay between two additions for the same person |
| `FACE_UNLOCK_TRUST` | `1` | a proven, trusted device goes through the passive score first; `0`: always the service's liveness mode |
| `FACE_UNLOCK_TRUST_SUCCESSES`, `FACE_UNLOCK_TRUST_DAYS` | `10`, `3` | successes with a head turn, over how many different days, for a device to become trusted |
| `FACE_UNLOCK_TRUST_SPOT_CHECK` | `0.2` | share of trusted sessions that still ask for the head turn |
| `FACE_UNLOCK_TRUST_EXPIRY_DAYS` | `30` | days without use before a device starts from zero |
| `FACE_UNLOCK_ADMIN_TOKEN` | none | token (`Authorization: Bearer …`) for `/v1/admin/*`, `/metrics` and `/v1/stats`; without it, these routes are only served in demo mode |
| `FACE_UNLOCK_ALLOWED_ORIGINS` | none | browser origins allowed to call the API (CORS) and to open `/v1/live`, comma separated (`https://app.example.com`); see [the API reference](api.md#browser-apps-on-another-origin) |
| `FACE_UNLOCK_TICKET_SECRET` | none | secret shared with the application's server, at least 32 bytes: every `/v1/live` session then needs a [ticket](tickets.md) it signed (optional in demo mode) |
| `FACE_UNLOCK_DEVICE_TOKEN` | none | if set, required in the `hello` of sessions without a ticket |
| `FACE_UNLOCK_SIGNING_KEY` | random | Ed25519 key (32 bytes, base64url) for the assertions |
| `FACE_UNLOCK_DEMO` | off | `1`: the `/demo/` app and enrolment from the camera |
| `FACE_UNLOCK_WEB_DIR` | `web/dist` | built demo app |

> To try device trust without waiting three days, run the demo with `FACE_UNLOCK_TRUST_SUCCESSES=3 FACE_UNLOCK_TRUST_DAYS=1`.

> In demo mode, each browser draws its own device ID (`web-…`) and device key, kept in the browser. After 5 failures (for example while testing photos) it is locked for 15 minutes: the « Nouvel appareil » button in Technical details simulates another phone, with a new key. The per-person lockout still applies. To test attacks in a row, run the service with `FACE_UNLOCK_LIMIT_DEVICE=0 FACE_UNLOCK_LIMIT_PERSON=0`.
