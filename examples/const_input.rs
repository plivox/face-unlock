//! Diagnostic: output of a template model for a constant input, depending on session options.
//!
//!     ORT_DYLIB_PATH=… cargo run --release --example const_input -- edgeface_base.onnx embedding
use ndarray::Array4;
use ort::{session::Session, value::TensorRef};

fn first5(s: &mut Session, out: &str) -> Vec<f32> {
    let x = Array4::<f32>::from_elem((1, 3, 112, 112), 0.25);
    let o = s.run(ort::inputs!["data" => TensorRef::from_array_view(&x).unwrap()]).unwrap();
    o[out].try_extract_tensor::<f32>().unwrap().1[..5].to_vec()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let path = root.join("models").join(&args[1]);
    let env = ort::init().build().unwrap();

    let mut plain = Session::builder(&env).unwrap().commit_from_file(&path).unwrap();
    println!("sans option   {:?}", first5(&mut plain, &args[2]));
    println!("sans option   {:?}", first5(&mut plain, &args[2]));

    // Our options (CPU forced): see `engine::Model::load`.
    let engine = face_rs::engine::Engine::new().unwrap();
    let mut ours = face_rs::engine::Model::load(&engine, &path, "data", 1).unwrap();
    let x = vec![0.25f32; 3 * 112 * 112];
    for _ in 0..2 {
        println!("nos options   {:?}", &ours.run([1, 3, 112, 112], &x).unwrap().get(&args[2]).unwrap()[..5]);
    }
}
