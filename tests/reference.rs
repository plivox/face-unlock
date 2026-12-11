//! The Rust pipeline must give the same result as the Python service.
//!
//! The data (`tests/data`) was written by the Python prototype, removed
//! since: PNG images (same pixels on both sides) and its results. It is
//! frozen; this test keeps the Rust pipeline aligned with it.

use std::path::{Path, PathBuf};

use face_rs::{
    models::recognizer_spec,
    pipeline::{Analyzer, EmbedWhen, Pick},
    recognizer::dot,
};
use serde_json::Value;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn f(v: &Value) -> f32 {
    v.as_f64().expect("nombre") as f32
}

#[test]
fn matches_python_service() {
    let data = root().join("tests/data");
    let models = root().join("models");
    let golden: Value = serde_json::from_str(&std::fs::read_to_string(data.join("golden.json")).unwrap()).unwrap();
    let env = face_rs::engine::Engine::new().unwrap();

    for (model, expected) in golden.as_object().unwrap() {
        let spec = recognizer_spec(model).unwrap();
        let mut analyzer = Analyzer::load(&env, &models, spec, 1).unwrap();
        assert_eq!(analyzer.model_id, expected["model_id"].as_str().unwrap(), "model_id");

        for (name, case) in expected["cases"].as_object().unwrap() {
            let img = image::open(data.join(format!("{name}.png"))).unwrap().to_rgb8();
            let r = analyzer.analyze_with(&img, Pick::Largest, EmbedWhen::Always, true).unwrap();
            let ctx = format!("{model} / {name}");
            assert_eq!(r.faces_count as u64, case["faces_count"].as_u64().unwrap(), "{ctx} : nombre de visages");
            let Some(face) = r.face else { continue };

            // Detection on a downscaled image uses a different filter from OpenCV (INTER_AREA):
            // wider tolerance for the 1280x720 capture.
            let resized = img.width().max(img.height()) > 640;
            let (tol_px, min_cos) = if resized { (2.0, 0.99) } else { (0.5, 0.999) };

            for (got, want) in face.bbox.iter().zip(case["bbox"].as_array().unwrap()) {
                assert!((got - f(want)).abs() < tol_px, "{ctx} : cadre {:?} ≠ {}", face.bbox, case["bbox"]);
            }
            for (got, want) in face.landmarks.iter().zip(case["landmarks"].as_array().unwrap()) {
                let want = want.as_array().unwrap();
                assert!((got[0] - f(&want[0])).abs() < tol_px && (got[1] - f(&want[1])).abs() < tol_px,
                        "{ctx} : points {:?} ≠ {}", face.landmarks, case["landmarks"]);
            }
            assert!((face.score - f(&case["score"])).abs() < 2e-3, "{ctx} : score");

            let want: Vec<f32> = case["embedding"].as_array().unwrap().iter().map(f).collect();
            let cos = dot(r.embedding.as_ref().unwrap(), &want);

            // Passive liveness: same score, up to resize rounding (OpenCV computes
            // in fixed point). The downscaled capture does not crop to the exact same pixel.
            let live = r.liveness.expect("modèles de vivacité présents");
            let want_live = f(&case["liveness"]);
            println!("{ctx:<32} cosinus Rust/Python {cos:.6}  vivacité {live:.4} / {want_live:.4}");
            assert!(cos > min_cos, "{ctx} : cosinus {cos}");
            assert!((live - want_live).abs() < if resized { 0.05 } else { 0.02 }, "{ctx} : vivacité {live} ≠ {want_live}");

            let q = r.quality.unwrap();
            let wq = &case["quality"];
            assert_eq!(q.ok, wq["ok"].as_bool().unwrap(), "{ctx} : qualité {q:?} ≠ {wq}");
            assert!((q.yaw - f(&wq["yaw"])).abs() < 0.01, "{ctx} : lacet");
            assert!((q.brightness as f32 - f(&wq["brightness"])).abs() < 1.5, "{ctx} : luminosité");
            assert!((q.sharpness as f32 / f(&wq["sharpness"]) - 1.0).abs() < 0.1, "{ctx} : netteté");
        }
    }
}
