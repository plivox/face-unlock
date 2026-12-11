# ADR 0001: Face recognition model for the shared-tablet kiosk

- **Status:** Proposed
- **Date:** 10.12.2026
- **Scope:** Part B, step 3 of the face-unlock plan (`piss/plans/face-unlock.md`): server-side face recognition on a shared device (workshop or site tablet).
- **Prototype:** first a Python service (FastAPI + onnxruntime, CPU only, stores nothing), then the Rust service at the repository root (live camera stream). The Python prototype, its measurement scripts and the raw LFW results were removed from the repository on 11.12.2026, once the Rust service matched it (reference test on frozen data). The figures below are those measured at the time. `export_onnx.py`, `calibrate.py` and `compare_results.py` (with the Python analyzer they need) are kept in `tools/`; the other scripts named here (`lfw_protocol.py`, `benchmark.py`, `http_bench.py`) were not kept.
- **Revision (10.12.2026):** authentication will run on the employees' **own phones**, and enrolment may happen on another device, for example by an admin. The model choice below is unchanged. The effects of this change are listed under "Revision: personal phones", and liveness is covered in [ADR 0002](0002-liveness.md).

## Context

On personal devices, passkeys already do better: the face never leaves the device and we only store a public key. Our own recognition only makes sense on a **shared tablet**, where nobody has their own device. There, the server identifies the person among the people of that site (1:N identification).

The pipeline is fixed and independent of this decision:

1. **Detection:** YuNet (MIT, opencv_zoo), 5 facial landmarks.
2. **Alignment:** similarity transform of the 5 landmarks to the standard 112×112 template.
3. **Embedding:** a recognition model, the subject of this ADR.
4. **Decision:** PHP compares the embedding (dot product of unit vectors) with those of the site's people and applies a threshold. An embedding computed by the browser is never accepted.

The question is which embedding model to use, and with which threshold and enrolment policy.

### Constraints

- Runs on a **CPU** in our container; no GPU.
- **Licence must allow commercial use**, or a commercial licence must be obtainable.
- A face that identifies a person is **sensitive personal data** under the Swiss nLPD. Consent is only valid if refusing costs nothing (PIN or badge for everyone, face optional). A data-protection impact assessment is probably required. Art. 328b CO and art. 26 OLT3 also apply. Fewer false rejects mean fewer fallbacks, but they do not change these obligations.
- The worst error is a **false accept**: someone clocks in or out under a colleague's name. A false reject costs a retry or a PIN.

## Options considered

| Option | Params | ONNX size | Weights licence |
|---|---|---|---|
| **SFace** 2021dec (opencv_zoo) | ~10 M | 39 MB | Apache-2.0 ✅ |
| SFace int8 | n/a | 10 MB | Apache-2.0 ✅ |
| **EdgeFace XS** (γ=0.6, Idiap) | 1.8 M | 8 MB | CC BY-NC-SA 4.0 ❌ (non-commercial) |
| **EdgeFace S** (γ=0.5, Idiap) | 3.7 M | 16 MB | CC BY-NC-SA 4.0 ❌ |
| **EdgeFace Base** (Idiap) | 18.2 M | 74 MB | CC BY-NC-SA 4.0 ❌ |
| **AdaFace IR50** WebFace4M (CVLFace) | 43.6 M | 174 MB | "Follow the training dataset licence" (WebFace4M); unclear, likely research-only ❓ |
| **AdaFace IR101** WebFace4M (CVLFace) | 65.2 M | 261 MB | Same as IR50 ❓ |
| InsightFace ArcFace (`buffalo_l`) | n/a | n/a | Non-commercial research only; commercial licence on request. Not measured. |

EdgeFace and AdaFace were exported to ONNX with `tools/export_onnx.py`. The architectures are rewritten there, and only the weights are loaded (`safetensors`, or `torch.load(weights_only=True)`). Each ONNX file reproduces the PyTorch output with cosine similarity 1.000000.

## Evidence

All measurements were taken on 09–10.12.2026, on an Apple M4 Max (arm64) with onnxruntime 1.32. A slower x86 server must be re-measured, now with the Rust service (`cargo run --release --example bench`).

### 1. Correctness: standard LFW protocol

6,000 pairs, 10-fold cross-validation. All 7,701 images were detected; none was lost.

| Model | Accuracy (ours) | Published | Max impostor score |
|---|---|---|---|
| SFace | 99.35 % ± 0.37 | ≈ 99.4 % | 0.405 |
| EdgeFace XS | 99.55 % ± 0.30 | 99.73 % | 0.366 |
| EdgeFace S | 99.67 % ± 0.28 | 99.78 % | 0.373 |
| EdgeFace Base | **99.85 % ± 0.22** | 99.83 % | 0.217 |
| AdaFace IR50 | 99.80 % ± 0.18 | n/a | 0.284 |
| AdaFace IR101 | 99.83 % ± 0.20 | n/a | 0.253 |

Our numbers match the published ones, so detection, alignment and pixel normalisation are correct for every model. The SFace pipeline additionally matches OpenCV's reference implementation (`FaceDetectorYN` + `FaceRecognizerSF`), with landmarks within 1 px and embedding cosine above 0.999 (`tests/test_reference.py`).

### 2. Kiosk simulation on LFW

Run with `tools/calibrate.py --pick center --max-per-person 20 --site-size 30 --trials 300 --enroll 1 3`, on 11,450 images of 5,749 people. That gives 27,726 genuine pairs and 65.5 million impostor pairs. 300 random "sites" of 30 people were drawn. For each site:

- **Known probes** are the remaining photos of the site's people. A **false accept** means a site member was identified as another site member; a **false reject** means the best score fell below the threshold.
- **Unknown probes** are photos of everyone outside the site. **Unknown accepted** means an outsider was recognised as a site member.

Score scales differ between models, so models are compared at the **lowest threshold where at most 0.01 % of unknowns are accepted**, using `tools/compare_results.py`:

| Model | Threshold (3 photos) | False reject, 1 enrolment photo | False reject, 3 enrolment photos | False accept (site member taken for another) |
|---|---|---|---|---|
| SFace | 0.52 | 7.79 % | 2.94 % | 0 ¹ |
| EdgeFace XS | 0.50 | 5.18 % | 1.17 % | 0 ¹ |
| EdgeFace S | 0.53 | 3.24 % | 0.89 % | 0 ¹ |
| **EdgeFace Base** | **0.39** | **0.96 %** | **0.32 %** | 0 ¹ |
| AdaFace IR50 | 0.39 | 0.91 % | 0.26 % | 0 ¹ |
| AdaFace IR101 | 0.38 | 0.54 % | 0.13 % | 0 ¹ |

¹ The only false accept in all runs (0.004 %, with 3 enrolment photos) is one LFW labelling error, identical for every model: `Michael_Schumacher_0008.jpg` actually shows Rubens Barrichello, and the models correctly recognise him.

At a looser target of at most 0.1 % unknowns accepted, false rejects with 3 enrolment photos are: SFace 0.97 %, EdgeFace XS 0.49 %, EdgeFace S 0.31 %, EdgeFace Base 0.24 %, AdaFace IR50 0.23 %, AdaFace IR101 0.07 %.

1:1 equal error rate: SFace 0.56 %, EdgeFace XS 0.44 %, EdgeFace S 0.35 %, EdgeFace Base 0.26 %, AdaFace IR50 0.24 %, AdaFace IR101 0.21 %.

**SFace at fixed thresholds** (sites of 30), to show why OpenCV's default threshold is unsuitable:

| Threshold | 1 photo: false reject / false accept / unknown accepted | 3 photos: false reject / false accept / unknown accepted |
|---|---|---|
| 0.36 (≈ OpenCV default 0.363) | 1.2 % / 0.04 % / **3.0 %** | 0.16 % / 0.015 % / **7.5 %** |
| 0.40 | 1.7 % / 0.017 % / 0.63 % | 0.4 % / 0.007 % / 1.6 % |
| 0.45 | 3.7 % / 0 / 0.065 % | 0.7 % / 0.004 % ¹ / 0.18 % |
| 0.50 | 7.8 % / 0 / 0.008 % | 2.0 % / 0.004 % ¹ / 0.018 % |

**Gallery size matters.** With all 1,680 eligible LFW people in a single "site", SFace at 0.45 confuses 0.39 % of site members with each other, against 0 for a site of 30.

### 3. CPU latency

Median time for a full analysis (detection, alignment and embedding) on a 512×512 image:

| Model | 1 thread | 4 threads |
|---|---|---|
| SFace | 14.4 ms | 8.0 ms |
| EdgeFace XS | 12.3 ms | 7.3 ms |
| EdgeFace S | 14.4 ms | 7.9 ms |
| EdgeFace Base | 20.1 ms | 10.2 ms |
| AdaFace IR50 | 26.2 ms | 18.4 ms |
| AdaFace IR101 | 38.8 ms | 30.3 ms |

YuNet alone takes 8.1 ms (1 thread) on a 512×512 image. A full `POST /analyze` round trip for a 1280×720 JPEG takes 14 ms with SFace on 1 thread. Loading the models takes about 30 ms, once at start-up.

SFace int8 is not faster with onnxruntime on this CPU (6.3 ms vs 5.9 ms for the embedding). Its embeddings also differ from fp32 (cosine 0.97 on the same photo), so the two are not interchangeable.

### 4. Smoke test of the service with EdgeFace Base

`FACE_UNLOCK_RECOGNIZER=edgeface_base`, suggested threshold 0.39. Same person (mirrored, darker, half size): scores 0.970–0.978. Different person: 0.122. 7–10 ms per request.

### 5. More enrolment photos

Does enrolling more photos per person help? Measured with a script derived from `calibrate.py`, on the 143 LFW people with at least 11 photos (20 at most). Each person's photos are shuffled once. The first N go to the gallery, and photos 11 onwards are the probes, **the same probes for every N**. 300 random sites of 30 people; unknowns are the photos of everyone outside the site. The thresholds keep at most 0.01 % of unknowns accepted.

| Enrolment photos | EdgeFace Base: threshold | False reject | SFace: threshold | False reject |
|---|---|---|---|---|
| 1 | 0.415 | 0.61 % | 0.545 | 10.6 % |
| 3 | 0.435 | 0.38 % | 0.555 | 4.05 % |
| 5 | 0.440 | 0.38 % | 0.575 | 3.57 % |
| 10 | 0.455 | 0.26 % | 0.575 | 1.76 % |

The false-accept rate among site members is 0.035 % in every row, identical for both models: as in section 2, these are LFW labelling errors.

- **More photos help, with diminishing returns.** For EdgeFace Base the gain stops between 3 and 5, then comes back slightly at 10. SFace, being weaker, gains more from each photo.
- **The threshold must rise with the number of photos.** Each extra template gives an outsider one more chance to match. At a fixed threshold of 0.39, EdgeFace Base accepts 0.032 % of unknowns with 1 photo, but 0.098 % with 10, three times more. A threshold calibrated for 3 photos is too permissive for 10.
- LFW photos of one person come from different events, cameras and years, so variety comes for free. Ten near-identical frames from a single session bring much less than this table suggests. **Variety matters more than number:** poses (guided enrolment does this), lighting, days, and above all the camera used every day.

## Revision: personal phones

- **Enrolment camera ≠ authentication camera.** If an admin enrols people on a tablet or a laptop, the reference embeddings come from another sensor, distance and lens than the phone used every day. Neither model's tolerance to this has been measured. A first supervised session on the person's own phone should add phone embeddings to the admin-enrolled ones. A later template update can follow ageing and appearance, but the admin-enrolled anchors must never be dropped ([ADR 0002](0002-liveness.md), improvement 9).
- **1:1 instead of 1:N, if the phone knows who is clocking in.** If the person is already signed in on their phone, the server only needs to verify that face against that one person's templates. A false accept then requires the attacker to look like that specific colleague, not like anyone on the site. The thresholds in this ADR are calibrated for 1:N among 30 people, and must be recalibrated for 1:1.
- **Passkeys still cover "the phone's owner".** As noted in the context, a passkey on the phone proves possession and unlocking by the phone's owner. The server-side face check adds "and it is this employee in front of the camera now", against a colleague using someone else's phone or account. Both can be combined: a passkey to bind the phone, the face to bind the person.

## Decision (proposed)

1. **Keep SFace as the default model** of the prototype and of the first volunteer calibration. It is the only measured option whose licence clearly allows commercial use, and it is good enough to validate the rest of the system.
2. **EdgeFace Base is the preferred upgrade.** It cuts false rejects by about 8–9× compared with SFace at equal unknown-acceptance, stays under 25 ms on one CPU thread, and weighs 74 MB. It is adopted only if **both** conditions hold:
   - a **commercial licence** is obtained from Idiap (Martigny), since the public weights are CC BY-NC-SA 4.0;
   - the **volunteer calibration** on our own tablet photos confirms a meaningful gain over SFace. LFW press photos are harder (pose, age, lighting) than cooperative frontal captures, so the gap may shrink.
3. **AdaFace IR101 is not chosen**, although it is the most accurate. It is 3.5× larger and 2–3× slower than EdgeFace Base for a small additional gain, and the licence of its weights depends on WebFace4M and is unclear. AdaFace IR50 brings no advantage over EdgeFace Base.
4. **EdgeFace XS/S, SFace int8 and InsightFace are not pursued.** The small EdgeFace variants carry the same licence issue for a much smaller gain. SFace int8 is no faster and is incompatible with fp32. InsightFace models are non-commercial and were not measured.
5. **Policies independent of the model:**
   - **Thresholds are per model** and set from calibration. The starting points measured on LFW (sites of 30, 3 enrolment photos, ≤ 0.01 % unknowns accepted) are SFace 0.52 and EdgeFace Base 0.39. They are exposed as `suggested_threshold` in `GET /health` for the demo only; PHP owns the real threshold. **OpenCV's default 0.363 must not be used.**
   - **Enrol at least 3 varied photos per person**: guided poses, plus, after an admin enrolment, a first session on the person's own phone. On LFW, 3 photos instead of 1 cut false rejects by 1.6–4.5×, depending on the model; more photos help less and require a higher threshold (section 5).
   - **Compare only against the people of the site**, never the whole company.
   - Every stored embedding records its **`model_id`** (model name plus SHA-256 prefix). Changing the model requires re-enrolling everyone.

## Consequences

- The prototype and the calibration tooling support every model through `FACE_UNLOCK_RECOGNIZER`. Switching after the licence and calibration decisions is a configuration change plus re-enrolment.
- The legal review gains one item: a commercial licence for EdgeFace Base, if we want its accuracy.
- The non-commercial ONNX files (EdgeFace, AdaFace) stay in the test project for evaluation only. They must not be shipped to production until the licence question is settled.
- None of this addresses **presentation attacks** (a printed photo or a screen held up to the camera). Liveness is decided separately in [ADR 0002](0002-liveness.md): an active head-turn challenge, optionally combined with passive liveness (MiniFASNet).

## Follow-ups

- [ ] Volunteer calibration (about 10 people, several photos each, on the target tablet) with SFace and EdgeFace Base side by side, with `tools/calibrate.py --enroll 1 3`, then `tools/compare_results.py` (see `tools/README.md`).
- [ ] Ask Idiap for EdgeFace commercial licence terms.
- [ ] Re-run the timings on the production container: `cargo run --release --example bench` (the Python `benchmark.py` and `http_bench.py` were removed with the prototype; an HTTP load test has to be redone).
- [ ] Measure the decision rules not yet evaluated: a margin between the best and second-best candidate, multi-frame fusion, and the quality gate (`--only-ok`). The margin (0.10), the before/after fusion and multi-pose enrolment are now implemented in the Rust service (repository root), but their effect has not been measured yet (see [ADR 0002](0002-liveness.md), improvement 9).

## References

- Service and API: `README.md`, `docs/api.md`
- Model sources, licences and checksums: `models/SOURCES.md`
- LFW: <https://vis-www.cs.umass.edu/lfw/>
- SFace: <https://github.com/opencv/opencv_zoo/tree/main/models/face_recognition_sface>
- EdgeFace: <https://huggingface.co/Idiap/EdgeFace-Base> · <https://github.com/otroshi/edgeface>
- AdaFace (CVLFace): <https://huggingface.co/minchul/cvlface_adaface_ir101_webface4m> · <https://github.com/mk-minchul/AdaFace>
- InsightFace model licence: <https://github.com/deepinsight/insightface/blob/master/model_zoo/README.md>
