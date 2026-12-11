//! MiniFASNet passive liveness: a photo or a screen in front of the camera,
//! without asking the person to do anything.
//!
//! Same computation as the former Python reference (removed), which follows
//! minivision-ai/Silent-Face-Anti-Spoofing: two models, each on an enlarged
//! crop of the face (×2.7 and ×4), resized to 80x80, in BGR, values
//! 0-255; the "real face" probabilities are averaged.
//!
//! Weights licence not explicit: evaluation only. Accuracy to be measured
//! with the tablet's camera: the model was trained on other cameras.

use std::path::Path;

use anyhow::Result;
use image::RgbImage;

use crate::engine::{Engine, Model};

pub const MODELS: [(&str, f32); 2] = [("minifasnet_v2_2.7.onnx", 2.7), ("minifasnet_v1se_4.0.onnx", 4.0)];
const SIZE: usize = 80;

pub struct PassiveLiveness {
    models: Vec<(Model, f32)>,
}

impl PassiveLiveness {
    /// `None` if the models are not in the directory.
    pub fn load(engine: &Engine, dir: &Path, threads: usize) -> Result<Option<Self>> {
        if !MODELS.iter().all(|(f, _)| dir.join(f).exists()) {
            return Ok(None);
        }
        let models = MODELS
            .iter()
            .map(|(f, s)| Ok((Model::load(engine, &dir.join(f), "data", threads)?, *s)))
            .collect::<Result<_>>()?;
        Ok(Some(Self { models }))
    }

    /// Probability that the face `bbox` (x, y, w, h, original image) is real, from 0 to 1.
    pub fn score(&mut self, img: &RgbImage, bbox: [f32; 4]) -> Result<f32> {
        let mut real = 0.0;
        let n = self.models.len() as f32;
        for (model, scale) in &mut self.models {
            let patch = crop_resize(img, bbox, *scale);
            let out = model.run([1, 3, SIZE, SIZE], &patch)?;
            let logits = out.get("logits")?;
            let max = logits.iter().copied().fold(f32::MIN, f32::max);
            let exps: Vec<f32> = logits.iter().map(|v| (v - max).exp()).collect();
            real += exps[1] / exps.iter().sum::<f32>();
        }
        Ok(real / n)
    }
}

/// `CropImage._get_new_box` from the original repository, in f32 like numpy.
pub fn crop_box(src_w: u32, src_h: u32, bbox: [f32; 4], scale: f32) -> (i64, i64, i64, i64) {
    let [x, y, bw, bh] = bbox;
    let (sw, sh) = (src_w as f32, src_h as f32);
    let scale = ((sh - 1.0) / bh).min(((sw - 1.0) / bw).min(scale));
    let (nw, nh) = (bw * scale, bh * scale);
    let (cx, cy) = (bw / 2.0 + x, bh / 2.0 + y);
    let (mut ltx, mut lty) = (cx - nw / 2.0, cy - nh / 2.0);
    let (mut rbx, mut rby) = (cx + nw / 2.0, cy + nh / 2.0);
    if ltx < 0.0 {
        rbx -= ltx;
        ltx = 0.0;
    }
    if lty < 0.0 {
        rby -= lty;
        lty = 0.0;
    }
    if rbx > sw - 1.0 {
        ltx -= rbx - sw + 1.0;
        rbx = sw - 1.0;
    }
    if rby > sh - 1.0 {
        lty -= rby - sh + 1.0;
        rby = sh - 1.0;
    }
    // Python's int(): truncation towards zero.
    (ltx as i64, lty as i64, rbx as i64, rby as i64)
}

/// Crops and resizes to 80x80 (bilinear like cv::resize INTER_LINEAR),
/// as B, G, R planes with values 0-255.
fn crop_resize(img: &RgbImage, bbox: [f32; 4], scale: f32) -> Vec<f32> {
    let (ltx, lty, rbx, rby) = crop_box(img.width(), img.height(), bbox, scale);
    let (cw, ch) = ((rbx - ltx + 1) as usize, (rby - lty + 1) as usize);
    let (iw, raw) = (img.width() as usize, img.as_raw());
    let px = |x: usize, y: usize, c: usize| raw[((lty as usize + y) * iw + ltx as usize + x) * 3 + c] as f32;

    // Source coordinate of an output, pixel centres aligned, clamped like OpenCV.
    let coord = |d: usize, src: usize| -> (usize, usize, f32) {
        let f = (d as f32 + 0.5) * (src as f32 / SIZE as f32) - 0.5;
        let i = f.floor();
        if i < 0.0 {
            (0, 0, 0.0)
        } else if i as usize >= src - 1 {
            (src - 1, src - 1, 0.0)
        } else {
            (i as usize, i as usize + 1, f - i)
        }
    };

    let mut out = vec![0f32; 3 * SIZE * SIZE];
    for dy in 0..SIZE {
        let (y0, y1, fy) = coord(dy, ch);
        for dx in 0..SIZE {
            let (x0, x1, fx) = coord(dx, cw);
            for (plane, c) in [2usize, 1, 0].into_iter().enumerate() {
                let top = px(x0, y0, c) * (1.0 - fx) + px(x1, y0, c) * fx;
                let bottom = px(x0, y1, c) * (1.0 - fx) + px(x1, y1, c) * fx;
                out[plane * SIZE * SIZE + dy * SIZE + dx] = (top * (1.0 - fy) + bottom * fy).round();
            }
        }
    }
    out
}
