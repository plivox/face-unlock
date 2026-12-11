//! YuNet detector: 5 face landmarks, decoding identical to
//! `facecore.YuNet` (Python) and to `cv::FaceDetectorYN` (OpenCV).

use std::path::Path;

use anyhow::Result;
use image::RgbImage;

use crate::engine::{Engine, Model};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Face {
    /// x, y, width, height
    pub bbox: [f32; 4],
    /// Left eye in the image, right eye, nose, left and right corners of the mouth.
    pub landmarks: [[f32; 2]; 5],
    pub score: f32,
}

impl Face {
    pub fn area(&self) -> f32 {
        self.bbox[2] * self.bbox[3]
    }

    pub fn center(&self) -> [f32; 2] {
        [self.bbox[0] + self.bbox[2] / 2.0, self.bbox[1] + self.bbox[3] / 2.0]
    }

    pub fn scaled(&self, k: f32) -> Face {
        let mut f = *self;
        f.bbox.iter_mut().for_each(|v| *v *= k);
        f.landmarks.iter_mut().flatten().for_each(|v| *v *= k);
        f
    }
}

pub fn iou(a: &[f32; 4], b: &[f32; 4]) -> f32 {
    let x1 = a[0].max(b[0]);
    let y1 = a[1].max(b[1]);
    let x2 = (a[0] + a[2]).min(b[0] + b[2]);
    let y2 = (a[1] + a[3]).min(b[1] + b[3]);
    let inter = (x2 - x1).max(0.0) * (y2 - y1).max(0.0);
    let union = a[2] * a[3] + b[2] * b[3] - inter;
    if union > 0.0 { inter / union } else { 0.0 }
}

pub struct YuNet {
    model: Model,
    pub score_threshold: f32,
    pub nms_threshold: f32,
    pub top_k: usize,
}

const STRIDES: [usize; 3] = [8, 16, 32];

impl YuNet {
    pub fn load(engine: &Engine, path: &Path, threads: usize) -> Result<Self> {
        let model = Model::load(engine, path, "input", threads)?;
        Ok(Self { model, score_threshold: 0.6, nms_threshold: 0.3, top_k: 5000 })
    }

    pub fn detect(&mut self, img: &RgbImage) -> Result<Vec<Face>> {
        let (w, h) = (img.width() as usize, img.height() as usize);
        let pad_w = (w - 1) / 32 * 32 + 32;
        let pad_h = (h - 1) / 32 * 32 + 32;

        // BGR input, values 0-255 without normalisation, padded with black on the right and bottom.
        let plane = pad_h * pad_w;
        let mut data = vec![0f32; 3 * plane];
        for (y, row) in img.as_raw().chunks_exact(w * 3).enumerate() {
            for (x, px) in row.as_chunks::<3>().0.iter().enumerate() {
                let i = y * pad_w + x;
                data[i] = px[2] as f32;
                data[plane + i] = px[1] as f32;
                data[2 * plane + i] = px[0] as f32;
            }
        }

        let outputs = self.model.run([1, 3, pad_h, pad_w], &data)?;
        let mut cands: Vec<Face> = Vec::new();
        for s in STRIDES {
            let cols = pad_w / s;
            let get = |name: String| outputs.get(&name);
            let cls = get(format!("cls_{s}"))?;
            let obj = get(format!("obj_{s}"))?;
            let bbox = get(format!("bbox_{s}"))?;
            let kps = get(format!("kps_{s}"))?;
            for idx in 0..cls.len() {
                let score = (cls[idx].clamp(0.0, 1.0) * obj[idx].clamp(0.0, 1.0)).sqrt();
                if score < self.score_threshold {
                    continue;
                }
                let (r, c) = ((idx / cols) as f32, (idx % cols) as f32);
                let sf = s as f32;
                let b = &bbox[idx * 4..idx * 4 + 4];
                let cx = (c + b[0]) * sf;
                let cy = (r + b[1]) * sf;
                let bw = b[2].exp() * sf;
                let bh = b[3].exp() * sf;
                let k = &kps[idx * 10..idx * 10 + 10];
                let mut landmarks = [[0.0; 2]; 5];
                for (n, lm) in landmarks.iter_mut().enumerate() {
                    *lm = [(k[2 * n] + c) * sf, (k[2 * n + 1] + r) * sf];
                }
                cands.push(Face { bbox: [cx - bw / 2.0, cy - bh / 2.0, bw, bh], landmarks, score });
            }
        }
        Ok(nms(cands, self.nms_threshold, self.top_k))
    }
}

/// Non-maximum suppression, like cv::dnn::NMSBoxes.
fn nms(mut cands: Vec<Face>, threshold: f32, top_k: usize) -> Vec<Face> {
    cands.sort_by(|a, b| b.score.total_cmp(&a.score));
    cands.truncate(top_k);
    let mut kept: Vec<Face> = Vec::new();
    for c in cands {
        if kept.iter().all(|k| iou(&k.bbox, &c.bbox) <= threshold) {
            kept.push(c);
        }
    }
    kept
}
