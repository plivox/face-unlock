//! Analysis times in Rust (comparable with the ADR 0001 measurements, made with the Python reference).
//!
//!     cargo run --release --example bench -- [model…]
//!
//! Measures, on a 640x360 capture (what the demo sends) and on the 512x512 image:
//! detection alone, then the full analysis with template, with 1 and 4 threads.

use std::time::Instant;

use face_rs::{
    models::recognizer_spec,
    pipeline::{Analyzer, EmbedWhen, Pick},
};

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

fn main() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut models: Vec<String> = std::env::args().skip(1).collect();
    if models.is_empty() {
        models = vec!["sface_2021dec".into(), "edgeface_base".into()];
    }
    let lena = image::open(root.join("tests/data/lena.png")).unwrap().to_rgb8();
    let frame = image::imageops::thumbnail(&image::open(root.join("tests/data/frame_1280.png")).unwrap().to_rgb8(), 640, 360);
    let env = face_rs::engine::Engine::new().unwrap();
    println!("moteur : {}", face_rs::engine::Engine::NAME);

    println!("{:<16} {:>8} {:<12} {:>12} {:>14} {:>16}", "modèle", "threads", "image", "détection", "analyse comp.", "+ vivacité pass.");
    for name in &models {
        let spec = recognizer_spec(name).expect("modèle inconnu");
        for threads in [1, 4] {
            let mut a = Analyzer::load(&env, &root.join("models"), spec, threads).unwrap();
            for (label, img) in [("640x360", &frame), ("512x512", &lena)] {
                let mut run = |embed, live| {
                    for _ in 0..10 {
                        a.analyze_with(img, Pick::Largest, embed, live).unwrap();
                    }
                    median((0..100).map(|_| {
                        let t = Instant::now();
                        a.analyze_with(img, Pick::Largest, embed, live).unwrap();
                        t.elapsed().as_secs_f64() * 1000.0
                    }).collect())
                };
                let detect = run(EmbedWhen::Never, false);
                let full = run(EmbedWhen::Always, false);
                let with_live = run(EmbedWhen::Always, true);
                println!("{name:<16} {threads:>8} {label:<12} {detect:>9.1} ms {full:>11.1} ms {with_live:>13.1} ms");
            }
        }
    }
}
