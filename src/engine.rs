//! Inference engine for ONNX models.
//!
//! By default **tract** (Sonos), in pure Rust: nothing to download or install
//! alongside the binary. With `--no-default-features --features ort`, **ONNX
//! Runtime** (C++) instead, to compare on another machine. Both
//! give the same outputs (differences of the order of 1e-6, see ADR 0002).
//!
//! Each model has a single NCHW f32 input; outputs are read by name.

use std::path::Path;

use anyhow::{Context, Result, bail};

#[cfg(not(any(feature = "tract", feature = "ort")))]
compile_error!("activer la fonctionnalité `tract` (défaut) ou `ort`");

/// Outputs of a model, in ONNX graph order.
pub struct Outputs(Vec<(String, Vec<f32>)>);

impl Outputs {
    pub fn get(&self, name: &str) -> Result<&[f32]> {
        match self.0.iter().find(|(n, _)| n == name) {
            Some((_, v)) => Ok(v),
            None => bail!("sortie {name} absente (sorties : {:?})", self.0.iter().map(|(n, _)| n).collect::<Vec<_>>()),
        }
    }
}

// --- tract --------------------------------------------------------------------

#[cfg(all(feature = "tract", not(feature = "ort")))]
mod imp {
    use std::{collections::HashMap, sync::Arc};

    use tract_onnx::prelude::*;

    use super::*;

    /// Context shared by the models: nothing to initialise for tract.
    #[derive(Clone, Default)]
    pub struct Engine;

    impl Engine {
        pub fn new() -> Result<Self> {
            Ok(Self)
        }
        pub const NAME: &'static str = "tract";
    }

    /// At most this many input sizes kept in cache: beyond that, start from scratch.
    const MAX_PLANS: usize = 8;

    /// tract optimises a model for a given input size. Detection
    /// receives images of varying sizes (depending on the camera): we keep one
    /// plan per size encountered, in practice one or two.
    pub struct Model {
        proto: InferenceModel,
        outputs: Vec<String>,
        plans: HashMap<[usize; 4], Arc<TypedRunnableModel>>,
    }

    impl Model {
        /// `threads` is ignored: tract computes on one core per call; the
        /// parallelism comes from the workers (`FACE_UNLOCK_WORKERS`).
        pub fn load(_: &Engine, path: &Path, _input: &str, _threads: usize) -> Result<Self> {
            let proto = tract_onnx::onnx()
                .model_for_path(path)
                .with_context(|| format!("chargement de {}", path.display()))?;
            let outputs = proto
                .output_outlets()?
                .iter()
                .map(|&o| proto.outlet_label(o).map_or_else(|| proto.node(o.node).name.clone(), str::to_owned))
                .collect();
            Ok(Self { proto, outputs, plans: HashMap::new() })
        }

        fn plan(&mut self, shape: [usize; 4]) -> Result<Arc<TypedRunnableModel>> {
            if let Some(p) = self.plans.get(&shape) {
                return Ok(p.clone());
            }
            if self.plans.len() >= MAX_PLANS {
                self.plans.clear();
            }
            let plan = self
                .proto
                .clone()
                .with_input_fact(0, f32::fact(shape).into())?
                .into_optimized()?
                .into_runnable()?;
            self.plans.insert(shape, plan.clone());
            Ok(plan)
        }

        pub fn run(&mut self, shape: [usize; 4], data: &[f32]) -> Result<Outputs> {
            let input = Tensor::from_shape(&shape, data)?;
            let out = self.plan(shape)?.run(tvec!(input.into()))?;
            let values = out
                .iter()
                .map(|t| Ok(t.to_plain_array_view::<f32>()?.iter().copied().collect()))
                .collect::<TractResult<Vec<Vec<f32>>>>()?;
            Ok(Outputs(self.outputs.iter().cloned().zip(values).collect()))
        }
    }
}

// --- ONNX Runtime -------------------------------------------------------------

#[cfg(feature = "ort")]
mod imp {
    use ort::{environment::Environment, session::Session, value::TensorRef};

    use super::*;

    #[derive(Clone)]
    pub struct Engine(Environment);

    impl Engine {
        pub fn new() -> Result<Self> {
            Ok(Self(ort::init().with_name("face-rs").build().context("ONNX Runtime")?))
        }
        pub const NAME: &'static str = "onnxruntime";
    }

    pub struct Model {
        session: Session,
        input: String,
    }

    impl Model {
        /// Session on the CPU.
        ///
        /// Important: by default, `ort` sets automatic hardware selection to
        /// "maximum efficiency", that is, the NPU if there is
        /// one. On a Mac, ONNX Runtime then hands the model to the Neural
        /// Engine (CoreML), in half precision: the EdgeFace templates
        /// become wrong and change from one call to the next. So we force the CPU.
        pub fn load(engine: &Engine, path: &Path, input: &str, threads: usize) -> Result<Self> {
            fn open(env: &Environment, path: &Path, threads: usize) -> ort::Result<Session> {
                Session::builder(env)?
                    .with_auto_device(ort::session::builder::AutoDevicePolicy::PreferCPU)?
                    .with_intra_threads(threads)?
                    .with_inter_threads(1)?
                    .commit_from_file(path)
            }
            let session = open(&engine.0, path, threads).with_context(|| format!("chargement de {}", path.display()))?;
            Ok(Self { session, input: input.to_owned() })
        }

        pub fn run(&mut self, shape: [usize; 4], data: &[f32]) -> Result<Outputs> {
            let x = ndarray::ArrayView4::from_shape(shape, data)?;
            let out = self.session.run(ort::inputs![self.input.as_str() => TensorRef::from_array_view(x)?])?;
            let values = out
                .iter()
                .map(|(name, v)| Ok((name.to_owned(), v.try_extract_tensor::<f32>()?.1.to_vec())))
                .collect::<Result<Vec<_>>>()?;
            Ok(Outputs(values))
        }
    }
}

pub use imp::{Engine, Model};
