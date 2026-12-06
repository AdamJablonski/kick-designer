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
            // resonators are driven by a unit impulse (= no beater); other methods ignore it
            let out: Vec<f64> = (0..n)
                .map(|i| hit.tick_with(if i == 0 { 1.0 } else { 0.0 }))
                .collect();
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

#[test]
fn beater_contact_and_tone_match_python_reference() {
    use kd_dsp::beater::{BeaterKind, Contact, ToneFilter};
    let doc: serde_json::Value = serde_json::from_str(GOLDEN).unwrap();
    for c in doc["beater"].as_array().unwrap() {
        let kind = BeaterKind::from_index(c["kind"].as_u64().unwrap() as usize);
        let (h, v, sr) = (
            c["hardness"].as_f64().unwrap(),
            c["velocity"].as_f64().unwrap(),
            c["sr"].as_f64().unwrap(),
        );
        let get = |k: &str| -> Vec<f64> {
            c[k].as_array()
                .unwrap()
                .iter()
                .map(|x| x.as_f64().unwrap())
                .collect()
        };
        let (force, layer, tone) = (get("force"), get("layer"), get("tone"));
        let mut ct = Contact::new(kind, h, v, sr, 1);
        let mut worst = 0.0f64;
        for i in 0..force.len() {
            let (f, l) = ct.tick();
            worst = worst.max((f - force[i]).abs()).max((l - layer[i]).abs());
        }
        let mut tf = ToneFilter::new(kind, h, v, c["tone_mix"].as_f64().unwrap(), sr);
        for (i, t) in tone.iter().enumerate() {
            worst = worst.max((tf.tick(if i == 0 { 1.0 } else { 0.0 }) - t).abs());
        }
        eprintln!("{:11} h={h} v={v} max abs error {worst:.3e}", kind.name());
        assert!(worst < 1e-6, "{} h={h} v={v}: {worst:e}", kind.name());
    }
}
