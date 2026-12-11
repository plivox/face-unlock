# Development

The commands run from the repository root. For the web app, see [web/README.md](../web/README.md).

## Tests

```bash
cargo test --release
```

The tests need the ONNX files in `models/` (`target/release/face-rs pull-models --all`).

- **Reference** ([tests/reference.rs](../tests/reference.rs)): on 7 images and two models (SFace, EdgeFace Base), Rust finds the landmarks, quality and template computed by the earlier Python prototype (cosine ≥ 0.999999), including a 1280×720 capture shrunk before detection. Those results are frozen in `tests/data/golden.json`: the Python prototype is gone, but the test keeps the pipeline aligned with them.
- **State machine** (`src/live.rs`): acceptance; a face that changes during the challenge; an unknown face; an ambiguous candidate; a still photo; a head turned the wrong way; a second face or a jump of the box; timeouts; enrolment; each liveness mode, the median, the score during the movement, the targeted person known before the decision.
- **Attempt limit** (`src/limits.rs`) and **monitoring** (`src/metrics.rs`): lockout and release, a person targeted from several devices, a success that only clears what it should, the Prometheus format.
- **End to end** ([tests/live.rs](../tests/live.rs)): the real server and a WebSocket client. Enrol, then identify with a simulated challenge (the photo and its mirror image), and verify the assertion with the public key. A still photo fails the challenge. The passive liveness modes. Two failures lock the phone, not another one, and `/metrics` and `/v1/stats` show it. The device token is checked. `/v1/analyze` gives the same template as Python. Device trust is earned and lost. The admin API enrols, lists and deletes people outside demo mode. A pinned model is downloaded from a fake OCI registry, and a tampered one is refused without leaving a file.
- The signatures, the gallery, the trust store and the model catalog have unit tests too.

## Timings (Apple M4 Max, `cargo run --release --example bench`)

EdgeFace Base, 640×360 capture (what the demo sends), on 11.12.2026:

| Engine | Threads | Detection | Full analysis | + passive liveness |
|---|---|---|---|---|
| tract (default) | 1 | 6.5 ms | 16.5 ms | 20.2 ms |
| ONNX Runtime | 1 | 5.7 ms | 18.5 ms | 18.8 ms |
| ONNX Runtime | 4 | 2.4 ms | 13.2 ms | 17.2 ms |

tract is on par with ONNX Runtime on one core: faster for the EdgeFace template, slightly slower for detection and passive liveness. It does not spread one frame over several cores; with several sessions in parallel, the workers (`FACE_UNLOCK_WORKERS`) keep the cores busy. At 15 frames per second, a session has 66 ms per frame. During the challenge the service computes no template, only detection, about 5 ms per frame. A full session (about 20 to 40 frames) thus costs less than a second of compute.

## Pitfalls

- **`ort` picks the Neural Engine on a Mac** (ONNX Runtime engine only). By default, `ort` 2.0 sets automatic hardware selection to "maximum efficiency", that is the NPU. On a Mac, ONNX Runtime then hands the model to CoreML, in half precision. EdgeFace templates became wrong and changed on every call, while SFace and AdaFace looked fine. `engine::Model::load` therefore forces the CPU (`AutoDevicePolicy::PreferCPU`). Only the reference test showed it. tract only uses the CPU.
- **tract optimises a model for one input size.** Detection receives frames whose size depends on the camera: the engine keeps one plan per size seen (8 at most). The first frame of a new size pays for preparing the plan, a fraction of a second.
- **YuNet's landmarks are not symmetric.** A photo and its mirror image give a yaw of +0.17 and −0.12. The challenge thresholds must keep a margin.
- The yaw direction was reasoned, not yet checked with a real camera: positive yaw when the person turns their head to **their** left, which is the right of the raw image. The demo's gauge lets you check it. If the instructions are reversed, change `Dir::sign` in `src/live.rs`.
