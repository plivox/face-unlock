# How it works

The session logic is in [src/live.rs](../src/live.rs): a pure state machine, tested without a camera. The messages are described in the [API reference](api.md#websocket-v1live).

## Protocol

The client sends a `hello` (site, device, mode), receives `ready`, then sends the camera's JPEG frames one by one, waiting for the `frame` reply to each before sending the next. The frame rate therefore adapts to the load, with no queue on the server. The server guides the person (`hint`, `progress`, `challenge`…) and ends with a `result`: `accepted` with the signed assertion, `rejected` with a reason, or `enrolled`.

Enrolment goes through the same WebSocket (`mode: "enroll"`), in demo mode or with the admin token in the `hello`. The caller can give its own ID for the person (`person_id`, for example an employee number): the assertion then carries it in `sub`.

## Identification (about 2 to 3 s)

1. **Framing:** a single face, of good quality, looking straight ahead (|yaw| ≤ 0.22).
2. **Before:** 2 frontal templates. Their mean yaw is the **reference**, because YuNet's landmarks have a bias of their own for each face: a frontal photo can give +0.17.
3. **Challenge:** **one** head movement, left or right at random, of at least 0.25 from the reference, **held for 0.3 s**, within 8 s. With `FACE_UNLOCK_CHALLENGE_STEPS=2` there are two movements, with a return to the centre in between. The second one adds almost nothing: a prepared video already had one chance in two of matching the order.
4. **After:** 1 frontal template.
5. **Decision:** the same person is recognised before and after the challenge, each time above the threshold, with a margin of 0.10 over the second candidate. Only the site's people are compared.

**Why yaw resists a photo:** yaw is the nose offset relative to the distance between the eyes. Tilting a printed photo compresses all of it, and that ratio barely changes: it takes a real 3D head. A **prepared video** of a person turning their head can still pass, despite the random order and the time limits. That is the job of passive liveness or of an infrared camera.

## Passive liveness

A small model (MiniFASNet) looks at each frontal frame and estimates the probability that it is a real face, not a photo or a filmed screen. It asks for no gesture and costs about 2 ms per frame. Four modes are chosen with `FACE_UNLOCK_LIVENESS`, or per session in the demo:

| Mode | Gesture asked | Accepted if |
|---|---|---|
| `challenge` (default) | a head movement | the movement is made |
| `shadow` | a head movement | the movement is made; the passive score is **measured without deciding** (log, `/metrics`) |
| `auto` | only if the passive score is doubtful | the median of the last 3 frontal frames reaches `FACE_UNLOCK_PASSIVE_THRESHOLD` (0.90); otherwise the head movement takes over |
| `passive` | never | the median of the last 3 frontal frames reaches the threshold (sliding window); otherwise `spoof_suspected` after 8 s |
| `both` | a head movement | the movement is made **and** the medians of the frontal frames and of the movement frames reach the threshold (a tilted screen shows its reflections) |

The decision uses a **median**, not each frame: on real faces (LFW), one frame in four falls below 0.90. Requiring three frames above let only 45 % through; the median of three lets 86 % through. `shadow` is for measuring the score on real phones before relying on it. See [ADR 0002](adr/0002-liveness.md).

The score is computed exactly as in the original repository, within 0.02, which the reference test checks. On its sample images: 0.23 and 0.002 for two photos of photos, 1.00 for a real person. **It still has to be measured with phone cameras** (`shadow` mode). The demo shows the score live, top left of the video: show it your face, then a photo of yourself on paper and on a phone, to see where to put the threshold. The weights' licence is not explicit: evaluation only, see [models/SOURCES.md](../models/SOURCES.md).

## Attempt limit

Every failed identification counts, including a session cut after a frontal capture. It counts for the **device** and for the **person recognised** in the frontal captures, before the decision. Beyond 5 failures per device, or 3 on the same person, within 15 minutes, the session is refused at once (`too_many_attempts`) until the oldest failures leave the window. The per-person lockout stops someone trying to clock in as a colleague from several phones. A success clears the failures of the device and of the recognised person, not those of other targeted people. The counters live in memory: a restart clears them.

## Monitoring

Each session end is counted by mode, liveness mode and outcome. The median passive score (frontal and during the movement) feeds a histogram, split between accepted and other sessions, and a per-device view (median and 10th percentile of the last 50 accepted sessions). Suspicious frames, lockouts and attempts on a locked device or person are logged as security events (target `face::security`), with the pseudonymous ID of the targeted person, never an image or a template. `/metrics` (Prometheus) holds no person ID. `/v1/stats` lists the current lockouts.

## Enrolment in a circle (50 s at most)

1. **Frontal:** 2 captures, at least 0.3 s apart, that must agree (yaw spread ≤ 0.06, pitch spread ≤ 0.04): the reference is taken with the head still. They set the reference for yaw and **pitch**. Pitch is the nose position between the eye line and the mouth line: about 0.5 when frontal, insensitive to roll.
2. **Circle:** the person turns their head in every direction, in any order. The circle has 12 sectors; when two consecutive frames go far enough, the arc between them fills (if it is under 90°). A quick turn fills everything, but an isolated outlier frame fills nothing. "Far enough" is measured from the reference: a yaw of 0.18 to the side (about 15°), a pitch of 0.04 up and 0.06 down, and a mix of both on the diagonals.
3. On the way, a **template** is taken for each position (left, right, up, down: within each one's quarter of the circle). It must look like the frontal captures: above the threshold it is kept; slightly below, it is dropped and the position stays to do; well below (under half the threshold), it is someone else and enrolment stops.
4. It ends when the circle is full. Otherwise, after 20 s, the person is enrolled with what they have, if at least 2 of the 4 positions are done. They are stored with up to 6 templates, which helps when they do not look straight at the screen.

The pitch thresholds come from a few webcam trials. The log gives, for each enrolment, the reference pose, each position done (amplitude, similarity) and the circle summary (filled sectors, missing sectors with the largest movement seen in each, positions, dropped templates, best similarity per position).

Throughout, the face must stay **alone and continuous**: the boxes of two consecutive frames must overlap. After 3 frames without a face, a jump of the box or a second face, the session goes back to framing, and gives up after 2 restarts (logged reason). A second face only counts if it is sharp (detection score of at least 0.8), large enough (35 % of the first) and not on the first: a raised head sometimes made the detector see a blurry ghost face. An identification lasts 30 s at most.

## Proven devices and trust

During identification the browser proves the device: it keeps a **non-extractable** ECDSA P-256 key (WebCrypto, in IndexedDB) and signs a random number sent by the service. A proven device is named by its key (`k-…`); copying its ID is useless. Each successful identification **with a head turn** raises the trust of the person + device pair: `new`, `known` (3 successes), then `trusted` (10 successes over 3 different days). For a person trusted on this device, in `challenge` mode, the session starts with the **passive score**: no gesture if it is clear, the movement if it is doubtful. About one session in five still asks for the movement (spot check). Trust is withdrawn on the first failure targeting the person from the device, on a suspicious frame, on the person's lockout, after 30 days without use, or by an administrator. The assertion says how liveness was checked (`liveness`: `head_turn` or `passive`), so that the application can require the movement for a sensitive action. Details in the [API reference](api.md#device-trust).

## Template update

After a safe identification (head turn done, score of at least the threshold + 0.2, a clear lead over the second candidate), the session's template is added to the person's **recent** templates: 4 at most, the oldest leaving, one every 10 minutes at most. The enrolment templates remain **anchors**: a new template must look like one of them (threshold + 0.2), not just like a recent one, so that the profile cannot drift towards another face. The profile thus follows small changes (glasses, beard, a different phone from the enrolment one). The result says what happened (`template_update`), each addition is logged as a security event, and the admin tab can clear a person's recent templates. They are stored with the rest of the gallery (`FACE_UNLOCK_DB`).

## Progress and logs

Each `frame` reply has a `progress` field: captures collected and needed, current movement, head back at the centre (`armed`), state of each enrolment position (`poses`), filled circle sectors (`coverage`), share of the pose held (`hold`), current turn (`turn`) and tilt (`tilt`). The server also sends `step_done` after a successful movement, and `pose_done` or `pose_skipped` during enrolment. Each session is logged when it ends with its outcome, the number of frames, the quality issues seen and the yaw range. No image or template is ever logged.
