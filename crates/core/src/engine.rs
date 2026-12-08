//! Runs BiRefNet through ONNX Runtime and returns the matte at the model's own size.

use std::path::Path;

use image::{RgbImage, imageops};
use ort::environment::Environment;
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use ort::value::Tensor;

use crate::{ModelId, Result};

const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const STD: [f32; 3] = [0.229, 0.224, 0.225];

/// The model's answer: opacity per pixel of the picture squeezed to `w`×`h`, and that picture.
pub struct Matte {
    pub w: usize,
    pub h: usize,
    /// 0..1, row by row.
    pub alpha: Vec<f32>,
    /// RGB 0..1 interleaved, the pixels the model saw.
    pub guide: Vec<f32>,
}

pub struct Engine {
    env: Environment,
    loaded: Option<(ModelId, Session, usize, usize)>,
}

impl Engine {
    pub fn new() -> Result<Self> {
        let env = ort::init()
            .with_name("tachnen")
            .build()
            .map_err(|e| format!("Không khởi động được ONNX Runtime: {e}"))?;
        Ok(Self { env, loaded: None })
    }

    pub fn is_loaded(&self, model: ModelId) -> bool {
        self.loaded.as_ref().is_some_and(|l| l.0 == model)
    }

    /// Reads the model file; slow the first time, so callers report it as its own step.
    pub fn load(&mut self, model: ModelId, file: &Path) -> Result<()> {
        if self.is_loaded(model) {
            return Ok(());
        }
        self.loaded = None; // free the old model before reading the next
        let fail = |e| format!("Không mở được model: {e}");
        // Runs on the processor. Core ML cannot take this network: its Neural Engine compiler does
        // not finish and its GPU compiler rejects the deformable convolutions. `ort`'s `api-22`
        // feature and later would let ONNX Runtime pick Core ML by itself, so it stays off.
        let session = Session::builder(&self.env)
            .map_err(|e| fail(e.to_string()))?
            .with_execution_providers([ort::ep::CPU::default().build()])
            .map_err(|e| fail(e.to_string()))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| fail(e.to_string()))?
            .commit_from_file(file)
            .map_err(|e| fail(e.to_string()))?;
        // NCHW; exports with a free size are run at the size BiRefNet was trained on.
        let dims = session.inputs()[0].dtype().tensor_shape().map(|s| s.to_vec()).unwrap_or_default();
        let side = |i: usize| dims.get(i).copied().filter(|&d| d > 0).map_or(1024, |d| d as usize);
        self.loaded = Some((model, session, side(3), side(2)));
        Ok(())
    }

    pub fn matte(&mut self, rgb: &RgbImage) -> Result<Matte> {
        let (_, session, w, h) = self.loaded.as_mut().ok_or("Chưa mở model")?;
        let (w, h) = (*w, *h);
        let small = imageops::resize(rgb, w as u32, h as u32, imageops::FilterType::Triangle);
        let guide: Vec<f32> = small.as_raw().iter().map(|&v| f32::from(v) / 255.0).collect();
        let mut input = vec![0f32; 3 * w * h];
        for (i, px) in guide.as_chunks::<3>().0.iter().enumerate() {
            for c in 0..3 {
                input[c * w * h + i] = (px[c] - MEAN[c]) / STD[c];
            }
        }
        let fail = |e: ort::Error| format!("Model chạy lỗi: {e}");
        let tensor = Tensor::from_array(([1usize, 3, h, w], input)).map_err(fail)?;
        let outputs = session.run(ort::inputs![tensor]).map_err(fail)?;
        // BiRefNet returns its finest prediction last, as logits.
        let (shape, logits) = outputs[outputs.len() - 1].try_extract_tensor::<f32>().map_err(fail)?;
        if logits.len() != w * h {
            return Err(format!("Model trả về kích thước lạ: {shape:?}"));
        }
        let alpha = logits.iter().map(|&v| 1.0 / (1.0 + (-v).exp())).collect();
        Ok(Matte { w, h, alpha, guide })
    }
}
