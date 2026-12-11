//! Known models: file, pixel normalisation, output, initial threshold.
//!
//! The threshold is the one measured on LFW (sites of 30 people, 3 enrolment
//! photos, at most 0.01% of strangers accepted); see
//! docs/adr/0001-face-recognition-model.md. It will be replaced
//! by the volunteer calibration.

pub const DETECTOR_FILE: &str = "face_detection_yunet_2026may.onnx";

#[derive(Debug, Clone, Copy)]
pub struct RecognizerSpec {
    pub name: &'static str,
    pub file: &'static str,
    /// ONNX model output.
    pub output: &'static str,
    /// RGB pixels normalised as (x - mean) / std.
    pub mean: f32,
    pub std: f32,
    pub threshold: f32,
    pub license: &'static str,
}

pub const RECOGNIZERS: &[RecognizerSpec] = &[
    RecognizerSpec {
        name: "sface_2021dec",
        file: "face_recognition_sface_2021dec.onnx",
        output: "fc1",
        mean: 0.0,
        std: 1.0,
        threshold: 0.52,
        license: "Apache-2.0",
    },
    RecognizerSpec {
        name: "edgeface_base",
        file: "edgeface_base.onnx",
        output: "embedding",
        mean: 127.5,
        std: 127.5,
        threshold: 0.39,
        license: "CC BY-NC-SA 4.0 (évaluation seulement)",
    },
    RecognizerSpec {
        name: "edgeface_xs_gamma_06",
        file: "edgeface_xs_gamma_06.onnx",
        output: "embedding",
        mean: 127.5,
        std: 127.5,
        threshold: 0.50,
        license: "CC BY-NC-SA 4.0 (évaluation seulement)",
    },
    RecognizerSpec {
        name: "adaface_ir101_webface4m",
        file: "adaface_ir101_webface4m.onnx",
        output: "embedding",
        mean: 127.5,
        std: 127.5,
        threshold: 0.38,
        license: "licence de WebFace4M (évaluation seulement)",
    },
];

pub fn recognizer_spec(name: &str) -> Option<&'static RecognizerSpec> {
    RECOGNIZERS.iter().find(|s| s.name == name)
}
