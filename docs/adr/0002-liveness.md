# ADR 0002: Liveness (presentation-attack detection) for face authentication

- **Status:** Proposed
- **Date:** 10.12.2026. Revised the same day: authentication runs on the employees' **own phones**, and enrolment may happen on another device, for example by an admin. Revised again the same day: enrolment in a circle, filtering of spurious second faces, and template update after a safe identification. Revised on 11.12.2026: inference with tract and the gallery in redb, both pure Rust; repository reorganised around the Rust service, Python prototype removed; device proof and per-device trust; admin API and enrolment outside the demo.
- **Scope:** Part B, steps 4 (active liveness) and 5 (passive liveness) of the face-unlock plan (`piss/plans/face-unlock.md`)
- **Related:** [ADR 0001: Face recognition model](0001-face-recognition-model.md)
- **Prototype:** the Rust service at the repository root (axum; models run on the CPU with tract, pure Rust, or optionally ONNX Runtime; gallery in a redb file). The live session runs over a WebSocket, and the service returns an Ed25519-signed assertion that PHP verifies. The Python reference used to check the MiniFASNet port was removed on 11.12.2026; its results are frozen in the reference test (`tests/data`).

## Context

ADR 0001 chooses the model that tells *who* is in front of the camera. It says nothing about *what* is in front of it. Without a liveness check, anyone can clock in for a colleague by holding up:

1. a **printed photo** of that colleague (trivial; staff photos are easy to find);
2. a **photo or video on another screen** (equally easy);
3. a **prepared video** of the colleague turning their head (some effort);
4. a **real-time animated face** (deepfake reenactment) on a screen, which can follow any instruction (more effort, but tools are now widely available);
5. an **injected video stream**, which replaces the camera feed and never passes in front of the lens.

A 3D mask is out of scope for clocking in and out.

The worst outcome remains a **false accept**: someone clocks in under a colleague's name. A false reject costs a retry or a PIN, which every person can always use (nLPD: refusing the face must cost nothing).

### What the move to personal phones changes

- **There is no single camera to calibrate on.** Every phone model has its own sensor, lens, image processing and screen. A passive model's threshold can no longer be set once on "the tablet". It has to be measured across real phones, and drift has to be watched per device.
- **The device is in the attacker's hands.** The person who wants to clock in for an absent colleague does it on their own phone, or on the colleague's. Kiosk mode and MDM are not available. Injecting a video stream (threat 5) becomes much easier: a rooted Android phone, a virtual camera, or a desktop browser pretending to be a phone.
- **Enrolment and authentication see different cameras.** If an admin enrols people on a tablet or a laptop, the reference embeddings come from another camera, another distance and another lens than the phone used every day. This is a recognition issue rather than a liveness one; see "Ways to improve", item 9.
- **What helps:** the phone is held at arm's length, so the face is large and well lit by the screen. The screen faces the user, which suits a screen-light challenge (improvement 4).

### Constraints

- Same as ADR 0001: CPU only on the server, licence must allow commercial use, nothing stored beyond the enrolled embeddings.
- The client is a web page on an ordinary front RGB camera. The browser gives no access to a depth or infrared sensor, even on phones that have one.
- A session must stay short. People clock in several times a day, and a slow check pushes them to the PIN.

## Options considered

| Option | What it checks | Cost per session | Licence |
|---|---|---|---|
| **A. Active head-turn challenge** (ours) | The head turns left or right in 3D, on a random instruction, held 0.3 s, then returns to centre. The same person must be recognised before and after. | One gesture, about 1–2 s | Our code ✅ |
| **B. Passive MiniFASNet** (Silent-Face-Anti-Spoofing, two models fused) | Recapture artefacts in each frame: paper texture, screen moiré and glare, frame borders. Outputs the probability of a real face. | None visible; about 2 ms per frame | Repository Apache-2.0, **weights not explicitly licensed** ❓ |
| C. A + B combined | Both | Gesture + about 2 ms per frame | As B |
| D. Infrared or depth camera | Skin reflectance or real depth | Not reachable from a browser | n/a |
| E. Commercial liveness SDK or cloud API | Vendor-specific, often certified to ISO/IEC 30107-3, often with injection detection | Licence fee; a cloud API sends faces to a third party | Commercial |

D is no longer an option with personal phones and a web client. E was not prototyped: a cloud API conflicts with keeping biometric data on our own infrastructure, and an on-premise SDK has not been priced.

### Why the head turn resists a photo

Yaw is measured as the offset of the nose from the midpoint between the eyes, divided by the distance between the eyes. Tilting or bending a printed photo compresses the whole face, so this ratio barely changes: only a real 3D head produces it. Each person's frontal yaw is first measured as a baseline, because YuNet landmarks have a per-face bias: the same photo gives +0.17 and its mirror −0.12. The turn must then reach 0.25 relative to that baseline.

### Modes implemented in the prototype

`FACE_UNLOCK_LIVENESS` selects one of five modes. The demo can also override it per session.

| Mode | Gesture asked | Accepted when |
|---|---|---|
| `challenge` (default) | one head turn | the turn is done (A) |
| `shadow` | one head turn | the turn is done (A). The passive score is **computed and recorded but never decides**, to measure it on real phones |
| `auto` | only if the passive score is doubtful | the **median** of the last 3 frontal frames reaches `FACE_UNLOCK_PASSIVE_THRESHOLD`. Otherwise the head turn is asked, and A decides |
| `passive` | never | the median of the last 3 frontal frames reaches the threshold, on a sliding window. Otherwise the session is rejected as `spoof_suspected` after 8 s (B) |
| `both` | one head turn | the turn is done **and** the median score of the frontal frames **and** of the frames during the turn both reach the threshold (C) |

In every mode the face must stay single and continuous: the boxes of consecutive frames must overlap. A second face, a jump of the box or more than 3 frames without a face restarts the session, and 2 restarts end it. A second face only counts if it is clear (detection score ≥ 0.8), large (at least 35 % of the first face) and not on top of the first one: YuNet keeps anything above 0.6, and a raised chin sometimes produced a blurry extra "face" that restarted enrolments for nothing. The identity decision is unchanged: same person before and after, above the model threshold, with a margin of 0.10 over the second candidate.

### Enrolment in a circle

Enrolment is not a liveness decision, but it uses the same head-pose measurements, and its templates are what authentication compares against. It runs in two steps:

1. **Front reference.** Two frontal captures, at least 0.3 s apart. They must agree (yaw within 0.06, pitch within 0.04), so that the reference is taken with a still head. Pitch is the position of the nose between the eye line and the mouth line, about 0.5 when facing the camera; it drops when the chin goes up.
2. **Circle.** The person turns the head in any direction, in any order, until a ring of 12 sectors is full. The demo draws the ring as ticks around the face, which grow toward the current head direction and turn green when filled.
   - The head direction on screen is the yaw and pitch offset from the reference, each divided by its target: 0.18 for yaw (about 15°), 0.04 for chin up and 0.06 for chin down. A distance of 1 or more counts as "far enough". Diagonals combine both.
   - When two consecutive frames are far enough, the arc between them is filled, up to 90°. A quick turn fills every sector it crosses, and a single outlier frame fills nothing.
   - On the way, one embedding is taken for each of the four directions (left, right, up, down), as soon as the head is in that quarter of the ring. It must match the frontal captures: at or above the threshold it is kept; below the threshold it is set aside and the direction stays open; below half the threshold it is someone else, and enrolment stops (`inconsistent`).
   - Enrolment ends when the ring is full and at least 2 directions have an embedding. Otherwise, after 20 s, the person is enrolled with what was collected, if at least 2 of the 4 directions are covered. The person is stored with up to 6 embeddings: 2 frontal and up to 4 turned.

This replaced a **guided sequence** (left, right, chin up, chin down, each held 0.3 s, with 7 s per pose). That sequence failed often on "chin up". Raising the chin threshold did not help, and the webcam logs showed why: the movement was large enough (pitch 0.10 to 0.15 below the reference, for a target of 0.04), but the session **restarted** during the chin-up pose, twice in one enrolment, ending in `inconsistent`. No frame was missing a face, so the restarts came from a spurious second detection, now filtered as described above. The free circle also removes the fixed order, which people found awkward.

### Device proof and per-device trust

A device can **prove** it is the same device as before. The browser creates, once, an ECDSA P-256 key with WebCrypto, marked **non-extractable**, and keeps it in IndexedDB: the page can sign with it, but nobody can read it. At the start of each session the service sends a random nonce, the browser signs `face1-device|site|nonce`, and the service verifies the signature. A proven device is then identified by its key (`k-` + 12 hex digits of the key's SHA-256), for the attempt limit, the monitoring and the trust below. Copying a device identifier, or its public key, is useless without the private key; a signature is only valid for its nonce.

Each **person + proven device** pair has a trust level, stored with the gallery. Only acceptances **with a head turn** raise it:

| Level | When | Liveness check |
|---|---|---|
| `new` | first time, or trust revoked | head turn |
| `known` | 3 successes | head turn |
| `trusted` | 10 successes on at least 3 different days (`FACE_UNLOCK_TRUST_SUCCESSES`, `FACE_UNLOCK_TRUST_DAYS`) | **passive score first**: no gesture if the median of 3 frames is clear, head turn otherwise |

Safeguards:

- Only in `challenge` mode. In `shadow` (the pilot) and `both`, trust changes nothing.
- Never passive-only: a doubtful score always falls back to the head turn, since MiniFASNet is not calibrated on phones yet.
- **Spot checks**: about one trusted session in five (`FACE_UNLOCK_TRUST_SPOT_CHECK`) still asks for the head turn, drawn at random, so a prepared video cannot count on the lighter path.
- Trust is **revoked** on the first failure targeting the person from that device, on any `spoof_suspected` from the device (for every person on it), when the person is locked out (on all their devices), after 30 days without use, or by an admin. Promotions and revocations are security events.
- The server alone decides; the client cannot ask for a lighter check. The assertion says how liveness was checked (`liveness`: `head_turn` or `passive`) and which key and level were used, so that PHP can require a head turn for a sensitive action.

**Security trade-off.** On a trusted device, an attacker needs **the person's phone, with its key**, and an image that fools MiniFASNet. That is stronger than `auto` mode alone, and somewhat weaker than a head turn every time. In the prototype the key proves continuity (the same browser), not ownership: any browser can create a key and earn trust for a person whose face it can show with a head turn, which already requires a 3D head or a deepfake. Production should bind the key to the person when the phone is enrolled, or use a platform passkey (improvement 6). Keeping the list of each person's devices must be covered by the data-protection impact assessment. A first run on a webcam is in section 6 of the evidence, and the security comparison below gives the trusted device its own row.

During **authentication**, the same ring is reduced to the quarter of the requested head turn: only that arc is shown, and it fills from its centre as the head turns and holds.

### Administration and enrolment outside the demo

Enrolment and the management of people are part of the liveness story: whoever can enrol a face, or erase one, controls who passes. They are therefore behind the admin credential, like the monitoring.

| Route | Purpose |
|---|---|
| `GET /v1/admin/people?site=` | People of a site, with their proven devices and trust levels |
| `DELETE /v1/admin/people/{id}?site=` | Delete one person: anchors, recent embeddings and the trust of all their devices (the right to erasure) |
| `DELETE /v1/admin/people?site=` | Clear a whole site |
| `DELETE /v1/admin/people/{id}/recent?site=` | Erase recent embeddings; the anchors stay |
| `DELETE /v1/admin/people/{id}/devices/{key}?site=` | Revoke one device's trust for that person |

- Every route needs `Authorization: Bearer <FACE_UNLOCK_ADMIN_TOKEN>` (`401` otherwise). Without a configured token they exist only in demo mode; elsewhere they answer `404`. The former `/v1/demo/*` routes are gone.
- **Enrolment outside demo mode** uses the same WebSocket circle, with the admin token in the `hello`. The admin is present, so the enrolment itself goes through the head-turn circle and the passive score is recorded: an admin cannot enrol a photo without noticing.
- The caller can give **its own person ID** (`person_id`, for example an employee number, 1–64 characters of `A-Z a-z 0-9 . _ -`). The assertion carries it in `sub`, so PHP maps it to its user without a lookup table. Enrolling the same ID again adds to that person and updates the name. Without it, people get `pNNN`; a deleted person's number is never reused.
- Every enrolment, deletion, site clearing and revocation is a security event (`person_enrolled`, `admin_person_deleted`, `admin_site_cleared`, `trust_revoked`) and is counted in `/v1/stats`.
- **Limit:** the token is shared, so the log cannot say which admin acted. In production PHP should call these routes on behalf of a logged-in admin and record who, or each admin should get their own credential (see Follow-ups).

## Evidence

All measurements were taken on 10.12.2026, on an Apple M4 Max (arm64). Rust used `ort` 2.0.0-rc.15 forced onto the CPU. On 11.12.2026 the service moved to tract (pure Rust); the reference test gives the same results, and section 4 gives both engines.

### 1. Faithful port of MiniFASNet

The two models (`2.7_80x80_MiniFASNetV2`, crop ×2.7; `4_0_0_80x80_MiniFASNetV1SE`, crop ×4.0) were exported to ONNX at opset 18 by `tools/export_onnx.py`. The architecture is rewritten in the script, and only the weights are loaded, with strict key matching (0.43 M parameters, as in the original code). The crop follows the original `CropImage._get_new_box`. The two softmax outputs are averaged, as in the original `test.py`.

Scores on the repository's sample images (probability of a real face) agree with the repository's own results:

| Image | Python | Rust | Upstream result |
|---|---|---|---|
| `F1` (photo of a photo) | 0.23 | 0.23 | fake, 0.73 |
| `F2` (photo of a photo) | 0.002 | 0.002 | fake |
| `T1` (real person) | 1.00 | 1.00 | real |

The upstream repository detects faces with another detector, so its crop, and therefore its score, differs slightly from ours. Rust and Python agree within 0.016 on all 10 test images, a difference that comes from image resizing. `tests/reference.rs` checks this.

### 2. Real faces: the passive score is noisy

LFW holds digital press photos of real people: *bona fide* images, not recaptures, so every one of them should score high. On 3,000 random LFW images, each analysed at three sizes:

| Face size (side of the box) | Median score | 10th percentile | ≥ 0.80 | ≥ 0.90 | ≥ 0.95 |
|---|---|---|---|---|---|
| ~48 px (image halved) | 0.979 | 0.47 | 77 % | 68 % | 60 % |
| ~93 px (original) | 0.988 | 0.61 | 83 % | 76 % | 69 % |
| ~187 px (image doubled) | 0.985 | 0.56 | 80 % | 73 % | 66 % |

| Head yaw (original size) | ≥ 0.90 |
|---|---|
| \|yaw\| < 0.10 | 75 % |
| 0.10–0.22 | 78 % |
| 0.22–0.35 | 73 % |
| 0.35–0.60 | 79 % (67 images) |

Three conclusions:

- **On a single frame, about one real face in four falls below 0.90.** Most score near 1, but there is a long tail. LFW is not a phone camera: it is compressed press photography. It does show, however, that this model is unreliable out of its training domain.
- **Face size and yaw barely matter**, between about 48 and 190 px and up to a yaw of 0.6. An earlier hypothesis, based on a single small face scoring 0.906, was that small faces score worse. It is not confirmed, so the prototype has no minimum face size for the passive score beyond the general quality gate (80 px). A turned head does not need its own threshold either.
- **Aggregating frames matters a lot.** Drawing three frontal images at random, the share of real faces that pass is 76 % for one image, **45 % if all three must pass** (the first version of the prototype), and **86 % for the median of three**. Within a real session the frames are strongly correlated, so the gain will be smaller, but the "all frames" rule was clearly the worst choice.

The other side of the same fact: MiniFASNet looks for recapture artefacts. It cannot tell a live person from a **digital image injected directly into the stream** (threat 5), because such an image has none.

### 3. End-to-end behaviour (`tests/live.rs`)

On the real server, with a WebSocket client sending real images:

- In `challenge` mode, a still photo fails: `liveness_failed` after the challenge timeout.
- In `shadow` mode, the head turn decides, and the passive score is recorded in `/metrics`.
- In `auto` mode, a digital photo of a real face scoring above the threshold is accepted without a gesture, in 3 frames.
- In `passive` mode, the photo of a photo (`F2`) is rejected as `spoof_suspected`.
- Two failures from the same phone (with the test limit set to 2) block that phone, not another one. `/metrics` and `/v1/stats` show the sessions, the lockout and the blocked attempt.
- Outside demo mode, with an admin token: enrolment is refused without the token, with a wrong one, or with an invalid person ID; with it, the person is enrolled under the caller's ID (`E-1042`) and the next assertion carries `sub = E-1042`. The admin routes refuse requests without the token, list the person and the device, revoke the device, erase recent embeddings and delete the person, who is then no longer recognised (`empty_gallery`).

Enrolment is tested the same way: the photo and its mirror stand for a head turned left and right; up and down cannot be faked with a photo and are left out after the delay.

Unit tests cover the state machine for every mode, the median, the score during the turn, the circle (full turn, quick turn, lone outlier, still reference, a less similar turned face, another person), the second-face filter, the template update (rotation, anchors, spacing), the device proof and trust levels, the admin API, the lockout rules and the metrics format: 55 Rust tests in all, plus 9 in Python.

### 4. CPU latency (`cargo run --release --example bench`)

| Engine | Model | Threads | Frame | Full analysis | + passive liveness |
|---|---|---|---|---|---|
| ONNX Runtime | SFace | 1 | 640×360 | 10.1 ms | 12.0 ms |
| ONNX Runtime | EdgeFace Base | 1 | 640×360 | 15.8 ms | 18.1 ms |
| ONNX Runtime | EdgeFace Base | 4 | 640×360 | 9.2 ms | 11.2 ms |
| tract (11.12) | EdgeFace Base | 1 | 640×360 | 16.5 ms | 20.2 ms |

On the same model files, tract and ONNX Runtime give the same outputs (largest difference about 1e-6 on every model, including MiniFASNet). On one core, tract is faster for EdgeFace (9.8 vs 11.9 ms) and slower for YuNet (6.0 vs 4.6 ms) and MiniFASNet (1.5 vs 0.9 ms). It does not split one frame across cores; concurrent sessions use the workers. Same-day runs vary by about 10–20 %, so the rows above are an order of magnitude, not a precise ranking.

Passive liveness adds about 2 ms per scored frame. During the head turn in `both` and `shadow` modes, frames get detection plus passive liveness, about 7 ms, but no embedding.

### 5. Enrolment on a webcam

Three enrolments on a laptop webcam, by one person, read from the session logs:

| Version | Result | Detail |
|---|---|---|
| Guided sequence | `inconsistent` after 20.7 s | 3 restarts, 2 of them during "chin up"; pitch went from 0.52 down to 0.42 |
| Circle, first version | enrolled, 4 directions, 20.4 s | Ring 8/12 at the deadline; the front reference was taken while moving (pitch 0.62), so "up" was taken 0.2 s later |
| Circle, arc filling and still reference | enrolled, 4 directions, **ring 12/12 in 17 s** | No restart; similarity to the frontal captures: up 0.95, right 0.91, down 0.86, left 0.73 (threshold 0.39) |

One person and one camera are not a measurement of the enrolment failure rate. The logs needed for one are in place: the reference pose, each direction taken (amount, similarity), and the circle summary (`cercle terminé`: sectors filled, missing sectors with the largest movement seen there, directions, embeddings set aside, best similarity per direction).

### 6. Device trust on a webcam

On 11.12.2026, one person, a laptop webcam and Chrome, with the demo thresholds (trusted after 3 successes on 1 day instead of 10 on 3; spot checks at 1 in 5). Every session proved the same browser key, and no proof was refused.

| Session | Check | Duration | Result | Device level |
|---|---|---|---|---|
| 1 | head turn | 3.4 s | accepted, 0.945 | `new`, 1 success |
| 2 | head turn | 3.5 s | accepted, 0.979 | `new`, 2 successes |
| 3 | head turn | 2.5 s | accepted, 0.960 | **`new` → `trusted`**, 3 successes |
| 4 | **spot check**: head turn | 3.0 s | accepted, 0.981 | `trusted`, 4 successes |
| 5–7 | **passive first**: 3 frames, median 0.994–0.997 | **0.2–0.4 s** | accepted, 0.933–0.955 | `trusted` |

- A trusted session on a real face took 3 frames and under half a second, against 2.5–3.5 s with the head turn.
- `known` was skipped only because the demo threshold for `trusted` equals the one for `known` (3); with the defaults a device goes through `known` after 3 successes.
- No recent embedding was added on the passive sessions (`no_head_turn`), as intended.
- In the browser, the private key reports `extractable: false` and `exportKey` fails with `InvalidAccessError`; "new device" in the demo creates another key, which starts again at `new`.
- The end-to-end test (`a_proven_device_earns_trust_then_loses_it`) covers the rest on the real server: a signature by another key than the one announced is refused; two head-turn successes make the device trusted; a clear photo then passes on the passive score, and the assertion says `liveness: passive`; the same announced identifier without the key gets no lighter check; a failure targeting the person from the trusted device sends it back to `new`.

### 7. What has not been measured

**No real presentation attack has been tested on a phone camera yet.** There is no figure for the attack acceptance rate (APCER) or the bona fide rejection rate (BPCER), in the sense of ISO/IEC 30107-3, for any mode. MiniFASNet was trained on other cameras and other lighting. Its threshold of 0.90 is a starting point, not a measured value. The enrolment pitch targets (0.04 up, 0.06 down) come from a few webcam sessions by one person (section 5), not from phones.

The device trust has only been seen with one person on one webcam (section 6). Not measured yet: how often trusted sessions on phones get a clear passive score (and so skip the gesture), how often a spot check or a doubtful score brings the gesture back, and how often trust is lost to an honest failure. No attack has been tried against the passive path of a trusted device.

## Security comparison of the modes

What an attacker must defeat in each mode:

| Mode | Accepted if the attacker defeats… | Print / screen photo | Prepared video | Real-time animated face on a screen | Injected stream |
|---|---|---|---|---|---|
| `challenge`, `shadow` | the gesture | ✅ stopped | ⚠️ 1 in 2 with a single clip. An attacker with one clip per direction picks the right one after reading the instruction | ❌ passes | ❌ passes |
| `auto` | the passive model **or** the gesture | ✅ if either stops it | ⚠️ as `challenge`, or better if the screen is caught | ⚠️ only if the screen is caught | ❌ passes |
| `passive` | the passive model | ⚠️ if caught | ⚠️ if caught | ⚠️ if caught | ❌ passes |
| `both` | the passive model **and** the gesture | ✅ | ✅ if the screen is caught | ⚠️ if the screen is caught | ❌ passes |
| `challenge` on a **trusted device** | the device key (the person's phone) **and** the passive model; the gesture instead on a spot check or a doubtful score | ✅ from any other device; on the person's phone, ⚠️ if the passive model is fooled | ✅ from any other device; ⚠️ on the person's phone, as `auto` | ✅ from any other device; ⚠️ on the person's phone if the screen is not caught | ⚠️ only on the person's phone, which then also needs the key's signature |

Three points follow from the table:

- **`auto` is weaker than `challenge` against attacks.** An attack that fools the passive model skips the gesture entirely. `auto` buys speed, not security.
- **`both` is the only mode that adds security.** It is also the only one that does anything against a video or an animated face, provided MiniFASNet catches the screen on the phones in use. That proviso is exactly what the pilot must establish.
- **A trusted device is `challenge` everywhere except on the person's own phone**, where it is about as strong as `auto`, with one session in five still asking for the gesture. The lighter path requires holding the phone and its key; copying the device identifier gains nothing. It buys speed for the daily user on their own phone, not security.

No mode protects against an **injected stream**, and personal phones make this threat more realistic. The limit on attempts (below) makes it slower and visible, not impossible.

## Decision (proposed)

1. **The active head-turn challenge (`challenge`) stays the default.** It is our own code, needs no model and no licence, and stops the most likely attack: a photo on paper or on a screen.
2. **Pilot in `shadow` mode.** Since there is no reference camera, the passive score is measured where it will be used: on the employees' phones, during normal use, without affecting any decision. The sessions accepted by the head turn give the distribution of real faces per phone. A small set of attacks, replayed on a few phone models (see Follow-ups), gives the other side.
3. **Passive liveness MiniFASNet stays out of the decision** until **both** conditions hold:
   - the **weights licence** is settled (ask Minivision) or the model is replaced by one with clear terms (improvement 5);
   - the pilot gives a threshold with an acceptable BPCER on the phones in use, and shows that the model catches phone and laptop screens.
4. **Target production mode: `both`**, if the pilot succeeds. It costs one gesture and about 2 ms per frame, and it is the only mode that raises the bar against a prepared video or an animated face.
5. **`auto` is not recommended for production.** It is faster, at about 0.3 s without a gesture, but weaker than `challenge` alone. `passive` alone is not used either.
6. **The passive score decides on a median**, never on every frame: 3 frontal frames in `auto` and `passive`; in `both`, all frontal frames and, separately, the frames of the head turn.
7. **Repeated failures are limited** (implemented): 5 failures per device or 3 per targeted person within 15 minutes, then PIN only until the oldest failures leave the window. Every failure counts, including a session dropped mid-challenge after a frontal capture.
8. **Monitoring is part of the system** (implemented): counters by outcome, passive-score histograms, per-device statistics and security events, exposed on `/metrics` and `/v1/stats` behind `FACE_UNLOCK_ADMIN_TOKEN`.
9. **Enrolment in a circle** (implemented): a still front reference, then a free head turn that fills a 12-sector ring, with one embedding per direction taken on the way (see "Enrolment in a circle").
10. **Device proof and per-device trust** (implemented): a non-extractable WebCrypto key proves the device; a person + device pair that succeeded with a head turn 10 times on 3 days gets the passive score first, with spot checks, and loses it on any failure (see "Device proof and per-device trust").
11. **Template update after a safe identification** (implemented): recent embeddings beside the enrolment anchors, under strict conditions (see "Ways to improve", item 9).
12. **Unchanged policies:** the PIN or badge is always offered. Logs contain no images or embeddings. Each session's log keeps the range of yaw, pitch and passive scores.

## Consequences

- PHP can rely on the signed assertion alone: the liveness mode is a server setting, and the client cannot choose it outside demo mode (`FACE_UNLOCK_DEMO=1`).
- An admin API (`/v1/admin/*`, `FACE_UNLOCK_ADMIN_TOKEN`) lists people and their devices, deletes one person with all their embeddings and device trust (the right to erasure), clears a site, erases recent embeddings and revokes a device. Enrolment outside demo mode needs the same token in the WebSocket `hello`, and can carry the caller's own person ID (an employee number), which the assertion then carries in `sub`. Every change is a security event; the token is shared, so the log does not say which admin acted.
- If `both` is adopted, every identification needs one gesture, about 1–2 s.
- The per-device limit is only as good as the device identity. A device that proves its WebCrypto key is identified by that key, so the limit and the trust follow the browser, not a self-declared label. A client that sends no key still announces a `device` field that an attacker can change: the per-device limit is weak for it, and it never earns trust. The per-person limit does not depend on the device.
- The assertion records how liveness was checked (`liveness`: `head_turn` or `passive`), the device key and its trust level. PHP decides which actions accept `passive`: for example clocking in, but not changing personal data or approving an expense.
- Trust entries live in the same redb file as the gallery in the prototype, in clear. Production needs them in the application database, next to the device registration, with the same retention as other security data; the data-protection impact assessment must mention that each person's devices are recorded.
- Lockout counters and statistics are in memory in the prototype. Production needs a shared store (Redis or the database) so that they survive restarts and several instances.
- Security events contain the pseudonymous ID of the targeted person. Their retention must be set in the data-protection impact assessment, which must also mention passive liveness (same images, nothing kept).
- The legal review gains a second item after EdgeFace: the MiniFASNet weights licence.
- The system is **not certified** to ISO/IEC 30107-3. If a customer or auditor requires a certified level, only option E (commercial SDK) or an external evaluation would provide it.

## Ways to improve

Ordered by expected value for the cost. ✅ marks what is now implemented in the prototype.

1. **Measure on real phones.**
   - **Bona fide:** `shadow` mode during a pilot. `/v1/stats` gives the median and 10th percentile of the passive score per device, and `/metrics` the overall histogram.
   - **Attacks:** about 5 phone models (recent and older iPhone and Android, low-end included), each facing a matte print, a glossy print, another phone, a laptop screen and a replayed video. A small script replaying saved attack sessions (attacks only, kept with consent) would make this repeatable.
   - Choose the threshold at the lowest BPCER that rejects every attack in the set.
2. ✅ **Better use of the passive score.**
   - The median of 3 frames replaces "every frame above the threshold" (section 2 of the evidence).
   - In `both` mode, the frames of the head turn are scored too, with their own median: a screen shows its glare and edges best at an angle.
   - A minimum face size was considered and **dropped**: on LFW, face size has little effect on the score.
   - Still open: a separate threshold per phone model, if the pilot shows that some models score systematically lower.
3. **A harder challenge**, with no model.
   - Draw the direction among **four** (left, right, up, down), since pitch is already measured for enrolment. A single clip then passes 1 time in 4 instead of 1 in 2.
   - **Check the 3D geometry during the turn.** In a real turn, the near eye–nose distance shrinks while the far one grows, and the face box hardly moves. A flat screen tilted to fake the turn does not keep these ratios.
   - Check that the embedding stays close to the frontal one **during** the turn, not only before and after, so that the face cannot be swapped mid-gesture.
4. **Screen-light challenge ("colour flash").** The phone screen faces the person, close up. Flash a random sequence of colours on the screen, 2–3 frames each, and check that the face reflects the same sequence: a real face does, a frame or two later. A photo does not, and another screen emits its own light. This is cheap and needs no model or licence. Exposure varies by phone, so it must tolerate auto-exposure and low screen brightness. It is the most promising next prototype, and it is better suited to phones than to a tablet.
5. **A passive model with clear terms.**
   - **Fine-tune MiniFASNet** on data collected in the pilot (item 1). It stays small (0.43 M parameters), the weights become ours, and it learns our phones. Training code is in the original repository (Apache-2.0).
   - **Or evaluate a newer model**, such as a CDCN-style depth-supervised network, or one trained on larger datasets. Most public anti-spoofing datasets (CelebA-Spoof, OULU-NPU, SiW, …) are released for non-commercial research only, so their weights carry the same licence question. This must be checked for each one.
6. ✅ (partly) **Bind the phone, and make injection harder (threat 5).** MDM is not available on personal phones, so:
   - **Register each phone** when the person enrols it, with a **passkey** (WebAuthn) or a per-device key. Each face session is then tied to a proven device: the per-device limit becomes meaningful, and a stolen session token is useless elsewhere. Implemented in the prototype as a non-extractable WebCrypto key that signs a nonce per session, with per-device trust on top; still missing: binding the key to the person at phone enrolment, or a platform passkey with attestation.
   - **Reject desktop browsers and emulators** for clocking in, on the server (user agent, absence of touch, camera label) and in PHP. This is easy to bypass, but it removes the casual virtual-camera attack.
   - The colour flash (item 4) also works against injection: a pre-recorded or synthetic stream does not know the sequence, and an attacker must render the reflections in real time.
   - Location or network checks (site Wi-Fi, geofence) can be added in PHP, independently of the face.
7. ✅ **Rate limits and monitoring.**
   - Implemented: per-device and per-targeted-person lockout, counters, passive-score histograms, per-device statistics, security events.
   - Still open: a shared store for the counters, alerts (for example a burst of `spoof_suspected` on one site), and a person who reviews security events.
8. **Hardware** (option D) is out of reach from a browser. A native app could use the phone's own Face ID or fingerprint, but that only proves "the phone's owner", not "this employee" (see ADR 0001: a passkey covers that case better).
9. ✅ (partly) **Enrolment with more data**, linked to ADR 0001 (measurements in ADR 0001, section 5).
   - More photos help, with diminishing returns: for EdgeFace Base, false rejects go from 0.61 % with 1 photo to 0.38 % with 3 or 5, and 0.26 % with 10. Each extra template also gives an outsider more chances to match, so **the threshold must rise with the number of templates**.
   - The bigger gain is likely the **camera domain**: reference embeddings taken on the phone that will be used daily. After an admin enrolment, a first supervised session on the person's own phone can add phone embeddings.
   - ✅ **Template update** (implemented): after a high-confidence acceptance, the session embedding (mean of the frontal captures) is added to the person's **recent** embeddings. The enrolment embeddings are **anchors** and are never replaced automatically; identification compares against both. All conditions are required:
     - a head turn completed in the session (so not in `auto` without a gesture, nor in `passive`);
     - a score of at least the threshold + 0.2, and a lead of at least twice `FACE_UNLOCK_MARGIN` over the second candidate;
     - a similarity of at least the threshold + 0.2 to **an anchor**, not merely to a recent embedding, so that a profile cannot drift step by step toward another face;
     - at least 10 minutes since the last update for that person (`FACE_UNLOCK_UPDATE_INTERVAL_S`).

     At most 4 recent embeddings per person (`FACE_UNLOCK_UPDATE_RECENT`; 0 disables it), the oldest leaving first. This follows glasses, beards, ageing and a phone different from the enrolment device, at the cost of a slow-poisoning risk that the anchors, the margins and the spacing limit. An attacker who is accepted once can add at most one embedding every 10 minutes, and each one must still look like the enrolment. Each addition is logged as a security event and counted (`template_added`); an admin can erase a person's recent embeddings (`/v1/admin/*`). The prototype stores the whole gallery, anchors and recent embeddings, in a local redb file (`FACE_UNLOCK_DB`, pure Rust), written on every change and read back at start-up. It is in clear but readable by its owner only, and a database made with another model is refused. Production needs them in the application database, encrypted, under the same retention rules as the anchors.
   - The margin over the second candidate, the before/after fusion and multi-pose enrolment in a circle (front, then left, right, up and down in any order; up to 6 embeddings) are implemented. Their effect still has to be measured on real users.

## Follow-ups

- [ ] Pilot in `shadow` mode on the employees' phones; read `/v1/stats` per device after a few weeks.
- [ ] Attack set on about 5 phone models (matte print, glossy print, phone, laptop screen, video replay); plot the scores per mode and set `FACE_UNLOCK_PASSIVE_THRESHOLD`.
- [ ] Confirm the yaw and pitch directions on a real camera (`Dir::sign` and `LiveSession::direction` in `src/live.rs`). The circle fills whatever the sign, but a wrong sign would mislabel which direction an embedding belongs to.
- [ ] Give each admin their own credential (or have PHP call the admin API on behalf of a logged-in admin and log who), so that security events name the person who enrolled or deleted someone.
- [ ] Store recent embeddings with the anchors in production (encrypted, with their `model_id`), and set their retention in the data-protection impact assessment. Measure in the pilot how often updates happen and whether they reduce false rejects on the daily phone.
- [ ] Measure circle enrolment on phones during the pilot: time to fill, missing sectors, embeddings set aside (`cercle terminé` in the logs); adjust the pitch targets and the 20 s deadline.
- [ ] Ask Minivision about the MiniFASNet weights licence. In parallel, estimate the effort to fine-tune on pilot data.
- [ ] Prototype the screen-light challenge (improvement 4) and the four-direction challenge (improvement 3).
- [ ] Bind the device key to the person at phone enrolment, or move to a platform passkey (improvement 6); store device keys and trust in the application database.
- [ ] During the pilot, count how many sessions take the passive path, the spot-check outcomes and the revocations; check that trusted sessions keep a clear passive score.
- [ ] Move lockout counters and statistics to a shared store, and define alerts and the retention of security events.

## References

- Live session and modes: `README.md`, `src/live.rs` (repository root)
- Limits and monitoring: `src/limits.rs`, `src/metrics.rs`; device proof and trust: `src/device.rs`, `src/trust.rs`; admin API: `src/server.rs`, `docs/api.md`
- MiniFASNet port: `src/liveness.rs`; ONNX export: `tools/export_onnx.py --minifasnet-weights`
- Model sources, licences and checksums: `models/SOURCES.md`
- Silent-Face-Anti-Spoofing (MiniFASNet): <https://github.com/minivision-ai/Silent-Face-Anti-Spoofing>
- ISO/IEC 30107-3, *Biometric presentation attack detection, Part 3: Testing and reporting* (APCER and BPCER definitions)
