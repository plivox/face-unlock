# Face Unlock: live face authentication in Rust

A prototype Rust service that recognises a face from the **camera stream** of a person's phone (or a shared tablet). It frames the face, checks that it is a real head (turn your head on request, optionally a passive liveness score), compares it with the people enrolled on the site, and returns a **signed assertion** (Ed25519) for the calling application.

- Detection with YuNet, recognition with SFace or EdgeFace, passive liveness with MiniFASNet, all ONNX models run on the CPU with [tract](https://github.com/sonos/tract) (pure Rust; ONNX Runtime optional).
- Live sessions over a WebSocket, a gallery stored in [redb](https://github.com/cberner/redb), device proof and per-device trust, an admin API.
- A demo web app (React, shadcn/ui) with enrolment, identification, administration and monitoring.
- Models published as OCI artifacts on ghcr.io, downloaded with `face-rs pull-models` or from the admin tab.

![The demo app: live camera stage, liveness choices and technical details](docs/images/demo.png)

> EdgeFace is licensed CC BY-NC-SA 4.0: evaluation only, see [ADR 0001](docs/adr/0001-face-recognition-model.md). The service works the same with SFace (Apache-2.0), the default model.

## Quick start

You need a recent stable [Rust](https://rustup.rs) toolchain and [bun](https://bun.sh) (for the demo app).

**1. Build** the service and the demo app:

```bash
cargo build --release
(cd web && bun install --frozen-lockfile && bun run build)
```

**2. Download the models.** The ONNX files are not in git. This fetches the detector, the recognizer and the passive liveness models (about 43 MB with SFace) from ghcr.io, and checks each one against the digest pinned in [models/catalog.json](models/catalog.json):

```bash
target/release/face-rs pull-models
```

**3. Start** in demo mode:

```bash
FACE_UNLOCK_DEMO=1 target/release/face-rs
```

Then open <http://127.0.0.1:8092/demo/> in Safari or Chrome and allow the camera:

- **Enrol** (« S'enrôler »): type a first name, look at the screen, then slowly turn your head in every direction until the circle is full.
- **Identify** (« S'identifier »): look at the screen, then turn your head to the side you are asked.

**To try EdgeFace** (more accurate, non-commercial licence), set the recognizer for both commands:

```bash
export FACE_UNLOCK_RECOGNIZER=edgeface_base
target/release/face-rs pull-models
FACE_UNLOCK_DEMO=1 target/release/face-rs
```

All options are in [Configuration](docs/configuration.md).

## Docker

A distroless image (linux/amd64 and linux/arm64, non-root, no shell) is published on `ghcr.io/plivox/face-unlock`:

```bash
docker run -p 8092:8092 -e FACE_UNLOCK_DEMO=1 -v face-models:/models -v face-data:/data ghcr.io/plivox/face-unlock
```

On first start the service downloads the models it needs into the `face-models` volume; the gallery lives in `face-data`. To build it yourself: `docker build -t face-unlock .`.

## Prebuilt binaries

Each [release](https://github.com/plivox/face-unlock/releases) has an archive per platform (Linux x86_64 and arm64, macOS Apple Silicon and Intel, Windows x86_64) with the binary and the demo app, and a `SHA256SUMS` file. From the unpacked folder:

```bash
./face-rs pull-models
FACE_UNLOCK_DEMO=1 ./face-rs
```

## Documentation

| Page | What it covers |
|---|---|
| [Configuration](docs/configuration.md) | running the service, inference engines, environment variables |
| [How it works](docs/how-it-works.md) | identification, enrolment in a circle, liveness modes, rate limiting, device trust, template update |
| [Verifying assertions](docs/assertions.md) | the assertion format and how to check it (Node.js example) |
| [Session tickets](docs/tickets.md) | letting your server allow each session, without a secret in the browser (Node.js example) |
| [Models](docs/models.md) | published model packages, the catalog, downloading, licences |
| [API reference](docs/api.md) | every route and WebSocket message, with [OpenAPI](docs/openapi.yaml) and [AsyncAPI](docs/asyncapi.yaml) descriptions |
| [Development](docs/development.md) | tests, timings, pitfalls |
| [Production](docs/production.md) | what changes before going to production |
| [ADRs](docs/adr/) | model choice, liveness, model distribution |

## License

The code is under the [MIT License](LICENSE). The models have their own licences, which the MIT License does not change: see [Models](docs/models.md#licences).

## Authors

- Vincent Lauria ([plivox](https://github.com/plivox))
