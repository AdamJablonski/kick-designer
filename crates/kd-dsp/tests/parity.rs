//! Rust ports must reproduce the Python reference renders (click = 0).
use kd_dsp::{methods::METHODS, Hit, Method};

const GOLDEN: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../spec/golden.json"
));

/// Sources written in Rust have no Python twin: their renders are kept as a reference of our own, so
/// that a change to the sound is noticed. After an intended change:
/// `KD_BLESS=1 cargo test --release -p kd-dsp --test parity`
const RUST_ONLY: [Method; 3] = [Method::Shaker, Method::Cymbal, Method::Pot];
const RUST_GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../spec/golden_rust.json");
const SPEC: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../spec/methods.json"
));

fn render(m: Method, p: &[f64], sr: f64, n: usize) -> Vec<f64> {
    let mut hit = Hit::new(m, p, sr, 1);
    (0..n)
        .map(|i| hit.tick_with(if i == 0 { 1.0 } else { 0.0 }))
        .collect()
}

#[test]
fn rust_only_sources_match_their_reference() {
    let spec: serde_json::Value = serde_json::from_str(SPEC).unwrap();
    let (sr, n) = (24000.0, 4096usize);
    if std::env::var_os("KD_BLESS").is_some() {
        let mut doc = serde_json::Map::new();
        for m in RUST_ONLY {
            let cases: Vec<serde_json::Value> = (0..4u32)
                .map(|case| {
                    // the middle of every range, then three spread points
                    let mut seed = 2024 + case;
                    let p: Vec<f64> = spec["methods"][m.name()]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|q| {
                            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                            let u = if case == 0 {
                                0.5
                            } else {
                                0.05 + 0.9 * seed as f64 / 4294967296.0
                            };
                            let (lo, hi) = (q["lo"].as_f64().unwrap(), q["hi"].as_f64().unwrap());
                            if q["scale"] == "log" {
                                lo * (hi / lo).powf(u)
                            } else {
                                lo + (hi - lo) * u
                            }
                        })
                        .collect();
                    let out = render(m, &p, sr, n);
                    let round = |x: f64| (x * 1e9).round() / 1e9;
                    serde_json::json!({
                        "params": p,
                        "head": out[..256].iter().map(|&x| round(x)).collect::<Vec<_>>(),
                        "tail": out[256..].iter().step_by(8).map(|&x| round(x)).collect::<Vec<_>>(),
                    })
                })
                .collect();
            doc.insert(m.name().into(), cases.into());
        }
        std::fs::write(RUST_GOLDEN, serde_json::to_string(&doc).unwrap()).unwrap();
    }
    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(RUST_GOLDEN).unwrap()).unwrap();
    let list = |v: &serde_json::Value| -> Vec<f64> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_f64().unwrap())
            .collect()
    };
    for m in RUST_ONLY {
        for (ci, case) in doc[m.name()].as_array().unwrap().iter().enumerate() {
            let p = list(&case["params"]);
            assert_eq!(p.len(), m.n_params(), "{} param count", m.name());
            let out = render(m, &p, sr, n);
            assert!(out.iter().all(|x| x.is_finite()), "{}", m.name());
            let got = out[..256].iter().chain(out[256..].iter().step_by(8));
            let want = list(&case["head"]).into_iter().chain(list(&case["tail"]));
            let worst = got.zip(want).fold(0.0f64, |w, (a, b)| w.max((a - b).abs()));
            assert!(
                worst < 1e-5,
                "{} case {ci}: max abs error {worst:e}",
                m.name()
            );
        }
    }
}

#[test]
fn rust_matches_python_reference() {
    let doc: serde_json::Value = serde_json::from_str(GOLDEN).unwrap();
    let sr = doc["sr"].as_f64().unwrap();
    let n = doc["n"].as_u64().unwrap() as usize;
    for m in METHODS.into_iter().filter(|m| !RUST_ONLY.contains(m)) {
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
