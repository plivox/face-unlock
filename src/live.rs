//! Authentication or enrolment session over a stream of images.
//!
//! The state machine only sees observations (one per analysed image) and
//! returns events; it touches neither the network nor the models, so it
//! can be tested without a camera.
//!
//! Identification:
//!
//! 1. framing: a single face, frontal, of good quality;
//! 2. before: `before` frontal templates; their mean yaw is the reference
//!    (YuNet's landmarks have a bias specific to each face);
//! 3. challenge: `challenge_steps` head turn(s), in a random direction,
//!    held for `hold_s`; with two turns, back to centre between them;
//! 4. after: `after` frontal template(s);
//! 5. decision: the same person before and after, above the threshold, with a
//!    margin over the second candidate.
//!
//! Circle enrolment: two frontal captures, then the person turns their
//! head in every direction, in whatever order they like, until they fill
//! a circle of `enroll_sectors` sectors. A sector fills when the head
//! goes far enough in its direction (`enroll_turn_yaw` sideways, `enroll_pitch_up`
//! or `enroll_pitch` up and down, measured from the frontal position).
//! Along the way, a template is taken for each position (left, right,
//! up, down). At least `enroll_min_poses` are needed; after
//! `enroll_circle_timeout_s`, we enrol with what we have. Each template must
//! resemble the frontal captures: the same person from start to finish.
//!
//! Throughout, the face must stay alone and continuous (boxes that
//! overlap from one image to the next); otherwise the session returns to framing.
//!
//! The yaw (nose offset / distance between the eyes) barely changes
//! when a printed photo is tilted: the whole photo is compressed. It
//! takes a real 3D head to make it vary. A prepared video remains
//! possible: hence the random direction, the timeouts, and passive liveness.
//!
//! Passive liveness (MiniFASNet): one score per image, from 0 (photo, screen) to 1
//! (real face). A single image is noisy: the decision rests on the
//! **median** of several images. In `both` mode, the head-turn images
//! are scored too: a tilted screen shows its reflections. On LFW, neither the
//! face size (48 to 187 px) nor the yaw (up to 0.6) noticeably changes
//! a real face's score: a single threshold is enough.

use serde::{Deserialize, Serialize};

use crate::{
    gallery::Ranked,
    quality::ok_except_pose,
    recognizer::{dot, mean_embedding},
    yunet::iou,
};

/// How to prove that a real person is in front of the camera (identification).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LivenessMode {
    /// Head turn only (default).
    Challenge,
    /// Head turn only, but the passive score is computed and
    /// recorded (log, statistics) without ever deciding: to measure its
    /// distribution on real devices before relying on it.
    Shadow,
    /// Passive liveness first: if it is clear, no gesture; otherwise, head turn.
    Auto,
    /// Passive liveness only, no gesture.
    Passive,
    /// Head turn and passive liveness.
    Both,
}

impl std::str::FromStr for LivenessMode {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "challenge" => Ok(Self::Challenge),
            "shadow" => Ok(Self::Shadow),
            "auto" => Ok(Self::Auto),
            "passive" => Ok(Self::Passive),
            "both" => Ok(Self::Both),
            _ => Err(format!("mode de vivacité inconnu : {s} (challenge, shadow, auto, passive, both)")),
        }
    }
}

impl LivenessMode {
    /// The passive score is computed (to decide, or only to measure).
    pub fn uses_passive(self) -> bool {
        self != Self::Challenge
    }

    /// The passive score counts in the decision.
    pub fn decides_passive(self) -> bool {
        matches!(self, Self::Auto | Self::Passive | Self::Both)
    }

    /// The head-turn images are scored too.
    fn scores_turn(self) -> bool {
        matches!(self, Self::Both | Self::Shadow)
    }
}

/// Median (None if empty).
pub fn median(v: &[f32]) -> Option<f32> {
    let mut s = v.to_vec();
    s.sort_by(f32::total_cmp);
    let n = s.len();
    match n {
        0 => None,
        _ if n % 2 == 1 => Some(s[n / 2]),
        _ => Some((s[n / 2 - 1] + s[n / 2]) / 2.0),
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    pub threshold: f32,
    pub margin: f32,
    pub liveness: LivenessMode,
    /// Passive liveness score (probability of a real face) that the median
    /// of the frontal images must reach.
    pub passive_threshold: f32,
    /// Number of frontal images whose median decides (auto and passive modes).
    pub passive_frames: usize,
    /// Maximum |yaw| for a "frontal" image.
    pub frontal_yaw: f32,
    /// Rotation to reach, relative to the reference yaw, for the challenge.
    pub turn_yaw: f32,
    /// Maximum deviation from the reference to count as "back at centre".
    pub center_yaw: f32,
    /// How long a pose must be held.
    pub hold_s: f64,
    /// Number of challenge moves (1 or 2).
    pub challenge_steps: usize,
    pub before: usize,
    pub after: usize,
    pub step_timeout_s: f64,
    pub total_timeout_s: f64,
    // Guided enrolment.
    pub enroll_center: usize,
    pub enroll_spacing_s: f64,
    /// Movement that fills a circle sector: yaw sideways, pitch
    /// up (smaller: the nose rises less than it drops) and down.
    pub enroll_turn_yaw: f32,
    pub enroll_pitch: f32,
    pub enroll_pitch_up: f32,
    /// Circle sectors to fill.
    pub enroll_sectors: usize,
    /// Maximum spread between the enrolment frontal captures (yaw,
    /// pitch): the reference is taken with the head still.
    pub enroll_still_yaw: f32,
    pub enroll_still_pitch: f32,
    /// Maximum |yaw| for computing a turned-head template.
    pub enroll_max_yaw: f32,
    /// Time to fill the circle; after that, we enrol with what we have.
    pub enroll_circle_timeout_s: f64,
    /// Minimum number of (non-frontal) poses to complete.
    pub enroll_min_poses: usize,
    pub enroll_timeout_s: f64,
    /// Minimum overlap between the boxes of two successive images.
    pub min_iou: f32,
    /// Consecutive faceless images tolerated (a turned head can escape the detector).
    pub max_missing: u32,
    pub max_restarts: u32,
    // Template update after a confident identification.
    /// Recent templates kept per person (0: no update).
    pub update_recent: usize,
    /// Minimum identification score, and minimum similarity to the
    /// closest anchor, to add a recent template.
    pub update_min_score: f32,
    pub update_min_anchor: f32,
    /// Minimum delay between two additions for the same person.
    pub update_interval_s: f64,
}

impl Config {
    pub fn new(threshold: f32) -> Self {
        Self {
            threshold,
            margin: 0.10,
            liveness: LivenessMode::Challenge,
            passive_threshold: 0.90,
            passive_frames: 3,
            frontal_yaw: 0.22,
            turn_yaw: 0.25,
            center_yaw: 0.12,
            hold_s: 0.3,
            challenge_steps: 1,
            before: 2,
            after: 1,
            step_timeout_s: 8.0,
            total_timeout_s: 30.0,
            enroll_center: 2,
            enroll_spacing_s: 0.3,
            enroll_turn_yaw: 0.18,
            enroll_pitch: 0.06,
            enroll_pitch_up: 0.04,
            enroll_sectors: 12,
            enroll_still_yaw: 0.06,
            enroll_still_pitch: 0.04,
            enroll_max_yaw: 0.6,
            enroll_circle_timeout_s: 20.0,
            enroll_min_poses: 2,
            enroll_timeout_s: 50.0,
            min_iou: 0.2,
            max_missing: 3,
            max_restarts: 2,
            update_recent: 4,
            update_min_score: threshold + 0.2,
            update_min_anchor: threshold + 0.2,
            update_interval_s: 600.0,
        }
    }

    pub fn timeout_for(&self, mode: &Mode) -> f64 {
        match mode {
            Mode::Identify => self.total_timeout_s,
            Mode::Enroll { .. } => self.enroll_timeout_s,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Dir {
    /// Towards the person's left (the right of the raw camera image).
    Left,
    Right,
}

impl Dir {
    /// Sign of the expected yaw (see `quality::pose`).
    pub fn sign(self) -> f32 {
        match self {
            Dir::Left => 1.0,
            Dir::Right => -1.0,
        }
    }

    pub fn opposite(self) -> Dir {
        match self {
            Dir::Left => Dir::Right,
            Dir::Right => Dir::Left,
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Dir::Left => "Tournez la tête vers la gauche",
            Dir::Right => "Tournez la tête vers la droite",
        }
    }
}

/// Guided enrolment poses, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Pose {
    Left,
    Right,
    Up,
    Down,
}

pub const POSES: [Pose; 4] = [Pose::Left, Pose::Right, Pose::Up, Pose::Down];

impl Pose {
    /// Direction on screen (degrees, clockwise from the right). The video
    /// is mirrored: the person's left is on the left of the screen.
    fn angle(self) -> f32 {
        match self {
            Pose::Right => 0.0,
            Pose::Down => 90.0,
            Pose::Left => 180.0,
            Pose::Up => 270.0,
        }
    }
}

/// Angular difference between two directions, in degrees (0 to 180).
fn angle_diff(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

/// A screen direction, in words, for the instruction.
fn direction_text(angle: f32) -> &'static str {
    const NAMES: [&str; 8] = [
        "vers la droite",
        "en bas à droite",
        "vers le bas",
        "en bas à gauche",
        "vers la gauche",
        "en haut à gauche",
        "vers le haut",
        "en haut à droite",
    ];
    NAMES[((angle / 45.0).round() as usize) % 8]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PoseStatus {
    Pending,
    Active,
    Done,
    Skipped,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PoseState {
    pub pose: Pose,
    pub status: PoseStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Identify,
    Enroll { name: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Framing,
    Before,
    Challenge,
    After,
    Poses,
    Done,
}

/// What the analysis of an image saw.
#[derive(Debug, Clone, Default)]
pub struct Observation {
    /// Seconds since the start of the session.
    pub t: f64,
    pub faces: usize,
    pub bbox: Option<[f32; 4]>,
    pub yaw: Option<f32>,
    pub pitch: Option<f32>,
    pub quality_ok: bool,
    pub issues: Vec<&'static str>,
    pub embedding: Option<Vec<f32>>,
    /// Passive liveness of this image, if it was computed.
    pub liveness: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RejectReason {
    Timeout,
    LivenessFailed,
    Inconsistent,
    NotRecognized,
    Ambiguous,
    EmptyGallery,
    PosesIncomplete,
    /// Passive liveness sees a photo or a screen.
    SpoofSuspected,
    /// Too many recent failures for this device or this person (decided by the server).
    TooManyAttempts,
}

impl RejectReason {
    pub fn text(self) -> &'static str {
        match self {
            RejectReason::Timeout => "Temps écoulé. Utilisez votre code PIN ou réessayez.",
            RejectReason::LivenessFailed => "Le mouvement n'a pas été reconnu. Utilisez votre code PIN ou réessayez.",
            RejectReason::Inconsistent => "Le visage a changé pendant la vérification. Recommencez.",
            RejectReason::NotRecognized => "Visage non reconnu. Utilisez votre code PIN.",
            RejectReason::Ambiguous => "Reconnaissance incertaine. Utilisez votre code PIN.",
            RejectReason::EmptyGallery => "Personne n'est enrôlé sur ce site.",
            RejectReason::PosesIncomplete => "Pas assez de positions capturées. Recommencez, face à la lumière.",
            RejectReason::SpoofSuspected => "Image suspecte (photo ou écran ?). Utilisez votre code PIN.",
            RejectReason::TooManyAttempts => "Trop d'essais. Utilisez votre code PIN ou réessayez plus tard.",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// A challenge move begins.
    Challenge { step: usize, dir: Dir },
    /// A challenge move succeeded.
    StepDone { step: usize },
    /// Enrolment: a pose is requested, succeeded or skipped.
    PoseDone { pose: Pose },
    PoseSkipped { pose: Pose },
    /// `embedding`: mean of the frontal captures (before and after), the one that was compared.
    Accepted { best: Ranked, second_score: Option<f32>, before_score: f32, after_score: f32, embedding: Vec<f32> },
    Rejected(RejectReason),
    Enrolled { embeddings: Vec<Vec<f32>>, poses: Vec<Pose> },
}

/// Where the session stands, for display.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Progress {
    /// Frontal templates collected / needed.
    pub captures: usize,
    pub needed: usize,
    /// Challenge: current move, number of moves, direction, head back at centre.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steps: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dir: Option<Dir>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub armed: Option<bool>,
    /// Enrolment: state of each pose.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub poses: Option<Vec<PoseState>>,
    /// Fraction of the pose held (0 to 1), during the challenge or a pose.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold: Option<f32>,
    /// Enrolment: circle sectors filled (the first on the right, then
    /// clockwise on screen).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coverage: Option<Vec<bool>>,
    /// Current rotation relative to the reference (yaw, pitch).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tilt: Option<f32>,
    /// Passive liveness: lowest score of the frontal images kept, and
    /// deciding median (the last `passive_frames` in auto and passive).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub passive_min: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub passive_median: Option<f32>,
    /// Median of the head-turn images (both and shadow modes).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub passive_turn: Option<f32>,
}

pub struct LiveSession {
    pub mode: Mode,
    pub cfg: Config,
    pub phase: Phase,
    steps: Vec<Dir>,
    step: usize,
    /// Head back at centre: the current move can begin.
    armed: bool,
    hold_since: Option<f64>,
    phase_started: f64,
    last_t: f64,
    last_turn: Option<f32>,
    last_tilt: Option<f32>,
    baseline_yaw: f32,
    baseline_pitch: f32,
    before_poses: Vec<(f32, f32)>,
    last_bbox: Option<[f32; 4]>,
    missing: u32,
    restarts: u32,
    before: Vec<Vec<f32>>,
    after: Vec<Vec<f32>>,
    /// Passive liveness of the frontal images (before, then after).
    passive: Vec<f32>,
    /// Passive liveness of the head-turn images.
    passive_turn: Vec<f32>,
    /// The person recognised on the frontal captures, before any decision:
    /// to count failures per person.
    candidate: Option<String>,
    before_started: Option<f64>,
    last_capture_t: f64,
    // Guided enrolment.
    poses: Vec<PoseState>,
    pose_embeddings: Vec<Vec<f32>>,
    /// Circle sectors already filled.
    coverage: Vec<bool>,
    /// Direction of the previous image, if it went far enough.
    last_point: Option<f32>,
    /// For the log: largest movement seen in each sector.
    sector_max: Vec<f32>,
    /// For the log: discarded templates, best similarity per position.
    mismatch: u32,
    best_sim: [f32; 4],
    /// People for whom the device is trusted: if one of them is
    /// recognised, the passive score goes first (see `relax_for`).
    passive_for: Vec<String>,
    /// Latest instruction to display.
    pub hint: Option<String>,
}

impl LiveSession {
    /// `left_first`: drawn at random by the caller.
    pub fn new(mode: Mode, cfg: Config, left_first: bool) -> Self {
        let first = if left_first { Dir::Left } else { Dir::Right };
        let steps = (0..cfg.challenge_steps.clamp(1, 2)).map(|i| if i == 0 { first } else { first.opposite() }).collect();
        Self {
            mode,
            cfg,
            phase: Phase::Framing,
            steps,
            step: 0,
            armed: false,
            hold_since: None,
            phase_started: 0.0,
            last_t: 0.0,
            last_turn: None,
            last_tilt: None,
            baseline_yaw: 0.0,
            baseline_pitch: 0.0,
            before_poses: Vec::new(),
            last_bbox: None,
            missing: 0,
            restarts: 0,
            before: Vec::new(),
            after: Vec::new(),
            passive: Vec::new(),
            passive_turn: Vec::new(),
            candidate: None,
            before_started: None,
            last_capture_t: f64::NEG_INFINITY,
            poses: POSES.iter().map(|&pose| PoseState { pose, status: PoseStatus::Pending }).collect(),
            pose_embeddings: Vec::new(),
            coverage: Vec::new(),
            last_point: None,
            sector_max: Vec::new(),
            mismatch: 0,
            best_sim: [f32::NEG_INFINITY; 4],
            passive_for: Vec::new(),
            hint: None,
        }
    }

    fn enrolling(&self) -> bool {
        matches!(self.mode, Mode::Enroll { .. })
    }

    /// Trusted device for these people (decided by the server, never
    /// by the client): in `challenge` mode, if one of them is recognised on
    /// the frontal captures, the session behaves as in `auto`: no gesture
    /// if the passive score median is clear, the head turn otherwise.
    pub fn relax_for(&mut self, people: Vec<String>) {
        if !self.enrolling() && self.cfg.liveness == LivenessMode::Challenge {
            self.passive_for = people;
        }
    }

    /// Does the recognised person get the passive score first?
    fn relaxed(&self) -> bool {
        self.candidate.as_ref().is_some_and(|c| self.passive_for.contains(c))
    }

    /// Is the passive score computed (mode, or trusted device)?
    fn scores_passive(&self) -> bool {
        self.cfg.liveness.uses_passive() || !self.passive_for.is_empty()
    }

    /// Should passive liveness be computed for the next image?
    pub fn wants_liveness(&self) -> bool {
        !self.enrolling()
            && self.scores_passive()
            && match self.phase {
                Phase::Framing | Phase::Before | Phase::After => true,
                Phase::Challenge => self.cfg.liveness.scores_turn(),
                _ => false,
            }
    }

    /// Median of the last `passive_frames` frontal images (None while too few).
    fn passive_window(&self) -> Option<f32> {
        let n = self.cfg.passive_frames.max(1);
        (self.passive.len() >= n).then(|| median(&self.passive[self.passive.len() - n..])).flatten()
    }

    /// The person recognised on the frontal captures, if any.
    pub fn candidate(&self) -> Option<&str> {
        self.candidate.as_deref()
    }

    /// Passive score medians: frontal images, head-turn images.
    pub fn passive_summary(&self) -> (Option<f32>, Option<f32>) {
        (median(&self.passive), median(&self.passive_turn))
    }


    /// Should the next image's template be computed, and up to what yaw?
    pub fn embed_max_yaw(&self) -> Option<f32> {
        match self.phase {
            Phase::Framing | Phase::Before | Phase::After => Some(self.cfg.frontal_yaw),
            // In the circle: only near a position that still has no template.
            Phase::Poses if self.near_missing_pose(0.8).is_some() => Some(self.cfg.enroll_max_yaw),
            _ => None,
        }
    }

    pub fn progress(&self) -> Progress {
        let (captures, needed) = match self.phase {
            Phase::After | Phase::Done if !self.enrolling() => (self.after.len(), self.cfg.after),
            _ if self.enrolling() => (self.before.len(), self.cfg.enroll_center),
            _ => (self.before.len(), self.cfg.before),
        };
        let hold = self.hold_since.map(|s| ((self.last_t - s) / self.cfg.hold_s).min(1.0) as f32);
        let mut p = Progress {
            captures, needed, step: None, steps: None, dir: None, armed: None, poses: None,
            hold: None, coverage: None, turn: None, tilt: None,
            passive_min: self.passive.iter().copied().reduce(f32::min),
            passive_median: match self.cfg.liveness {
                LivenessMode::Auto | LivenessMode::Passive => self.passive_window(),
                _ if !self.passive_for.is_empty() => self.passive_window(),
                _ => median(&self.passive),
            },
            passive_turn: median(&self.passive_turn),
        };
        if self.phase == Phase::Challenge {
            p.step = Some(self.step);
            p.steps = Some(self.steps.len());
            p.dir = Some(self.steps[self.step]);
            p.armed = Some(self.armed);
            p.hold = Some(hold.unwrap_or(0.0));
        }
        if self.enrolling() {
            p.poses = Some(self.poses.clone());
            if self.phase == Phase::Poses {
                p.coverage = Some(self.coverage.clone());
            }
        }
        if matches!(self.phase, Phase::Challenge | Phase::After | Phase::Poses) {
            p.turn = self.last_turn;
            p.tilt = self.last_tilt;
        }
        p
    }

    /// Processes an image. `identify` compares a template with the site's people.
    pub fn step(&mut self, obs: Observation, identify: &dyn Fn(&[f32]) -> Vec<Ranked>) -> Vec<Event> {
        if self.phase == Phase::Done {
            return Vec::new();
        }
        self.last_t = obs.t;
        if obs.t > self.cfg.timeout_for(&self.mode) {
            return self.finish(Event::Rejected(RejectReason::Timeout));
        }
        if let Some(ev) = self.check_continuity(&obs) {
            return ev;
        }
        self.hint = None;
        self.last_turn = obs.yaw.map(|y| y - self.baseline_yaw);
        self.last_tilt = obs.pitch.map(|p| p - self.baseline_pitch);

        match self.phase {
            Phase::Framing | Phase::Before => self.collect_before(&obs, identify),
            Phase::Challenge => self.challenge(&obs),
            Phase::After => {
                if obs.t - self.phase_started > self.cfg.step_timeout_s {
                    return self.finish(Event::Rejected(RejectReason::LivenessFailed));
                }
                let Some(e) = self.frontal_embedding(&obs) else { return Vec::new() };
                self.after.push(e);
                if self.cfg.liveness.uses_passive() {
                    self.passive.push(obs.liveness.unwrap_or(0.0));
                }
                if self.after.len() >= self.cfg.after {
                    let ev = self.decide(identify);
                    return self.finish(ev);
                }
                self.hint = Some("Parfait, ne bougez pas…".into());
                Vec::new()
            }
            Phase::Poses => self.enroll_circle(&obs),
            Phase::Done => Vec::new(),
        }
    }

    /// The frontal captures agree: the reference is taken with the head still.
    fn still(&self) -> bool {
        let spread = |f: fn(&(f32, f32)) -> f32| {
            let v = self.before_poses.iter().map(f);
            v.clone().fold(f32::NEG_INFINITY, f32::max) - v.fold(f32::INFINITY, f32::min)
        };
        spread(|p| p.0) <= self.cfg.enroll_still_yaw && spread(|p| p.1) <= self.cfg.enroll_still_pitch
    }

    fn collect_before(&mut self, obs: &Observation, identify: &dyn Fn(&[f32]) -> Vec<Ranked>) -> Vec<Event> {
        let Some(e) = self.frontal_embedding(obs) else { return Vec::new() };
        self.phase = Phase::Before;
        self.before_started.get_or_insert(obs.t);
        self.hint = Some("Ne bougez pas…".into());
        if !self.enrolling() && self.scores_passive() {
            self.passive.push(obs.liveness.unwrap_or(0.0));
        }
        let (needed, spacing) = if self.enrolling() {
            (self.cfg.enroll_center, self.cfg.enroll_spacing_s)
        } else {
            (self.cfg.before, 0.0)
        };
        if obs.t - self.last_capture_t >= spacing {
            self.last_capture_t = obs.t;
            self.before.push(e);
            self.before_poses.push((obs.yaw.unwrap_or(0.0), obs.pitch.unwrap_or(0.5)));
            // While waiting for passive liveness: keep the most recent captures.
            if self.before.len() > needed {
                self.before.remove(0);
                self.before_poses.remove(0);
            }
        }
        if self.before.len() < needed {
            return Vec::new();
        }
        if self.enrolling() && !self.still() {
            // The head was still moving: wait for a new capture.
            self.before.remove(0);
            self.before_poses.remove(0);
            return Vec::new();
        }
        if !self.enrolling() && self.candidate.is_none() {
            self.candidate = identify(&mean_embedding(&self.before))
                .into_iter()
                .next()
                .filter(|r| r.score >= self.cfg.threshold)
                .map(|r| r.person_id);
        }

        if !self.enrolling() && (matches!(self.cfg.liveness, LivenessMode::Auto | LivenessMode::Passive) || self.relaxed()) {
            // The median of several images decides: a single doubtful image is not enough.
            let Some(score) = self.passive_window() else { return Vec::new() };
            if score >= self.cfg.passive_threshold {
                // Clear passive liveness: no gesture to request.
                self.after = self.before.clone();
                let ev = self.decide(identify);
                return self.finish(ev);
            }
            if self.cfg.liveness == LivenessMode::Passive {
                // Not clear yet: the window slides, until the timeout.
                if obs.t - self.before_started.unwrap_or(obs.t) > self.cfg.step_timeout_s {
                    return self.finish(Event::Rejected(RejectReason::SpoofSuspected));
                }
                self.hint = Some("Restez face à la caméra…".into());
                return Vec::new();
            }
            // auto, doubtful score: the head turn takes over.
        }

        // Reference: this person's pose when looking at the tablet.
        let n = self.before_poses.len() as f32;
        self.baseline_yaw = self.before_poses.iter().map(|p| p.0).sum::<f32>() / n;
        self.baseline_pitch = self.before_poses.iter().map(|p| p.1).sum::<f32>() / n;
        tracing::info!(yaw = self.baseline_yaw, pitch = self.baseline_pitch, "position de référence");
        self.last_turn = obs.yaw.map(|y| y - self.baseline_yaw);
        self.last_tilt = obs.pitch.map(|p| p - self.baseline_pitch);
        self.hold_since = None;
        self.phase_started = obs.t;
        self.hint = None;
        if self.enrolling() {
            self.phase = Phase::Poses;
            self.coverage = vec![false; self.cfg.enroll_sectors.max(4)];
            self.sector_max = vec![0.0; self.coverage.len()];
            self.hint = Some("Tournez lentement la tête pour remplir le cercle".into());
            return Vec::new();
        }
        self.phase = Phase::Challenge;
        self.step = 0;
        self.armed = true;
        vec![Event::Challenge { step: 0, dir: self.steps[0] }]
    }

    fn challenge(&mut self, obs: &Observation) -> Vec<Event> {
        if let Some(score) = obs.liveness
            && obs.bbox.is_some()
            && ok_except_pose(&obs.issues)
        {
            self.passive_turn.push(score);
        }
        if obs.t - self.phase_started > self.cfg.step_timeout_s {
            return self.finish(Event::Rejected(RejectReason::LivenessFailed));
        }
        let turn = self.last_turn;
        if !self.armed {
            // Between two moves: face the tablet again before turning the other way.
            if turn.is_some_and(|d| d.abs() <= self.cfg.center_yaw) {
                self.armed = true;
                self.phase_started = obs.t;
                return vec![Event::Challenge { step: self.step, dir: self.steps[self.step] }];
            }
            self.hint = Some("Revenez face à l'écran".into());
            return Vec::new();
        }

        let dir = self.steps[self.step];
        if !turn.is_some_and(|d| d * dir.sign() >= self.cfg.turn_yaw) {
            self.hold_since = None;
            self.hint = Some(dir.text().into());
            return Vec::new();
        }
        let since = *self.hold_since.get_or_insert(obs.t);
        if obs.t - since < self.cfg.hold_s {
            self.hint = Some("Tenez la pose…".into());
            return Vec::new();
        }

        let done = Event::StepDone { step: self.step };
        self.step += 1;
        self.hold_since = None;
        self.phase_started = obs.t;
        if self.step < self.steps.len() {
            self.armed = false;
            self.hint = Some("Revenez face à l'écran".into());
        } else {
            self.phase = Phase::After;
            self.hint = Some("Regardez à nouveau l'écran".into());
        }
        vec![done]
    }

    /// Direction of the head on screen (degrees) and amplitude, 1 being the
    /// requested movement in that direction.
    fn direction(&self) -> Option<(f32, f32)> {
        let (d_yaw, d_pitch) = (self.last_turn?, self.last_tilt?);
        let x = -d_yaw / self.cfg.enroll_turn_yaw;
        // Chin up: the nose rises towards the eyes (pitch decreases).
        let y = d_pitch / if d_pitch < 0.0 { self.cfg.enroll_pitch_up } else { self.cfg.enroll_pitch };
        Some((y.atan2(x).to_degrees().rem_euclid(360.0), x.hypot(y)))
    }

    /// The position without a template that the head is turned towards (in its
    /// quarter circle), far enough.
    fn near_missing_pose(&self, min_amount: f32) -> Option<usize> {
        let (angle, amount) = self.direction()?;
        if amount < min_amount {
            return None;
        }
        self.poses
            .iter()
            .position(|p| p.status != PoseStatus::Done && angle_diff(angle, p.pose.angle()) <= 45.0)
    }

    fn enroll_circle(&mut self, obs: &Observation) -> Vec<Event> {
        let n = self.coverage.len();
        if obs.t - self.phase_started > self.cfg.enroll_circle_timeout_s {
            return self.finish_circle();
        }
        let Some((angle, amount)) = self.direction() else { return Vec::new() };
        let good = ok_except_pose(&obs.issues);
        if !good {
            self.last_point = None;
            self.hint = Some(issue_hint(&obs.issues).into());
            return Vec::new();
        }
        let here = self.sector_of(angle);
        self.sector_max[here] = self.sector_max[here].max(amount);

        // Two consecutive images far enough out: the arc between them is filled (the
        // head travelled it). A single image, possibly an outlier, fills nothing.
        if amount >= 1.0 {
            if let Some(prev) = self.last_point
                && angle_diff(prev, angle) <= 90.0
            {
                self.fill_arc(prev, angle);
            }
            self.last_point = Some(angle);
        } else {
            self.last_point = None;
        }

        let mut events = Vec::new();
        // One template per position, taken along the way.
        if let (Some(i), Some(e)) = (self.near_missing_pose(1.0), obs.embedding.as_ref()) {
            // A raised or turned head looks less like its frontal view: below
            // the threshold, the template is not kept; everything stops only if
            // it is clearly someone else.
            let sim = dot(e, &mean_embedding(&self.before));
            self.best_sim[i] = self.best_sim[i].max(sim);
            if sim < self.cfg.threshold / 2.0 {
                return self.finish(Event::Rejected(RejectReason::Inconsistent));
            }
            if sim >= self.cfg.threshold {
                let pose = self.poses[i].pose;
                tracing::info!(?pose, amount = format!("{amount:.2}"), sim = format!("{sim:.3}"), "position réussie");
                self.pose_embeddings.push(e.clone());
                self.poses[i].status = PoseStatus::Done;
                events.push(Event::PoseDone { pose });
            } else {
                self.mismatch += 1;
            }
        }

        let filled = self.coverage.iter().filter(|&&c| c).count();
        let poses_done = self.poses.iter().filter(|p| p.status == PoseStatus::Done).count();
        if filled == n && (poses_done == self.poses.len() || poses_done >= self.cfg.enroll_min_poses) {
            events.extend(self.finish_circle());
            return events;
        }
        // Instruction: towards the empty sector closest to the head.
        let step = 360.0 / n as f32;
        let nearest = (0..n)
            .filter(|&i| !self.coverage[i])
            .min_by(|&a, &b| angle_diff(a as f32 * step, angle).total_cmp(&angle_diff(b as f32 * step, angle)));
        self.hint = Some(match nearest {
            None => "Encore un peu plus loin…".into(),
            Some(_) if filled == 0 => "Tournez lentement la tête pour remplir le cercle".into(),
            Some(i) => format!("Continuez {}", direction_text(i as f32 * step)),
        });
        events
    }

    fn sector_of(&self, angle: f32) -> usize {
        let n = self.coverage.len();
        (angle / (360.0 / n as f32)).round() as usize % n
    }

    /// Fills the sectors from `from` to `to`, by the shortest path.
    fn fill_arc(&mut self, from: f32, to: f32) {
        let delta = (to - from + 540.0).rem_euclid(360.0) - 180.0;
        let half_sector = 180.0 / self.coverage.len() as f32;
        let steps = (delta.abs() / half_sector).ceil() as usize + 1;
        for k in 0..=steps {
            let a = (from + delta * k as f32 / steps as f32).rem_euclid(360.0);
            let i = self.sector_of(a);
            self.coverage[i] = true;
        }
    }

    fn finish_circle(&mut self) -> Vec<Event> {
        let filled = self.coverage.iter().filter(|&&c| c).count();
        let mut events = Vec::new();
        for p in &mut self.poses {
            if p.status != PoseStatus::Done {
                p.status = PoseStatus::Skipped;
                events.push(Event::PoseSkipped { pose: p.pose });
            }
        }
        let done: Vec<Pose> = self.poses.iter().filter(|p| p.status == PoseStatus::Done).map(|p| p.pose).collect();
        let sims: Vec<String> = self.best_sim.iter().map(|s| if s.is_finite() { format!("{s:.3}") } else { "-".into() }).collect();
        // Empty sectors: screen direction (0° = right, 90° = down) and largest movement seen.
        let step = 360.0 / self.coverage.len() as f32;
        let missing: Vec<String> = (0..self.coverage.len())
            .filter(|&i| !self.coverage[i])
            .map(|i| format!("{:.0}°:{:.2}", i as f32 * step, self.sector_max[i]))
            .collect();
        tracing::info!(
            filled = format!("{filled}/{}", self.coverage.len()),
            missing = missing.join(" "),
            ?done,
            mismatch = self.mismatch,
            best_sim = sims.join(" "),
            "cercle terminé"
        );
        if done.len() < self.cfg.enroll_min_poses {
            events.push(self.finish(Event::Rejected(RejectReason::PosesIncomplete)).remove(0));
            return events;
        }
        let mut embeddings = std::mem::take(&mut self.before);
        embeddings.append(&mut self.pose_embeddings);
        events.extend(self.finish(Event::Enrolled { embeddings, poses: done }));
        events
    }

    /// A single face that does not jump from one image to the next. Outside framing,
    /// a break makes the session start over.
    fn check_continuity(&mut self, obs: &Observation) -> Option<Vec<Event>> {
        let tracking = !matches!(self.phase, Phase::Framing);
        if obs.faces > 1 {
            self.hint = Some("Une seule personne devant la caméra".into());
            return Some(if tracking { self.restart("deux visages") } else { Vec::new() });
        }
        let Some(bbox) = obs.bbox else {
            self.missing += 1;
            self.hint = Some("Placez votre visage dans le cadre".into());
            if tracking && self.missing > self.cfg.max_missing {
                return Some(self.restart("visage perdu"));
            }
            return Some(Vec::new());
        };
        self.missing = 0;
        let overlap = self.last_bbox.map(|last| iou(&last, &bbox));
        self.last_bbox = Some(bbox);
        if tracking && overlap.is_some_and(|o| o < self.cfg.min_iou) {
            tracing::info!(iou = overlap, "cadre du visage qui saute");
            return Some(self.restart("cadre qui saute"));
        }
        None
    }

    fn restart(&mut self, why: &str) -> Vec<Event> {
        self.restarts += 1;
        tracing::info!(why, phase = ?self.phase, restarts = self.restarts, "session reprise au début");
        if self.restarts > self.cfg.max_restarts {
            return self.finish(Event::Rejected(RejectReason::Inconsistent));
        }
        let (mode, cfg, restarts) = (self.mode.clone(), self.cfg.clone(), self.restarts);
        let left_first = self.steps[0] == Dir::Left;
        let candidate = self.candidate.take();
        *self = Self::new(mode, cfg, left_first);
        self.restarts = restarts;
        self.candidate = candidate;
        self.hint = Some("On recommence : restez seul, face à l'écran".into());
        Vec::new()
    }

    fn frontal_embedding(&mut self, obs: &Observation) -> Option<Vec<f32>> {
        if !obs.quality_ok {
            self.hint = Some(issue_hint(&obs.issues).into());
            return None;
        }
        if obs.yaw.is_none_or(|y| y.abs() > self.cfg.frontal_yaw) {
            self.hint = Some("Regardez l'écran".into());
            return None;
        }
        obs.embedding.clone()
    }

    fn decide(&self, identify: &dyn Fn(&[f32]) -> Vec<Ranked>) -> Event {
        if self.cfg.liveness == LivenessMode::Both {
            let front_ok = median(&self.passive).is_some_and(|m| m >= self.cfg.passive_threshold);
            // The head turn counts if it was scored on at least two images.
            let turn_ok = self.passive_turn.len() < 2
                || median(&self.passive_turn).is_some_and(|m| m >= self.cfg.passive_threshold);
            if !front_ok || !turn_ok {
                return Event::Rejected(RejectReason::SpoofSuspected);
            }
        }
        let all: Vec<Vec<f32>> = self.before.iter().chain(&self.after).cloned().collect();
        let embedding = mean_embedding(&all);
        let ranked = identify(&embedding);
        let Some(best) = ranked.first().cloned() else {
            return Event::Rejected(RejectReason::EmptyGallery);
        };
        let second_score = ranked.get(1).map(|r| r.score);

        // The same person before and after the challenge.
        let (mb, ma) = (mean_embedding(&self.before), mean_embedding(&self.after));
        let score_of = |e: &[f32]| identify(e).into_iter().find(|r| r.person_id == best.person_id).map_or(-1.0, |r| r.score);
        let (before_score, after_score) = (score_of(&mb), score_of(&ma));
        let top_before = identify(&mb).first().map(|r| r.person_id.clone());
        let top_after = identify(&ma).first().map(|r| r.person_id.clone());
        if top_before.as_deref() != Some(&best.person_id)
            || top_after.as_deref() != Some(&best.person_id)
            || dot(&mb, &ma) < self.cfg.threshold
        {
            return Event::Rejected(RejectReason::Inconsistent);
        }
        if best.score < self.cfg.threshold || before_score < self.cfg.threshold || after_score < self.cfg.threshold {
            return Event::Rejected(RejectReason::NotRecognized);
        }
        if second_score.is_some_and(|s| best.score - s < self.cfg.margin) {
            return Event::Rejected(RejectReason::Ambiguous);
        }
        Event::Accepted { best, second_score, before_score, after_score, embedding }
    }

    fn finish(&mut self, ev: Event) -> Vec<Event> {
        self.phase = Phase::Done;
        self.hold_since = None;
        vec![ev]
    }
}

pub fn issue_hint(issues: &[&str]) -> &'static str {
    match issues.iter().copied().find(|i| *i != "not_frontal").or(issues.first().copied()) {
        Some("too_small") => "Approchez-vous",
        Some("low_confidence") => "Placez votre visage au centre",
        Some("blurry") => "Restez immobile",
        Some("too_dark") => "Trop sombre : éclairez votre visage",
        Some("too_bright") => "Trop de lumière",
        Some("not_frontal") => "Regardez l'écran",
        Some("tilted") => "Tenez la tête droite",
        _ => "Regardez l'écran",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recognizer::normalize;

    const ALICE: [f32; 3] = [1.0, 0.0, 0.0];
    const BOB: [f32; 3] = [0.0, 1.0, 0.0];
    const PITCH: f32 = 0.45;

    fn gallery<'a>(people: &'a [(&'a str, [f32; 3])]) -> impl Fn(&[f32]) -> Vec<Ranked> + 'a {
        move |e| {
            let mut r: Vec<Ranked> = people
                .iter()
                .map(|(n, v)| Ranked { person_id: n.to_string(), name: n.to_string(), score: dot(&normalize(v), e) })
                .collect();
            r.sort_by(|a, b| b.score.total_cmp(&a.score));
            r
        }
    }

    struct Feed {
        t: f64,
        bbox: [f32; 4],
        /// Passive liveness of each image.
        live: Option<f32>,
    }

    impl Feed {
        fn new() -> Self {
            Self { t: 0.0, bbox: [100.0, 100.0, 120.0, 150.0], live: None }
        }
        fn pose(&mut self, yaw: f32, pitch: f32, emb: Option<[f32; 3]>) -> Observation {
            self.t += 0.1;
            Observation {
                t: self.t,
                faces: 1,
                bbox: Some(self.bbox),
                yaw: Some(yaw),
                pitch: Some(pitch),
                quality_ok: yaw.abs() <= 0.35,
                issues: if yaw.abs() > 0.35 { vec!["not_frontal"] } else { vec![] },
                embedding: emb.map(|v| normalize(&v)),
                liveness: self.live,
            }
        }
        fn frame(&mut self, yaw: f32, emb: Option<[f32; 3]>) -> Observation {
            self.pose(yaw, PITCH, emb)
        }
        /// `n` images with the same yaw.
        fn hold(&mut self, n: usize, yaw: f32) -> Vec<Observation> {
            (0..n).map(|_| self.frame(yaw, None)).collect()
        }
    }

    fn run(s: &mut LiveSession, frames: Vec<Observation>, g: &dyn Fn(&[f32]) -> Vec<Ranked>) -> Vec<Event> {
        frames.into_iter().flat_map(|o| s.step(o, g)).collect()
    }

    fn identify(steps: usize) -> LiveSession {
        let mut cfg = Config::new(0.4);
        cfg.challenge_steps = steps;
        LiveSession::new(Mode::Identify, cfg, true)
    }

    /// Reference yaw `base`, a left turn held for 0.4 s, then frontal.
    fn happy_path(f: &mut Feed, base: f32, who: [f32; 3], after: [f32; 3]) -> Vec<Observation> {
        let mut v = vec![f.frame(base, Some(who)), f.frame(base, Some(who))];
        v.extend(f.hold(5, base + 0.3));
        v.push(f.frame(base, Some(after)));
        v
    }

    #[test]
    fn accepts_live_known_person_with_one_move() {
        let g = gallery(&[("alice", ALICE), ("bob", BOB)]);
        let mut s = identify(1);
        let mut f = Feed::new();
        let events = run(&mut s, happy_path(&mut f, 0.0, [1.0, 0.1, 0.0], [1.0, 0.05, 0.0]), &g);
        assert_eq!(events[0], Event::Challenge { step: 0, dir: Dir::Left });
        assert_eq!(events[1], Event::StepDone { step: 0 });
        assert!(matches!(&events[2], Event::Accepted { best, .. } if best.person_id == "alice"), "{events:?}");
        assert!(f.t < 1.2, "environ une seconde d'images suffit : {}", f.t);
    }

    #[test]
    fn two_moves_need_a_return_to_center() {
        let g = gallery(&[("alice", ALICE)]);
        let mut s = identify(2);
        let mut f = Feed::new();
        let mut frames = vec![f.frame(0.0, Some(ALICE)), f.frame(0.0, Some(ALICE))];
        frames.extend(f.hold(5, 0.3)); // left succeeded
        frames.extend(f.hold(6, -0.3)); // straight to the right, without going back through the centre
        let ev = run(&mut s, frames, &g);
        assert_eq!(ev.last(), Some(&Event::StepDone { step: 0 }));
        assert_eq!(s.progress().armed, Some(false));
        let ev = run(&mut s, f.hold(1, 0.0), &g);
        assert_eq!(ev, vec![Event::Challenge { step: 1, dir: Dir::Right }]);
        let mut frames = f.hold(5, -0.3);
        frames.push(f.frame(0.0, Some(ALICE)));
        assert!(matches!(run(&mut s, frames, &g).last(), Some(Event::Accepted { .. })));
    }

    #[test]
    fn turn_is_measured_from_the_persons_own_baseline() {
        let g = gallery(&[("alice", ALICE)]);
        let mut s = identify(1);
        let mut f = Feed::new();
        let ev = run(&mut s, happy_path(&mut f, 0.17, ALICE, ALICE), &g);
        assert!(matches!(ev.last(), Some(Event::Accepted { .. })), "{ev:?}");

        // Staying at +0.30 absolute is not enough: that is only +0.13 relative to the reference.
        let mut s = identify(1);
        let mut f = Feed::new();
        let mut frames = vec![f.frame(0.17, Some(ALICE)), f.frame(0.17, Some(ALICE))];
        frames.extend(f.hold(10, 0.30));
        assert_eq!(run(&mut s, frames, &g), vec![Event::Challenge { step: 0, dir: Dir::Left }]);
    }

    #[test]
    fn a_glance_is_not_enough_the_pose_must_be_held() {
        let g = gallery(&[("alice", ALICE)]);
        let mut s = identify(1);
        let mut f = Feed::new();
        let mut frames = vec![f.frame(0.0, Some(ALICE)), f.frame(0.0, Some(ALICE))];
        for _ in 0..3 {
            frames.push(f.frame(0.35, None));
            frames.push(f.frame(0.0, None));
        }
        run(&mut s, frames, &g);
        assert_eq!((s.phase, s.step), (Phase::Challenge, 0));
        assert_eq!(s.progress().hold, Some(0.0));
    }

    #[test]
    fn rejects_when_face_changes_during_challenge() {
        let g = gallery(&[("alice", ALICE), ("bob", BOB)]);
        let mut s = identify(1);
        let mut f = Feed::new();
        let events = run(&mut s, happy_path(&mut f, 0.0, ALICE, BOB), &g);
        assert_eq!(events.last(), Some(&Event::Rejected(RejectReason::Inconsistent)));
    }

    #[test]
    fn rejects_unknown_and_ambiguous() {
        let g = gallery(&[("alice", ALICE), ("bob", BOB)]);
        let mut s = identify(1);
        let mut f = Feed::new();
        let stranger = [0.0, 0.0, 1.0];
        assert_eq!(run(&mut s, happy_path(&mut f, 0.0, stranger, stranger), &g).last(),
                   Some(&Event::Rejected(RejectReason::NotRecognized)));

        let mut s = identify(1);
        let mut f = Feed::new();
        let between = [1.0, 0.95, 0.0];
        let ev = run(&mut s, happy_path(&mut f, 0.0, between, between), &g);
        assert!(matches!(ev.last(), Some(Event::Rejected(RejectReason::Ambiguous | RejectReason::Inconsistent))), "{ev:?}");
    }

    #[test]
    fn photo_without_head_turn_fails_liveness() {
        let g = gallery(&[("alice", ALICE)]);
        let mut s = identify(1);
        let mut f = Feed::new();
        let frames: Vec<_> = (0..120).map(|_| f.frame(0.03, Some(ALICE))).collect();
        assert_eq!(run(&mut s, frames, &g).last(), Some(&Event::Rejected(RejectReason::LivenessFailed)));
    }

    #[test]
    fn wrong_direction_does_not_count() {
        let g = gallery(&[("alice", ALICE)]);
        let mut s = identify(1);
        let mut f = Feed::new();
        let mut frames = vec![f.frame(0.0, Some(ALICE)), f.frame(0.0, Some(ALICE))];
        frames.extend(f.hold(10, -0.4));
        run(&mut s, frames, &g);
        assert_eq!((s.phase, s.step), (Phase::Challenge, 0));
    }

    #[test]
    fn second_face_or_jump_restarts_then_gives_up() {
        let g = gallery(&[("alice", ALICE)]);
        let mut s = identify(1);
        let mut f = Feed::new();
        run(&mut s, vec![f.frame(0.0, Some(ALICE)), f.frame(0.0, Some(ALICE))], &g);
        assert_eq!(s.phase, Phase::Challenge);
        f.bbox = [400.0, 100.0, 120.0, 150.0];
        run(&mut s, vec![f.frame(0.0, None)], &g);
        assert_eq!(s.phase, Phase::Framing);
        let mut ev = Vec::new();
        for _ in 0..3 {
            run(&mut s, vec![f.frame(0.0, Some(ALICE))], &g);
            let mut two = f.frame(0.0, Some(ALICE));
            two.faces = 2;
            ev = s.step(two, &g);
            if !ev.is_empty() {
                break;
            }
        }
        assert_eq!(ev.last(), Some(&Event::Rejected(RejectReason::Inconsistent)));
    }

    #[test]
    fn times_out() {
        let g = gallery(&[("alice", ALICE)]);
        let mut s = identify(1);
        let obs = Observation { t: 31.0, ..Default::default() };
        assert_eq!(s.step(obs, &g), vec![Event::Rejected(RejectReason::Timeout)]);
    }

    // --- Passive liveness ------------------------------------------------------

    fn with_liveness(mode: LivenessMode) -> LiveSession {
        let mut cfg = Config::new(0.4);
        cfg.liveness = mode;
        LiveSession::new(Mode::Identify, cfg, true)
    }

    #[test]
    fn auto_skips_the_head_turn_when_clearly_real() {
        let g = gallery(&[("alice", ALICE)]);
        let mut s = with_liveness(LivenessMode::Auto);
        let mut f = Feed::new();
        f.live = Some(0.99);
        let ev = run(&mut s, (0..3).map(|_| f.frame(0.0, Some(ALICE))).collect(), &g);
        assert!(matches!(&ev[..], [Event::Accepted { .. }]), "aucun défi : {ev:?}");
        assert!(f.t <= 0.31, "trois images suffisent");
    }

    #[test]
    fn the_median_tolerates_one_doubtful_frame() {
        let g = gallery(&[("alice", ALICE)]);
        let mut s = with_liveness(LivenessMode::Auto);
        let mut f = Feed::new();
        let mut frames = Vec::new();
        for live in [0.95, 0.30, 0.96] {
            f.live = Some(live);
            frames.push(f.frame(0.0, Some(ALICE)));
        }
        let ev = run(&mut s, frames, &g);
        assert!(matches!(&ev[..], [Event::Accepted { .. }]), "médiane 0,95 : pas de geste : {ev:?}");

        // Two doubtful images out of three: the gesture is requested.
        let mut s = with_liveness(LivenessMode::Auto);
        let mut f = Feed::new();
        let mut frames = Vec::new();
        for live in [0.95, 0.30, 0.40] {
            f.live = Some(live);
            frames.push(f.frame(0.0, Some(ALICE)));
        }
        assert_eq!(run(&mut s, frames, &g), vec![Event::Challenge { step: 0, dir: Dir::Left }]);
    }

    #[test]
    fn a_trusted_device_starts_with_the_passive_score_for_its_own_person_only() {
        let g = gallery(&[("alice", ALICE), ("bob", BOB)]);
        // Trusted device for Alice, clear passive score: no gesture.
        let mut s = identify(1);
        s.relax_for(vec!["alice".into()]);
        let mut f = Feed::new();
        f.live = Some(0.99);
        let ev = run(&mut s, (0..3).map(|_| f.frame(0.0, Some(ALICE))).collect(), &g);
        assert!(matches!(&ev[..], [Event::Accepted { best, .. }] if best.person_id == "alice"), "{ev:?}");

        // Same device, but Bob is in front of the camera: head turn.
        let mut s = identify(1);
        s.relax_for(vec!["alice".into()]);
        let mut f = Feed::new();
        f.live = Some(0.99);
        let ev = run(&mut s, (0..3).map(|_| f.frame(0.0, Some(BOB))).collect(), &g);
        assert_eq!(ev, vec![Event::Challenge { step: 0, dir: Dir::Left }]);

        // Alice, but doubtful passive score: head turn too.
        let mut s = identify(1);
        s.relax_for(vec!["alice".into()]);
        let mut f = Feed::new();
        f.live = Some(0.6);
        let ev = run(&mut s, (0..3).map(|_| f.frame(0.0, Some(ALICE))).collect(), &g);
        assert_eq!(ev, vec![Event::Challenge { step: 0, dir: Dir::Left }]);

        // In shadow (pilot) or "both" mode, trust changes nothing.
        for mode in [LivenessMode::Shadow, LivenessMode::Both] {
            let mut s = with_liveness(mode);
            s.relax_for(vec!["alice".into()]);
            let mut f = Feed::new();
            f.live = Some(0.99);
            let ev = run(&mut s, (0..3).map(|_| f.frame(0.0, Some(ALICE))).collect(), &g);
            assert_eq!(ev, vec![Event::Challenge { step: 0, dir: Dir::Left }], "{mode:?}");
        }
    }

    #[test]
    fn auto_falls_back_to_the_head_turn_when_unsure() {
        let g = gallery(&[("alice", ALICE)]);
        let mut s = with_liveness(LivenessMode::Auto);
        let mut f = Feed::new();
        f.live = Some(0.6);
        let mut frames = vec![f.frame(0.0, Some(ALICE))];
        frames.extend(happy_path(&mut f, 0.0, ALICE, ALICE));
        let ev = run(&mut s, frames, &g);
        assert_eq!(ev[0], Event::Challenge { step: 0, dir: Dir::Left });
        assert!(matches!(ev.last(), Some(Event::Accepted { .. })), "{ev:?}");
    }

    #[test]
    fn passive_only_never_asks_for_a_gesture() {
        let g = gallery(&[("alice", ALICE)]);
        let mut s = with_liveness(LivenessMode::Passive);
        let mut f = Feed::new();
        f.live = Some(0.97);
        let ev = run(&mut s, (0..3).map(|_| f.frame(0.0, Some(ALICE))).collect(), &g);
        assert!(matches!(&ev[..], [Event::Accepted { .. }]), "{ev:?}");

        // A photo: low score throughout, rejection without ever asking for a gesture.
        let mut s = with_liveness(LivenessMode::Passive);
        let mut f = Feed::new();
        f.live = Some(0.2);
        let ev = run(&mut s, (0..100).map(|_| f.frame(0.0, Some(ALICE))).collect(), &g);
        assert_eq!(ev, vec![Event::Rejected(RejectReason::SpoofSuspected)]);

        // A single doubtful image does not make everything fail: the window slides.
        let mut s = with_liveness(LivenessMode::Passive);
        let mut f = Feed::new();
        f.live = Some(0.5);
        let mut frames = vec![f.frame(0.0, Some(ALICE)), f.frame(0.0, Some(ALICE))];
        f.live = Some(0.95);
        frames.extend((0..3).map(|_| f.frame(0.0, Some(ALICE))));
        assert!(matches!(run(&mut s, frames, &g).last(), Some(Event::Accepted { .. })));
    }

    #[test]
    fn both_requires_the_gesture_and_a_real_looking_face() {
        let g = gallery(&[("alice", ALICE)]);
        let mut s = with_liveness(LivenessMode::Both);
        let mut f = Feed::new();
        f.live = Some(0.99);
        let ev = run(&mut s, happy_path(&mut f, 0.0, ALICE, ALICE), &g);
        assert_eq!(ev[0], Event::Challenge { step: 0, dir: Dir::Left }, "le geste reste demandé");
        assert!(matches!(ev.last(), Some(Event::Accepted { .. })), "{ev:?}");

        // The gesture is made (a video?) but the image seems replayed: rejection.
        let mut s = with_liveness(LivenessMode::Both);
        let mut f = Feed::new();
        f.live = Some(0.3);
        let ev = run(&mut s, happy_path(&mut f, 0.0, ALICE, ALICE), &g);
        assert_eq!(ev.last(), Some(&Event::Rejected(RejectReason::SpoofSuspected)));
    }

    #[test]
    fn both_also_scores_the_head_turn() {
        // Frontal, the image looks real; at an angle, the screen shows.
        let g = gallery(&[("alice", ALICE)]);
        let mut s = with_liveness(LivenessMode::Both);
        let mut f = Feed::new();
        f.live = Some(0.99);
        let mut frames = vec![f.frame(0.0, Some(ALICE)), f.frame(0.0, Some(ALICE))];
        assert!(s.wants_liveness());
        f.live = Some(0.2);
        frames.extend(f.hold(5, 0.3));
        f.live = Some(0.99);
        frames.push(f.frame(0.0, Some(ALICE)));
        let ev = run(&mut s, frames, &g);
        assert_eq!(ev.last(), Some(&Event::Rejected(RejectReason::SpoofSuspected)), "{ev:?}");
        assert_eq!(s.passive_summary(), (Some(0.99), Some(0.2)));
    }

    #[test]
    fn shadow_measures_but_never_decides() {
        let g = gallery(&[("alice", ALICE)]);
        let mut s = with_liveness(LivenessMode::Shadow);
        let mut f = Feed::new();
        f.live = Some(0.1);
        let ev = run(&mut s, happy_path(&mut f, 0.0, ALICE, ALICE), &g);
        assert_eq!(ev[0], Event::Challenge { step: 0, dir: Dir::Left }, "le geste décide");
        assert!(matches!(ev.last(), Some(Event::Accepted { .. })), "{ev:?}");
        assert_eq!(s.passive_summary(), (Some(0.1), Some(0.1)), "mais le score est mesuré");
    }

    #[test]
    fn the_candidate_is_known_before_the_decision() {
        let g = gallery(&[("alice", ALICE), ("bob", BOB)]);
        let mut s = identify(1);
        let mut f = Feed::new();
        run(&mut s, vec![f.frame(0.0, Some(ALICE)), f.frame(0.0, Some(ALICE))], &g);
        assert_eq!(s.candidate(), Some("alice"));
        // A photo of Alice fails the challenge: the failure can be counted for Alice.
        let ev = run(&mut s, (0..100).map(|_| f.frame(0.0, Some(ALICE))).collect(), &g);
        assert_eq!(ev.last(), Some(&Event::Rejected(RejectReason::LivenessFailed)));
        assert_eq!(s.candidate(), Some("alice"));

        let mut s = identify(1);
        let mut f = Feed::new();
        run(&mut s, vec![f.frame(0.0, Some([0.0, 0.0, 1.0])), f.frame(0.0, Some([0.0, 0.0, 1.0]))], &g);
        assert_eq!(s.candidate(), None, "un inconnu n'est attribué à personne");
    }

    // --- Circle enrolment --------------------------------------------------------

    fn enroll() -> LiveSession {
        LiveSession::new(Mode::Enroll { name: "Alice".into() }, Config::new(0.4), true)
    }

    /// Two frontal captures (base: yaw 0.05, pitch 0.45), spaced 0.3 s apart.
    fn center(f: &mut Feed) -> Vec<Observation> {
        (0..5).map(|_| f.pose(0.05, PITCH, Some(ALICE))).collect()
    }

    /// The head turned towards `angle` (screen degrees, 0 = right, 90 = down),
    /// `amount` times the requested movement.
    fn toward(f: &mut Feed, angle: f32, amount: f32, emb: [f32; 3]) -> Observation {
        let cfg = Config::new(0.4);
        let (x, y) = (angle.to_radians().cos() * amount, angle.to_radians().sin() * amount);
        let d_yaw = -x * cfg.enroll_turn_yaw;
        let d_pitch = y * if y < 0.0 { cfg.enroll_pitch_up } else { cfg.enroll_pitch };
        f.pose(0.05 + d_yaw, PITCH + d_pitch, Some(emb))
    }

    /// A head sweep: `from` to `to` degrees, two images every 15°.
    fn sweep(f: &mut Feed, from: f32, to: f32, emb: impl Fn(f32) -> [f32; 3]) -> Vec<Observation> {
        let mut v = vec![];
        let mut a = from;
        while a <= to {
            v.push(toward(f, a, 1.3, emb(a)));
            v.push(toward(f, a, 1.3, emb(a)));
            a += 15.0;
        }
        v
    }

    fn done_poses(ev: &[Event]) -> Vec<Pose> {
        ev.iter().filter_map(|e| match e { Event::PoseDone { pose } => Some(*pose), _ => None }).collect()
    }

    #[test]
    fn a_full_turn_fills_the_circle_and_captures_every_pose() {
        let g = gallery(&[]);
        let mut s = enroll();
        let mut f = Feed::new();
        let mut frames = center(&mut f);
        frames.extend(sweep(&mut f, 0.0, 345.0, |_| [0.9, 0.3, 0.1]));
        let ev = run(&mut s, frames, &g);
        assert_eq!(done_poses(&ev), vec![Pose::Right, Pose::Down, Pose::Left, Pose::Up], "{ev:?}");
        let Some(Event::Enrolled { embeddings, poses }) = ev.last() else { panic!("{ev:?}") };
        assert_eq!(poses, &POSES.to_vec());
        assert_eq!(embeddings.len(), 2 + 4);
        assert!(!ev.iter().any(|e| matches!(e, Event::PoseSkipped { .. })));
    }

    #[test]
    fn the_circle_shows_what_is_left_to_fill() {
        let g = gallery(&[]);
        let mut s = enroll();
        let mut f = Feed::new();
        let mut frames = center(&mut f);
        frames.extend(sweep(&mut f, 0.0, 90.0, |_| ALICE)); // right → down
        run(&mut s, frames, &g);
        let coverage = s.progress().coverage.unwrap();
        assert_eq!(coverage.len(), 12);
        assert_eq!(coverage.iter().filter(|&&c| c).count(), 4, "{coverage:?}"); // 0°, 30°, 60°, 90°
        assert_eq!(s.hint.as_deref(), Some("Continuez en bas à gauche")); // 120°, the closest to 90°
        // A barely turned head fills nothing.
        let before = s.progress().coverage.unwrap();
        run(&mut s, (0..4).map(|_| toward(&mut f, 200.0, 0.7, ALICE)).collect(), &g);
        assert_eq!(s.progress().coverage.unwrap(), before);
    }

    #[test]
    fn a_quick_turn_fills_the_arc_between_frames_but_a_lone_outlier_fills_nothing() {
        let g = gallery(&[]);
        let mut s = enroll();
        let mut f = Feed::new();
        let mut frames = center(&mut f);
        // A single image far up, between two centred images.
        frames.push(toward(&mut f, 270.0, 2.0, ALICE));
        frames.push(f.pose(0.05, PITCH, Some(ALICE)));
        run(&mut s, frames, &g);
        assert!(s.progress().coverage.unwrap().iter().all(|&c| !c));
        // A quick turn: one image every 40°.
        let frames = (0..=9).map(|k| toward(&mut f, k as f32 * 40.0, 1.3, ALICE)).collect();
        let ev = run(&mut s, frames, &g);
        let Some(Event::Enrolled { poses, .. }) = ev.last() else { panic!("{ev:?}") };
        assert_eq!(poses, &POSES.to_vec());
    }

    #[test]
    fn the_front_reference_waits_for_a_still_head() {
        let g = gallery(&[]);
        let mut s = enroll();
        let mut f = Feed::new();
        // Frontal, but the chin is still dropping: two captures (0.3 s apart) do not agree.
        let frames = (0..8).map(|k| f.pose(0.05, PITCH - 0.1 + 0.02 * k as f32, Some(ALICE))).collect();
        run(&mut s, frames, &g);
        assert_eq!(s.phase, Phase::Before, "référence pas encore prise");
        run(&mut s, (0..8).map(|_| f.pose(0.05, PITCH, Some(ALICE))).collect(), &g);
        assert_eq!(s.phase, Phase::Poses);
        assert!((s.baseline_pitch - PITCH).abs() < 1e-6, "{}", s.baseline_pitch);
    }

    #[test]
    fn without_up_and_down_it_enrolls_what_it_has_after_the_delay() {
        let g = gallery(&[]);
        let mut s = enroll();
        let mut f = Feed::new();
        let mut frames = center(&mut f);
        for _ in 0..60 {
            frames.push(toward(&mut f, 0.0, 1.3, ALICE)); // right
            frames.push(toward(&mut f, 0.0, 1.3, ALICE));
            frames.push(toward(&mut f, 180.0, 1.3, ALICE)); // left
            frames.push(toward(&mut f, 180.0, 1.3, ALICE));
        }
        let ev = run(&mut s, frames, &g);
        assert!(ev.contains(&Event::PoseSkipped { pose: Pose::Up }), "{ev:?}");
        assert!(ev.contains(&Event::PoseSkipped { pose: Pose::Down }), "{ev:?}");
        let Some(Event::Enrolled { poses, embeddings }) = ev.last() else { panic!("{ev:?}") };
        assert_eq!(poses, &vec![Pose::Left, Pose::Right]);
        assert_eq!(embeddings.len(), 4);
        assert_eq!(s.progress().poses.unwrap()[2].status, PoseStatus::Skipped);
    }

    #[test]
    fn a_pose_that_looks_less_like_the_front_view_is_not_kept_but_does_not_stop_enrollment() {
        let g = gallery(&[]);
        let mut s = enroll();
        let mut f = Feed::new();
        let tilted = [0.3, 0.954, 0.0]; // similarity 0.3: below the threshold (0.4), above half of it
        let mut frames = center(&mut f);
        // Raised head: template barely similar.
        frames.extend(sweep(&mut f, 0.0, 345.0, |a| if (225.0..=315.0).contains(&a) { tilted } else { ALICE }));
        let ev = run(&mut s, frames, &g);
        let Some(Event::Enrolled { poses, .. }) = ev.last() else { panic!("{ev:?}") };
        assert_eq!(poses, &vec![Pose::Left, Pose::Right, Pose::Down]);
        assert!(ev.contains(&Event::PoseSkipped { pose: Pose::Up }));
    }

    #[test]
    fn enrollment_fails_with_too_few_poses_or_another_face() {
        let g = gallery(&[]);
        let mut s = enroll();
        let mut f = Feed::new();
        let mut frames = center(&mut f);
        frames.extend((0..300).map(|_| f.pose(0.05, PITCH, Some(ALICE)))); // never moves
        assert_eq!(run(&mut s, frames, &g).last(), Some(&Event::Rejected(RejectReason::PosesIncomplete)));

        // Someone else takes their place during the circle.
        let mut s = enroll();
        let mut f = Feed::new();
        let mut frames = center(&mut f);
        frames.extend(sweep(&mut f, 0.0, 90.0, |_| BOB));
        assert_eq!(run(&mut s, frames, &g).last(), Some(&Event::Rejected(RejectReason::Inconsistent)));
    }
}
