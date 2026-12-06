//! Rust ports must reproduce the Python reference renders (click = 0).
use kd_dsp::{methods::METHODS, Hit};

const GOLDEN: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../spec/golden.json"
));

#[test]
fn rust_matches_python_reference() {
    let doc: serde_json::Value = serde_json::from_str(GOLDEN).unwrap();
    let sr = doc["sr"].as_f64().unwrap();
    let n = doc["n"].as_u64().unwrap() as usize;
    for m in METHODS {
        let entry = &doc["methods"][m.name()];
        assert_eq!(
            entry["spec"].as_array().unwrap().len(),
            m.n_params(),
            "{} param count",
            m.name()
        );
        for (ci, case) in entry["cases"].as_array().unwrap().iter().enumerate() {
            let p: Vec<f64> = case["params"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect();
            let head: Vec<f64> = case["head"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect();
            let tail: Vec<f64> = case["tail"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect();
            let mut hit = Hit::new(m, &p, sr, 1);
            let out: Vec<f64> = (0..n).map(|_| hit.tick()).collect();
            let mut worst = 0.0f64;
            for (i, h) in head.iter().enumerate() {
                worst = worst.max((out[i] - h).abs());
            }
            for (j, t) in tail.iter().enumerate() {
                worst = worst.max((out[256 + 8 * j] - t).abs());
            }
            eprintln!("{:11} case {} max abs error {:.3e}", m.name(), ci, worst);
            assert!(
                worst < 1e-5,
                "{} case {}: max abs error {:e}",
                m.name(),
                ci,
                worst
            );
        }
    }
}
