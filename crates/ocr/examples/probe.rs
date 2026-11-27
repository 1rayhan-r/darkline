//! Model throughput probe: cargo run --release --example probe -- <model dir name>...
use rten::Model;
use rten_tensor::prelude::*;
use rten_tensor::NdTensor;
use std::time::Instant;

fn main() {
    let dir = reader_ocr::default_models_dir();
    for name in std::env::args().skip(1) {
        let model = Model::load_file(dir.join(&name).join("inference.onnx")).unwrap();
        let shapes: Vec<[usize; 4]> = if name.contains("det") {
            vec![[1, 3, 1280, 992], [1, 3, 2048, 1600], [1, 3, 3296, 2560]]
        } else {
            vec![[1, 3, 48, 1600], [4, 3, 48, 1600], [16, 3, 48, 1600], [16, 3, 48, 400], [64, 3, 48, 400]]
        };
        for s in shapes {
            let input = NdTensor::<f32, 4>::full(s, 0.1);
            model.run_one(input.view().into(), None).unwrap();
            let t = Instant::now();
            let n = 2;
            for _ in 0..n { model.run_one(input.view().into(), None).unwrap(); }
            let el = t.elapsed() / n;
            let px = (s[0] * s[2] * s[3]) as f64 / 1e6;
            println!("{name:28} {:?}: {:>8.1?}  ({:.1} ms/Mpx)", s, el, el.as_secs_f64() * 1e3 / px);
        }
    }
}
