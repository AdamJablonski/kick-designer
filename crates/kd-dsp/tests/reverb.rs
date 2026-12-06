use kd_dsp::reverb::{Reverb, ReverbKind, ReverbSettings};

const SR: f64 = 24000.0;

fn impulse_response(kind: ReverbKind, time: f64, damp: f64, secs: f64) -> Vec<f64> {
    let mut rv = Box::new(Reverb::new_const());
    rv.configure(
        ReverbSettings {
            kind,
            time,
            mix: 1.0,
            damp,
        },
        SR,
    );
    (0..(secs * SR) as usize)
        .map(|i| rv.tick(if i == 0 { 1.0 } else { 0.0 }))
        .collect()
}

/// RT60 from Schroeder backward integration, fitting -5..-25 dB and extrapolating.
fn rt60(h: &[f64]) -> f64 {
    let mut edc = vec![0.0; h.len()];
    let mut acc = 0.0;
    for i in (0..h.len()).rev() {
        acc += h[i] * h[i];
        edc[i] = acc;
    }
    let db: Vec<f64> = edc.iter().map(|e| 10.0 * (e / edc[0]).log10()).collect();
    let t5 = db.iter().position(|d| *d < -5.0).unwrap();
    let t25 = db.iter().position(|d| *d < -25.0).unwrap();
    3.0 * (t25 - t5) as f64 / SR // 20 dB of decay measured, 60 dB wanted
}

const DEFAULTS: [(ReverbKind, f64); 3] = [
    (ReverbKind::Room, 0.8),
    (ReverbKind::Hall, 4.0),
    (ReverbKind::Plate, 2.0),
];

#[test]
fn decay_time_matches_the_setting_without_damping() {
    for (k, t) in DEFAULTS {
        let got = rt60(&impulse_response(k, t, 0.0, t * 4.0));
        assert!(
            (got / t - 1.0).abs() < 0.08,
            "{k:?}: asked {t} s, measured {got:.2} s"
        );
    }
    let hall = rt60(&impulse_response(ReverbKind::Hall, 2.0, 0.0, 10.0));
    assert!((hall / 2.0 - 1.0).abs() < 0.08, "hall at 2 s: {hall:.2}");
}

#[test]
fn wet_level_is_normalised_and_damping_darkens() {
    for (k, t) in DEFAULTS {
        let e: f64 = impulse_response(k, t, 0.0, t * 4.0)
            .iter()
            .map(|x| x * x)
            .sum();
        assert!(e > 0.6 && e < 1.7, "{k:?}: impulse energy {e:.3}");
    }
    let bright: f64 = impulse_response(ReverbKind::Hall, 4.0, 0.0, 12.0)
        .iter()
        .map(|x| x * x)
        .sum();
    let dark: f64 = impulse_response(ReverbKind::Hall, 4.0, 0.6, 12.0)
        .iter()
        .map(|x| x * x)
        .sum();
    assert!(
        dark < 0.8 * bright,
        "damping should remove energy: {dark} vs {bright}"
    );
}

#[test]
fn off_is_silent_stable_and_resettable() {
    let h = impulse_response(ReverbKind::Off, 4.0, 0.4, 1.0);
    assert!(h.iter().all(|x| *x == 0.0));
    // long noisy run stays finite and bounded
    let mut rv = Box::new(Reverb::new_const());
    rv.configure(
        ReverbSettings {
            kind: ReverbKind::Hall,
            time: 10.0,
            mix: 1.0,
            damp: 0.1,
        },
        SR,
    );
    let mut state = 12345u64;
    let mut peak = 0.0f64;
    for _ in 0..(SR as usize * 60) {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let x = ((state >> 33) as f64 / (1u64 << 31) as f64) - 0.5;
        let y = rv.tick(x);
        assert!(y.is_finite());
        peak = peak.max(y.abs());
    }
    assert!(peak < 20.0, "peak {peak}");
    rv.reset();
    assert!(
        (0..1000).all(|_| rv.tick(0.0) == 0.0),
        "reset must silence the tail"
    );
}
