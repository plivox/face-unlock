//! Inference workers.
//!
//! A loaded model is used by only one thread at a time (`run` takes
//! `&mut self`, and tract keeps one plan per input size). Each worker
//! therefore owns its own models (an `Analyzer`) and processes tasks from a
//! bounded queue. If the queue
//! is full, the task is rejected immediately (`Busy`) rather than making
//! the tablet wait.

use std::{panic::AssertUnwindSafe, path::PathBuf, thread};

use anyhow::{Context, Result};
use crossbeam_channel::{Sender, TrySendError, bounded};
use tokio::sync::oneshot;

use crate::{engine::Engine, models::RecognizerSpec, pipeline::Analyzer};

type Job = Box<dyn FnOnce(&mut Analyzer) + Send>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoolError {
    /// All workers are busy and the queue is full.
    Busy,
    /// The worker has stopped (fatal error).
    Gone,
}

#[derive(Clone)]
pub struct Pool {
    tx: Sender<Job>,
    pub workers: usize,
    pub threads: usize,
    pub model_id: String,
    pub spec: &'static RecognizerSpec,
    /// The passive liveness models are present.
    pub has_liveness: bool,
    /// ONNX models directory (to describe them to the administration).
    pub models_dir: PathBuf,
}

impl Pool {
    pub fn start(
        models_dir: PathBuf,
        spec: &'static RecognizerSpec,
        workers: usize,
        threads: usize,
        queue: usize,
    ) -> Result<Self> {
        let env = Engine::new()?;
        let (tx, rx) = bounded::<Job>(queue);
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(String, bool)>>();
        for i in 0..workers {
            let (rx, env, dir, ready) = (rx.clone(), env.clone(), models_dir.clone(), ready_tx.clone());
            thread::Builder::new().name(format!("inference-{i}")).spawn(move || {
                // Models are loaded once per worker, at startup.
                let mut analyzer = match Analyzer::load(&env, &dir, spec, threads) {
                    Ok(a) => {
                        let _ = ready.send(Ok((a.model_id.clone(), a.has_liveness())));
                        a
                    }
                    Err(e) => {
                        let _ = ready.send(Err(e));
                        return;
                    }
                };
                for job in rx {
                    if std::panic::catch_unwind(AssertUnwindSafe(|| job(&mut analyzer))).is_err() {
                        tracing::error!("une tâche d'inférence a paniqué");
                    }
                }
            })?;
        }
        drop(ready_tx);
        let (mut model_id, mut has_liveness) = (String::new(), false);
        for _ in 0..workers {
            (model_id, has_liveness) = ready_rx.recv().context("travailleur arrêté au démarrage")??;
        }
        Ok(Self { tx, workers, threads, model_id, spec, has_liveness, models_dir })
    }

    /// Runs `f` on a free worker.
    pub async fn run<R: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Analyzer) -> R + Send + 'static,
    ) -> Result<R, PoolError> {
        let (otx, orx) = oneshot::channel();
        let job: Job = Box::new(move |a| {
            let _ = otx.send(f(a));
        });
        match self.tx.try_send(job) {
            Ok(()) => orx.await.map_err(|_| PoolError::Gone),
            Err(TrySendError::Full(_)) => Err(PoolError::Busy),
            Err(TrySendError::Disconnected(_)) => Err(PoolError::Gone),
        }
    }
}
