//! Thin wrapper over ONNX Runtime: one float input, float outputs, CPU only.

use std::sync::OnceLock;

use anyhow::{Result, anyhow};
use ort::environment::Environment;
use ort::session::{Session, builder::GraphOptimizationLevel};
use ort::value::TensorRef;

pub struct Model {
    session: Session,
    shape: Vec<usize>,
}

fn err(e: impl std::fmt::Display) -> anyhow::Error {
    anyhow!("onnxruntime: {e}")
}

/// The process-wide runtime, with telemetry off.
fn environment() -> Result<&'static Environment> {
    static ENVIRONMENT: OnceLock<Environment> = OnceLock::new();
    if let Some(env) = ENVIRONMENT.get() {
        return Ok(env);
    }
    let env = ort::init().with_name("goofcam").with_telemetry(false).build().map_err(err)?;
    Ok(ENVIRONMENT.get_or_init(|| env))
}

impl Model {
    pub fn load(bytes: &[u8], shape: &[usize], threads: usize) -> Result<Self> {
        let session = Session::builder(environment()?)
            .map_err(err)?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(err)?
            .with_intra_threads(threads)
            .map_err(err)?
            // Spinning worker threads look like high CPU use for no real gain.
            .with_config_entry("session.intra_op.allow_spinning", "0")
            .map_err(err)?
            .commit_from_memory(bytes)
            .map_err(err)?;
        Ok(Self { session, shape: shape.to_vec() })
    }

    /// Runs the model and hands the output slices to `read`, in model order.
    pub fn run<R>(&mut self, input: &[f32], read: impl FnOnce(&[&[f32]]) -> R) -> Result<R> {
        let tensor = TensorRef::from_array_view((self.shape.clone(), input)).map_err(err)?;
        let outputs = self.session.run(ort::inputs!["input" => tensor]).map_err(err)?;
        let slices = (0..outputs.len())
            .map(|i| outputs[i].try_extract_tensor::<f32>().map(|(_, data)| data).map_err(err))
            .collect::<Result<Vec<_>>>()?;
        Ok(read(&slices))
    }
}
