//! Analysis of one image: detection, alignment, quality, template.
//! Same behaviour as `facecore.Analyzer` (Python).

use std::{path::Path, time::Instant};

use anyhow::{Context, Result};
use image::RgbImage;
use sha2::{Digest, Sha256};

use crate::{
    align::align_crop,
    engine::Engine,
    liveness::PassiveLiveness,
    models::{DETECTOR_FILE, RecognizerSpec},
    quality::{Quality, quality},
    recognizer::Recognizer,
    yunet::{Face, YuNet},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    /// The person closest to the tablet.
    Largest,
    /// The person in the centre (public datasets such as LFW).
    Center,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbedWhen {
    Never,
    /// Only if quality is good (pose aside) and |yaw| ≤ max_yaw.
    IfGood { max_yaw_milli: u32 },
    Always,
}

#[derive(Debug, Default, Clone)]
pub struct Timings {
    pub detect_ms: f64,
    pub align_ms: f64,
    pub embed_ms: f64,
    pub liveness_ms: f64,
    pub total_ms: f64,
}

#[derive(Debug, Clone)]
pub struct Analysis {
    pub faces_count: usize,
    pub face: Option<Face>,
    pub quality: Option<Quality>,
    pub embedding: Option<Vec<f32>>,
    /// Passive liveness: probability of a real face (if requested and available).
    pub liveness: Option<f32>,
    pub timings: Timings,
}

pub struct Analyzer {
    detector: YuNet,
    recognizer: Recognizer,
    liveness: Option<PassiveLiveness>,
    pub spec: &'static RecognizerSpec,
    pub detect_max_side: u32,
    pub model_id: String,
}

pub fn sha256_prefix(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).with_context(|| format!("lecture de {}", path.display()))?;
    Ok(Sha256::digest(&bytes).iter().take(6).map(|b| format!("{b:02x}")).collect())
}

impl Analyzer {
    pub fn load(engine: &Engine, models_dir: &Path, spec: &'static RecognizerSpec, threads: usize) -> Result<Self> {
        Ok(Self {
            detector: YuNet::load(engine, &models_dir.join(DETECTOR_FILE), threads)?,
            recognizer: Recognizer::load(engine, models_dir, spec, threads)?,
            liveness: PassiveLiveness::load(engine, models_dir, threads)?,
            spec,
            detect_max_side: 640,
            model_id: model_id(models_dir, spec)?,
        })
    }

    /// Are the passive liveness models loaded?
    pub fn has_liveness(&self) -> bool {
        self.liveness.is_some()
    }

    pub fn analyze(&mut self, img: &RgbImage, pick: Pick, embed: EmbedWhen) -> Result<Analysis> {
        self.analyze_with(img, pick, embed, false)
    }

    /// Like `analyze`, plus passive liveness if `liveness` (and if the
    /// models are present).
    pub fn analyze_with(&mut self, img: &RgbImage, pick: Pick, embed: EmbedWhen, liveness: bool) -> Result<Analysis> {
        let t0 = Instant::now();
        let (w, h) = img.dimensions();
        let scale = (self.detect_max_side as f32 / w.max(h) as f32).min(1.0);
        let faces = if scale < 1.0 {
            let small = image::imageops::thumbnail(img, (w as f32 * scale).round() as u32, (h as f32 * scale).round() as u32);
            self.detector.detect(&small)?
        } else {
            self.detector.detect(img)?
        };
        let mut timings = Timings { detect_ms: ms(t0), ..Default::default() };

        let best = match pick {
            Pick::Largest => faces.iter().max_by(|a, b| a.area().total_cmp(&b.area())),
            Pick::Center => {
                let (cx, cy) = (w as f32 * scale / 2.0, h as f32 * scale / 2.0);
                let d = |f: &Face| (f.center()[0] - cx).powi(2) + (f.center()[1] - cy).powi(2);
                faces.iter().min_by(|a, b| d(a).total_cmp(&d(b)))
            }
        };
        let Some(best) = best else {
            timings.total_ms = ms(t0);
            return Ok(Analysis { faces_count: 0, face: None, quality: None, embedding: None, liveness: None, timings });
        };
        let face = best.scaled(1.0 / scale);

        let t1 = Instant::now();
        let aligned = align_crop(img, &face.landmarks);
        let q = quality(&face, &aligned);
        timings.align_ms = ms(t1);

        let want = match embed {
            EmbedWhen::Never => false,
            EmbedWhen::Always => true,
            EmbedWhen::IfGood { max_yaw_milli } => {
                crate::quality::ok_except_pose(&q.issues) && q.yaw.abs() * 1000.0 <= max_yaw_milli as f32
            }
        };
        let embedding = if want {
            let t2 = Instant::now();
            let e = self.recognizer.embed(&aligned)?;
            timings.embed_ms = ms(t2);
            Some(e)
        } else {
            None
        };
        let liveness = match (&mut self.liveness, liveness) {
            (Some(model), true) => {
                let t3 = Instant::now();
                let s = model.score(img, face.bbox)?;
                timings.liveness_ms = ms(t3);
                Some(s)
            }
            _ => None,
        };
        timings.total_ms = ms(t0);
        let faces_count = significant_faces(&faces, best);
        Ok(Analysis { faces_count, face: Some(face), quality: Some(q), embedding, liveness, timings })
    }
}

/// Faces that count: the chosen face, plus the others that are sharp
/// (score ≥ 0.8), large enough (at least 35% of the chosen face) and not
/// on top of it. YuNet keeps everything above 0.6: a raised head, a neck
/// or a background pattern sometimes yields a second "face", blurry or inside
/// the first one, which would restart the session for nothing.
fn significant_faces(faces: &[Face], best: &Face) -> usize {
    let side = |f: &Face| f.bbox[2].min(f.bbox[3]);
    let others = faces
        .iter()
        .filter(|f| !std::ptr::eq(*f, best))
        .filter(|f| f.score >= 0.8 && side(f) >= 0.35 * side(best) && overlap_of_smaller(&f.bbox, &best.bbox) < 0.5)
        .count();
    1 + others
}

/// Fraction of the smaller of the two boxes covered by the other.
fn overlap_of_smaller(a: &[f32; 4], b: &[f32; 4]) -> f32 {
    let w = ((a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0])).max(0.0);
    let h = ((a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1])).max(0.0);
    let smaller = (a[2] * a[3]).min(b[2] * b[3]);
    if smaller > 0.0 { w * h / smaller } else { 0.0 }
}


/// Model name + start of the file's SHA-256, like the Python service:
/// store it with each template; changing model requires re-enrolment.
pub fn model_id(models_dir: &Path, spec: &RecognizerSpec) -> Result<String> {
    Ok(format!("{}:{}", spec.name, sha256_prefix(&models_dir.join(spec.file))?))
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

#[cfg(test)]
mod faces_tests {
    use super::*;

    fn face(x: f32, y: f32, side: f32, score: f32) -> Face {
        Face { bbox: [x, y, side, side], landmarks: [[0.0; 2]; 5], score }
    }

    #[test]
    fn only_clear_separate_faces_count() {
        let me = face(100.0, 100.0, 200.0, 0.95);
        // A blurry false face, another inside mine (the chin), one too small.
        let blurry = face(400.0, 100.0, 150.0, 0.65);
        let nested = face(180.0, 250.0, 90.0, 0.9);
        let tiny = face(500.0, 50.0, 50.0, 0.9);
        assert_eq!(significant_faces(&[me, blurry, nested, tiny], &me), 1);
        // A real second person, alongside.
        let other = face(420.0, 120.0, 160.0, 0.9);
        assert_eq!(significant_faces(&[me, other], &me), 2);
    }
}
