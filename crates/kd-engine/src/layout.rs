//! The packed patch layout shared by every front end: the browser lab's WASM module, the native host
//! and the plugin all read a sound as `ELEMENTS x STRIDE` numbers followed by `GLOBALS`. The lab packs
//! it (`web/src/engine.ts: pack`), this module unpacks it, so the layout has one Rust definition.
//!
//! Per element: `[enabled, method, gain, delay_ms, dur_ms, params[32], norm, attack_ms, shape_kind,
//! shape_amount, pan, width]`. Globals: `[beater_kind, hardness, layer, tone, reverb_kind, time_s, mix,
//! damp, choke_group, steal, duck]` (beater: 0 none, 1 felt, 2 metal ball, 3 plastic, 4 wood, 5 brush;
//! reverb: 0 off, 1 room, 2 hall, 3 plate; steal: 0 oldest, 1 quietest), followed by the granular
//! settings `[amount, size_ms, density, spray_ms, jitter_ct, reverse, octave, freeze]`, the tuned comb
//! `[amount, note, ring]` and the sample math `[quirk, amount, speed, mix]` followed by four stages
//! of `[op, source, k, amount]`, then the LFOs: a speed multiplier per element (0 = not an LFO) and
//! `MAX_ROUTES` rows of `[source element + 1 (0 = unused), target element, parameter (-1 = gain), depth,
//! curve, lo, hi, log]` (see `kd_engine::lfo`).
//! Then the element effect racks: which rack each of the ten elements is
//! sent to (0 none, 1 A, 2 B) and, per rack, `[reverb_kind, time_s, mix, damp]` followed by granular,
//! comb and sample math numbers as above.
use crate::{
    Beater, Element, Engine, FxSettings, LfoSet, Route, Steal, FX_RACKS, MAX_ELEMENTS, MAX_ROUTES,
};
use kd_dsp::samplefx::{MAX_K, OPS, QUIRKS, SOURCES};
use kd_dsp::{
    BeaterKind, GrainSettings, MathSettings, Method, ReverbKind, ReverbSettings, Shape, ShapeKind,
    Stage, TuneSettings, MAX_PARAMS,
};

pub const STRIDE: usize = 11 + MAX_PARAMS;
/// Globals up to and including the sample math.
pub const GLOBALS_FX: usize = 42;
const ROUTE: usize = 8;
/// Globals up to and including the LFOs; the element racks start here.
pub const GLOBALS_RACK: usize = GLOBALS_FX + MAX_ELEMENTS + MAX_ROUTES * ROUTE;
pub const RACK_LEN: usize = 4 + 8 + 3 + 20;
pub const GLOBALS: usize = GLOBALS_RACK + MAX_ELEMENTS + FX_RACKS * RACK_LEN;
/// Globals up to and including the granular settings.
const GLOBALS_GRAIN: usize = 19;
/// Globals in bundles saved before the granular settings were appended.
pub const GLOBALS_V1: usize = 11;
pub const PATCH_LEN: usize = MAX_ELEMENTS * STRIDE + GLOBALS;

/// One element from its `STRIDE` numbers (`Element::OFF` when disabled or the method is unknown).
pub fn unpack_element(r: &[f64]) -> Element {
    match Method::from_index(r[1] as usize) {
        Some(method) if r[0] != 0.0 => {
            let mut params = [0.0; MAX_PARAMS];
            params.copy_from_slice(&r[5..5 + MAX_PARAMS]);
            Element {
                enabled: true,
                method,
                gain: r[2],
                delay_ms: r[3],
                dur_ms: r[4],
                params,
                attack_ms: r[6 + MAX_PARAMS],
                norm: r[5 + MAX_PARAMS],
                shape: Shape {
                    kind: ShapeKind::from_index(r[7 + MAX_PARAMS] as usize),
                    amount: r[8 + MAX_PARAMS].clamp(0.0, 1.0),
                },
                pan: r[9 + MAX_PARAMS].clamp(-1.0, 1.0),
                width: r[10 + MAX_PARAMS].clamp(0.0, 1.0),
                fx: 0,
            }
        }
        _ => Element::OFF,
    }
}

/// The ten elements of a packed patch (`packed.len() >= PATCH_LEN`).
pub fn unpack_elements(packed: &[f64]) -> [Element; MAX_ELEMENTS] {
    let mut out = [Element::OFF; MAX_ELEMENTS];
    for (e, o) in out.iter_mut().enumerate() {
        *o = unpack_element(&packed[e * STRIDE..(e + 1) * STRIDE]);
    }
    // which rack each element goes to (absent in patches saved before the racks)
    let g = &packed[MAX_ELEMENTS * STRIDE..];
    if g.len() >= GLOBALS {
        for (o, v) in out.iter_mut().zip(&g[GLOBALS_RACK..]) {
            o.fx = (*v as usize).min(FX_RACKS) as u8;
        }
    }
    out
}

/// The sound part of the globals: beater and choke group.
pub fn unpack_sound_globals(packed: &[f64]) -> (Beater, u8) {
    let g = &packed[MAX_ELEMENTS * STRIDE..];
    (
        Beater {
            kind: BeaterKind::from_index(g[0] as usize),
            hardness: g[1].clamp(0.0, 1.0),
            layer: g[2].clamp(0.0, 4.0),
            tone: g[3].clamp(0.0, 1.0),
        },
        g[8].clamp(0.0, 255.0) as u8,
    )
}

/// The bus part of the globals: reverb, voice stealing, ducking.
pub fn unpack_bus_globals(packed: &[f64]) -> (ReverbSettings, Steal, f64) {
    let g = &packed[MAX_ELEMENTS * STRIDE..];
    (
        ReverbSettings {
            kind: ReverbKind::from_index(g[4] as usize),
            time: g[5].clamp(0.1, 12.0),
            mix: g[6].clamp(0.0, 1.0),
            damp: g[7].clamp(0.0, 0.98),
        },
        if g[9] >= 0.5 {
            Steal::Quietest
        } else {
            Steal::Oldest
        },
        g[10].clamp(0.0, 1.0),
    )
}

fn reverb_from(g: &[f64]) -> ReverbSettings {
    ReverbSettings {
        kind: ReverbKind::from_index(g[0] as usize),
        time: g[1].clamp(0.1, 12.0),
        mix: g[2].clamp(0.0, 1.0),
        damp: g[3].clamp(0.0, 0.98),
    }
}

/// From `[amount, size_ms, density, spray_ms, jitter_ct, reverse, octave, freeze]`.
fn grain_from(g: &[f64]) -> GrainSettings {
    if g[0] <= 0.0 {
        return GrainSettings::OFF;
    }
    GrainSettings {
        amount: g[0],
        size_ms: g[1],
        density: g[2],
        spray_ms: g[3],
        jitter_ct: g[4],
        reverse: g[5],
        octave: g[6],
        freeze: g[7] >= 0.5,
    }
    .clamped()
}

/// From `[amount, note, ring]`.
fn tune_from(g: &[f64]) -> TuneSettings {
    if g[0] <= 0.0 {
        return TuneSettings::OFF;
    }
    TuneSettings {
        amount: g[0],
        note: g[1],
        ring: g[2],
    }
    .clamped()
}

/// From `[quirk, amount, speed, mix]` and four stages of `[op, source, k, amount]`.
fn math_from(g: &[f64]) -> MathSettings {
    let mut math = MathSettings::OFF;
    math.quirk = (g[0] as usize).min(QUIRKS.len() - 1) as u8;
    math.amount = g[1].clamp(0.0, 1.0);
    math.speed = g[2].clamp(0.0, 1.0);
    math.mix = g[3].clamp(0.0, 1.0);
    for (i, s) in math.stages.iter_mut().enumerate() {
        let v = &g[4 + 4 * i..8 + 4 * i];
        *s = Stage {
            op: (v[0] as usize).min(OPS.len() - 1) as u8,
            src: (v[1] as usize).min(SOURCES.len() - 1) as u8,
            k: v[2].clamp(0.0, f64::from(MAX_K)) as u32,
            amount: v[3].clamp(0.0, 1.0),
        };
    }
    math
}

/// The granular settings (off when `packed` predates them).
pub fn unpack_grain(packed: &[f64]) -> GrainSettings {
    let g = &packed[MAX_ELEMENTS * STRIDE..];
    if g.len() < GLOBALS_GRAIN {
        return GrainSettings::OFF;
    }
    grain_from(&g[11..])
}

/// The tuned comb and the sample math (off when `packed` predates them).
pub fn unpack_fx(packed: &[f64]) -> (TuneSettings, MathSettings) {
    let g = &packed[MAX_ELEMENTS * STRIDE..];
    if g.len() < GLOBALS_FX {
        return (TuneSettings::OFF, MathSettings::OFF);
    }
    (tune_from(&g[19..]), math_from(&g[22..]))
}

/// The element effect racks (off when `packed` predates them).
pub fn unpack_racks(packed: &[f64]) -> [FxSettings; FX_RACKS] {
    let mut out = [FxSettings::OFF; FX_RACKS];
    let g = &packed[MAX_ELEMENTS * STRIDE..];
    if g.len() < GLOBALS {
        return out;
    }
    let (racks, _) = g[GLOBALS_RACK + MAX_ELEMENTS..].as_chunks::<RACK_LEN>();
    for (o, r) in out.iter_mut().zip(racks) {
        *o = FxSettings {
            reverb: reverb_from(r),
            grain: grain_from(&r[4..]),
            tune: tune_from(&r[12..]),
            math: math_from(&r[15..]),
        };
    }
    out
}

/// The LFO elements and their routes (none when `packed` predates them).
pub fn unpack_lfo(packed: &[f64]) -> LfoSet {
    let g = &packed[MAX_ELEMENTS * STRIDE..];
    let mut set = LfoSet::OFF;
    if g.len() < GLOBALS_RACK {
        return set;
    }
    for (e, m) in set.mult.iter_mut().enumerate() {
        // only an oscillator element can be an LFO
        if packed[e * STRIDE + 1] == Method::Osc as usize as f64 {
            *m = g[GLOBALS_FX + e].clamp(0.0, 16.0);
        }
    }
    for v in g[GLOBALS_FX + MAX_ELEMENTS..GLOBALS_RACK]
        .as_chunks::<ROUTE>()
        .0
    {
        if v[0] >= 1.0 {
            set.routes[set.n] = Route {
                src: (v[0] - 1.0) as u8,
                dst: v[1] as u8,
                param: v[2].clamp(-1.0, (MAX_PARAMS - 1) as f64) as i8,
                depth: v[3].clamp(-1.0, 1.0),
                curve: v[4] as u8,
                lo: v[5],
                hi: v[6],
                log: v[7] != 0.0,
            };
            set.n += 1;
        }
    }
    set
}

/// Load a whole packed patch (sound and bus) into an engine.
pub fn apply(e: &mut Engine, packed: &[f64]) {
    e.patch = unpack_elements(packed);
    let (beater, choke) = unpack_sound_globals(packed);
    e.beater = beater;
    e.choke = choke;
    e.lfo = unpack_lfo(packed);
    let (reverb, steal, duck) = unpack_bus_globals(packed);
    e.reverb = reverb;
    e.steal = steal;
    e.duck = duck;
    e.grain = unpack_grain(packed);
    (e.tune, e.math) = unpack_fx(packed);
    e.racks = unpack_racks(packed);
}
