//! The master-bus effects (granular smear, tuned comb, sample math): their screen ranges, saved
//! form and the lab's starting points.
use kd_dsp::samplefx::{MAX_K, OPS, QUIRKS, SOURCES, STAGES};
use kd_dsp::{GrainSettings, MathSettings, Stage, TuneSettings};
use kd_engine::layout::{GLOBALS_FX, GLOBALS_V1};

/// The granular knobs, in the order of the lab's `GRAIN_FIELDS`: id, screen name, low, high.
pub const GRAIN: [(&str, &str, f64, f64); 7] = [
    ("gramt", "Grain Amt", 0.0, 1.0),
    ("grsize", "Grain ms", 20.0, 500.0),
    ("grdens", "Grain /s", 5.0, 100.0),
    ("grspray", "Grain Spray", 0.0, 1500.0),
    ("grjit", "Grain Cents", 0.0, 100.0),
    ("grrev", "Grain Rev", 0.0, 1.0),
    ("groct", "Grain Oct", 0.0, 1.0),
];

pub fn grain_get(g: &GrainSettings, i: usize) -> f64 {
    [
        g.amount,
        g.size_ms,
        g.density,
        g.spray_ms,
        g.jitter_ct,
        g.reverse,
        g.octave,
    ][i]
}

pub fn grain_set(g: &mut GrainSettings, i: usize, v: f64) {
    *[
        &mut g.amount,
        &mut g.size_ms,
        &mut g.density,
        &mut g.spray_ms,
        &mut g.jitter_ct,
        &mut g.reverse,
        &mut g.octave,
    ][i] = v;
}

/// A stage's "samples back" on a knob that is fine near zero, as in the lab.
pub fn k_to_unit(k: u32) -> f64 {
    f64::from(k).ln_1p() / f64::from(MAX_K).ln_1p()
}

pub fn unit_to_k(u: f64) -> u32 {
    (u.clamp(0.0, 1.0) * f64::from(MAX_K).ln_1p())
        .exp_m1()
        .round() as u32
}

/// The lab's "start from" buttons: id, caption, stages as (op, source, k, amount).
type Start = (
    &'static str,
    &'static [(&'static str, &'static str, u32, f64)],
);
pub const STARTS: [Start; 7] = [
    (
        "Difference",
        &[("−", "input", 1, 1.0), ("gain", "input", 1, 0.75)],
    ),
    ("Fuzz", &[("curve", "input", 1, 0.12)]),
    (
        "Tail cutter",
        &[("curve", "input", 1, 0.9), ("gain", "input", 1, 0.25)],
    ),
    ("Fold", &[("fold", "input", 1, 0.4)]),
    ("Edge", &[("−", "output", 1, 0.95)]),
    (
        "Tuned comb",
        &[("+", "output", 436, 0.9), ("mix", "input", 1, 0.5)],
    ),
    (
        "Dust",
        &[
            ("hold", "input", 12, 0.5),
            ("crush", "input", 1, 0.3),
            ("xor", "input", 97, 0.35),
        ],
    ),
];

fn index(list: &[&str], name: &str) -> u8 {
    list.iter().position(|x| *x == name).unwrap_or(0) as u8
}

pub fn start_stages(i: usize) -> [Stage; STAGES] {
    let mut out = [Stage::OFF; STAGES];
    if let Some((_, list)) = STARTS.get(i) {
        for (d, &(op, src, k, amount)) in out.iter_mut().zip(list.iter()) {
            *d = Stage {
                op: index(&OPS, op),
                src: index(&SOURCES, src),
                k,
                amount,
            };
        }
    }
    out
}

/// The effects as the lab packs them after its older globals. Unlike the lab, freeze is saved too:
/// the MPC restores every switch with the project.
pub const SAVED: usize = GLOBALS_FX - GLOBALS_V1;

pub fn save(g: &GrainSettings, t: &TuneSettings, m: &MathSettings) -> Vec<f64> {
    let mut a = vec![
        g.amount,
        g.size_ms,
        g.density,
        g.spray_ms,
        g.jitter_ct,
        g.reverse,
        g.octave,
        f64::from(u8::from(g.freeze)),
        t.amount,
        t.note,
        t.ring,
        f64::from(m.quirk),
        m.amount,
        m.speed,
        m.mix,
    ];
    for s in &m.stages {
        a.extend([f64::from(s.op), f64::from(s.src), f64::from(s.k), s.amount]);
    }
    a
}

/// The reverse of [`save`]; a project from before the effects has none and keeps them off.
pub fn load(a: &[f64]) -> (GrainSettings, TuneSettings, MathSettings) {
    let (mut g, mut t, mut m) = (GrainSettings::OFF, TuneSettings::OFF, MathSettings::OFF);
    if a.len() < SAVED || a.iter().any(|v| !v.is_finite()) {
        return (g, t, m);
    }
    for (i, &v) in a.iter().take(GRAIN.len()).enumerate() {
        grain_set(&mut g, i, v);
    }
    g.freeze = a[7] >= 0.5;
    (t.amount, t.note, t.ring) = (a[8], a[9], a[10]);
    m.quirk = (a[11] as usize).min(QUIRKS.len() - 1) as u8;
    (m.amount, m.speed, m.mix) = (
        a[12].clamp(0.0, 1.0),
        a[13].clamp(0.0, 1.0),
        a[14].clamp(0.0, 1.0),
    );
    for (i, s) in m.stages.iter_mut().enumerate() {
        let v = &a[15 + 4 * i..19 + 4 * i];
        *s = Stage {
            op: (v[0] as usize).min(OPS.len() - 1) as u8,
            src: (v[1] as usize).min(SOURCES.len() - 1) as u8,
            k: v[2].clamp(0.0, f64::from(MAX_K)) as u32,
            amount: v[3].clamp(0.0, 1.0),
        };
    }
    (g.clamped(), t.clamped(), m)
}

/// One column of the math written out, "B = A+0.50*x[1]"; column `STAGES` is the quirk after them.
pub fn formula(m: &MathSettings, col: usize) -> String {
    if col >= STAGES {
        let quirk = QUIRKS.get(m.quirk as usize).copied().unwrap_or("off");
        return if m.quirk == 0 {
            "out = D".into()
        } else {
            format!("out = D > {quirk}")
        };
    }
    let names = ["A", "B", "C", "D"];
    let prev = if col == 0 { "x" } else { names[col - 1] };
    let s = &m.stages[col];
    let op = OPS.get(s.op as usize).copied().unwrap_or("off");
    let a = s.amount;
    let v = match s.src {
        0 if s.k == 0 => "x".to_string(),
        0 => format!("x[{}]", s.k),
        1 => format!("y[{}]", s.k.max(1)),
        2 => prev.to_string(),
        _ => "1".to_string(),
    };
    let text = match op {
        "off" => prev.to_string(),
        "+" | "−" => format!("{prev}{op}{a:.2}·{v}"),
        "×" | "mix" | "min" | "max" | "xor" => format!("{op}({prev},{v}) {a:.2}"),
        "hold" => format!("hold({prev},{})", s.k.max(1)),
        _ => format!("{op}({prev}) {a:.2}"),
    };
    format!("{} = {text}", names[col])
}
