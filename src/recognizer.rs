//! Template of the aligned face (SFace, EdgeFace, AdaFace…), with unit norm.

use std::path::Path;

use anyhow::Result;
use image::RgbImage;

use crate::{
    align::SIZE,
    engine::{Engine, Model},
    models::RecognizerSpec,
};

pub struct Recognizer {
    model: Model,
    spec: &'static RecognizerSpec,
}

impl Recognizer {
    pub fn load(engine: &Engine, dir: &Path, spec: &'static RecognizerSpec, threads: usize) -> Result<Self> {
        let model = Model::load(engine, &dir.join(spec.file), "data", threads)?;
        Ok(Self { model, spec })
    }

    /// `aligned`: aligned 112x112 face in RGB.
    pub fn embed(&mut self, aligned: &RgbImage) -> Result<Vec<f32>> {
        let n = SIZE as usize;
        let plane = n * n;
        let mut data = vec![0f32; 3 * plane];
        let (mean, std) = (self.spec.mean, self.spec.std);
        for (i, px) in aligned.as_raw().as_chunks::<3>().0.iter().enumerate() {
            for c in 0..3 {
                data[c * plane + i] = (px[c] as f32 - mean) / std;
            }
        }
        let outputs = self.model.run([1, 3, n, n], &data)?;
        Ok(normalize(outputs.get(self.spec.output)?))
    }
}

pub fn normalize(v: &[f32]) -> Vec<f32> {
    let norm = v.iter().map(|a| a * a).sum::<f32>().sqrt();
    v.iter().map(|a| a / norm).collect()
}

pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Mean of templates, renormalised to unit norm.
pub fn mean_embedding(embs: &[Vec<f32>]) -> Vec<f32> {
    let mut acc = vec![0.0f32; embs[0].len()];
    for e in embs {
        acc.iter_mut().zip(e).for_each(|(a, x)| *a += x);
    }
    normalize(&acc)
}
