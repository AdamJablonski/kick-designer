//! The MPC's Rust port of the lab's note logic against what the lab itself computes
//! (tests/lab_fixtures.json, written by web/test/mpc_fixtures.mjs).
use kd_engine::layout::PATCH_LEN;
use kd_mpc::presets::Presets;
use kd_mpc::sound::*;
use serde::Deserialize;

#[derive(Deserialize)]
struct Case {
    preset: usize,
    op: String,
    note: i32,
    out: Vec<f64>,
}

#[test]
fn matches_the_lab() {
    let spec = Spec::load();
    let presets = Presets::load(&spec);
    let cases: Vec<Case> = serde_json::from_str(include_str!("lab_fixtures.json")).unwrap();
    for c in cases {
        let base = presets.list[c.preset].sound;
        let mut s = base;
        match c.op.as_str() {
            "transpose" => transpose(&spec, &mut s, c.note as f64),
            "aphex" => aphex_vary(
                &spec,
                &mut s,
                c.note,
                &Aphex {
                    on: true,
                    seed: 42,
                    depth: 0.5,
                    beaters: true,
                },
            ),
            "ghost" => ghost(&spec, &mut s, c.note),
            "mods" => apply_mods(&spec, &mut s, &random_mods(&spec, &base, 6, 0.5, 1234), 0.6),
            "wheel" => apply_wheel(&mut s, &random_wheel(3, 0.5, 99), -0.7),
            "morph" => {
                let mut other = base;
                let a = Aphex {
                    on: true,
                    seed: 7,
                    depth: 0.4,
                    beaters: true,
                };
                aphex_vary(&spec, &mut other, 9, &a);
                s = morph(&spec, &base, &other, 0.3);
            }
            op => panic!("unknown op {op}"),
        }
        let got = s.pack();
        for (i, (a, b)) in got.iter().zip(&c.out).enumerate().take(PATCH_LEN) {
            let (e, f) = (i / kd_engine::layout::STRIDE, i % kd_engine::layout::STRIDE);
            // bus globals, norms and the values of disabled elements are not part of the comparison
            let g = i.checked_sub(10 * kd_engine::layout::STRIDE);
            let bus = g.is_some_and(|g| (4..8).contains(&g) || g > 8);
            if bus || (e < 10 && (!s.el[e].enabled || f == 1 + 5 + 32 - 1)) {
                continue;
            }
            assert!(
                (a - b).abs() <= 1e-6 * (1.0 + b.abs()),
                "preset {} {} element {e} field {f}: {a} != {b}",
                c.preset,
                c.op
            );
        }
    }
}
