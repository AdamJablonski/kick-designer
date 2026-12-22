//! The packed patch layout shared by every front end: the browser lab's WASM module, the native host
//! and the plugin all read a sound as `ELEMENTS x STRIDE` numbers followed by `GLOBALS`. The lab packs
//! it (`web/src/engine.ts: pack`), this module unpacks it, so the layout has one Rust definition.
//!
//! Per element: `[enabled, method, gain, delay_ms, dur_ms, params[32], norm, attack_ms, shape_kind,
//! shape_amount, pan, width]`. Globals: `[beater_kind, hardness, layer, tone, reverb_kind, time_s, mix,
//! damp, choke_group, steal, duck]` (beater: 0 none, 1 felt, 2 metal ball, 3 plastic, 4 wood, 5 brush;
//! reverb: 0 off, 1 room, 2 hall, 3 plate; steal: 0 oldest, 1 quietest), followed by the granular
//! settings `[amount, size_ms, density, spray_ms, jitter_ct, reverse, octave, freeze]`.
use crate::{Beater, Element, Engine, Steal, MAX_ELEMENTS};
use kd_dsp::{
    BeaterKind, GrainSettings, Method, ReverbKind, ReverbSettings, Shape, ShapeKind, MAX_PARAMS,
};

pub const STRIDE: usize = 11 + MAX_PARAMS;
pub const GLOBALS: usize = 19;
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

/// The granular settings (off when `packed` predates them).
pub fn unpack_grain(packed: &[f64]) -> GrainSettings {
    let g = &packed[MAX_ELEMENTS * STRIDE..];
    if g.len() < GLOBALS || g[11] <= 0.0 {
        return GrainSettings::OFF;
    }
    GrainSettings {
        amount: g[11],
        size_ms: g[12],
        density: g[13],
        spray_ms: g[14],
        jitter_ct: g[15],
        reverse: g[16],
        octave: g[17],
        freeze: g[18] >= 0.5,
    }
    .clamped()
}

/// Load a whole packed patch (sound and bus) into an engine.
pub fn apply(e: &mut Engine, packed: &[f64]) {
    e.patch = unpack_elements(packed);
    let (beater, choke) = unpack_sound_globals(packed);
    e.beater = beater;
    e.choke = choke;
    let (reverb, steal, duck) = unpack_bus_globals(packed);
    e.reverb = reverb;
    e.steal = steal;
    e.duck = duck;
    e.grain = unpack_grain(packed);
}
