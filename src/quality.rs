//! Quality check, identical to `facecore.quality` (same initial thresholds).

use image::RgbImage;
use serde::Serialize;

use crate::yunet::Face;

pub const MIN_FACE_PX: f32 = 80.0;
pub const MIN_DET_SCORE: f32 = 0.80;
pub const MIN_SHARPNESS: f64 = 60.0;
pub const BRIGHTNESS_RANGE: (f64, f64) = (60.0, 200.0);
pub const MAX_YAW: f32 = 0.35;
pub const MAX_ROLL_DEG: f32 = 20.0;

#[derive(Debug, Clone, Serialize)]
pub struct Quality {
    pub ok: bool,
    pub issues: Vec<&'static str>,
    pub face_px: f32,
    pub det_score: f32,
    pub sharpness: f64,
    pub brightness: f64,
    /// Horizontal offset of the nose / distance between the eyes. Positive: the
    /// person turns their head towards THEIR left (towards the image's right).
    pub yaw: f32,
    /// Position of the nose between the eye line (0) and the mouth line (1),
    /// about 0.4-0.5 when frontal. Decreases when the person raises their chin,
    /// increases when they lower it. (Rust only, not in the Python service.)
    pub pitch: f32,
    pub roll_deg: f32,
}

/// Yaw, pitch and roll from the 5 landmarks.
pub fn pose(face: &Face) -> (f32, f32, f32) {
    let [eye_l, eye_r, nose, mouth_l, mouth_r] = face.landmarks;
    let (dx, dy) = (eye_r[0] - eye_l[0], eye_r[1] - eye_l[1]);
    let eye_dist = (dx * dx + dy * dy).sqrt();
    let mid_x = (eye_l[0] + eye_r[0]) / 2.0;
    let yaw = if eye_dist > 0.0 { (nose[0] - mid_x) / eye_dist } else { 1.0 };

    // Projection of the nose onto the eyes → mouth axis (insensitive to roll).
    let eye_mid = [(eye_l[0] + eye_r[0]) / 2.0, (eye_l[1] + eye_r[1]) / 2.0];
    let mouth_mid = [(mouth_l[0] + mouth_r[0]) / 2.0, (mouth_l[1] + mouth_r[1]) / 2.0];
    let v = [mouth_mid[0] - eye_mid[0], mouth_mid[1] - eye_mid[1]];
    let len2 = v[0] * v[0] + v[1] * v[1];
    let pitch = if len2 > 0.0 { ((nose[0] - eye_mid[0]) * v[0] + (nose[1] - eye_mid[1]) * v[1]) / len2 } else { 0.5 };

    (yaw, pitch, dy.atan2(dx).to_degrees())
}

/// Good enough quality, pose aside: for templates with the head turned.
pub fn ok_except_pose(issues: &[&str]) -> bool {
    issues.iter().all(|i| *i == "not_frontal")
}

/// Greyscale like cv::cvtColor(…, COLOR_BGR2GRAY): 14-bit fixed point.
fn gray(img: &RgbImage) -> Vec<u8> {
    img.as_raw()
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| ((p[0] as u32 * 4899 + p[1] as u32 * 9617 + p[2] as u32 * 1868 + 8192) >> 14) as u8)
        .collect()
}

/// Variance of the 3x3 Laplacian (cv::Laplacian, ksize=1, BORDER_REFLECT_101 border).
fn laplacian_variance(g: &[u8], w: usize, h: usize) -> f64 {
    let reflect = |i: isize, n: usize| -> usize {
        let n = n as isize;
        let i = if i < 0 { -i } else if i >= n { 2 * n - 2 - i } else { i };
        i as usize
    };
    let at = |x: isize, y: isize| g[reflect(y, h) * w + reflect(x, w)] as f64;
    let (mut sum, mut sum2) = (0.0, 0.0);
    for y in 0..h as isize {
        for x in 0..w as isize {
            let v = at(x - 1, y) + at(x + 1, y) + at(x, y - 1) + at(x, y + 1) - 4.0 * at(x, y);
            sum += v;
            sum2 += v * v;
        }
    }
    let n = (w * h) as f64;
    sum2 / n - (sum / n).powi(2)
}

pub fn quality(face: &Face, aligned: &RgbImage) -> Quality {
    let (yaw, pitch, roll_deg) = pose(face);
    let g = gray(aligned);
    let sharpness = laplacian_variance(&g, aligned.width() as usize, aligned.height() as usize);
    let brightness = g.iter().map(|&v| v as f64).sum::<f64>() / g.len() as f64;
    let face_px = face.bbox[2].min(face.bbox[3]);

    let mut issues = Vec::new();
    if face_px < MIN_FACE_PX {
        issues.push("too_small");
    }
    if face.score < MIN_DET_SCORE {
        issues.push("low_confidence");
    }
    if sharpness < MIN_SHARPNESS {
        issues.push("blurry");
    }
    if brightness < BRIGHTNESS_RANGE.0 {
        issues.push("too_dark");
    }
    if brightness > BRIGHTNESS_RANGE.1 {
        issues.push("too_bright");
    }
    if yaw.abs() > MAX_YAW {
        issues.push("not_frontal");
    }
    if roll_deg.abs() > MAX_ROLL_DEG {
        issues.push("tilted");
    }
    Quality {
        ok: issues.is_empty(),
        issues,
        face_px,
        det_score: face.score,
        sharpness,
        brightness,
        yaw,
        pitch,
        roll_deg,
    }
}
