//! C ABI of the MPC instrument (see mpc/src/KickLabMPC.cpp). The audio thread owns the
//! `Instrument`; the UI thread only uses the `Shared` handle (saving and loading project state).
// Every `extern "C"` function shares the contract documented on `kd_free`.
#![allow(clippy::missing_safety_doc)]
pub mod fx;
pub mod instrument;
mod norms;
pub mod params;
pub mod presets;
mod scope;
pub mod seq;
pub mod sound;
pub mod state;

use instrument::{Instrument, Shared, Transport, NO_PRESET};
use std::ffi::{c_char, CString};
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// The instrument plus C strings for its names (built once).
pub struct KdMpc {
    inst: Instrument,
    ids: Vec<CString>,
    names: Vec<CString>,
    choices: Vec<CString>,
    slot_names: Vec<Vec<CString>>,
    dash: CString,
}

fn c(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

#[repr(C)]
pub struct KdDef {
    pub id: *const c_char,
    pub name: *const c_char,
    /// 0 float, 1 int, 2 bool, 3 choice.
    pub kind: i32,
    pub logarithmic: i32,
    pub min: f32,
    pub max: f32,
    pub def: f32,
    /// Choice labels separated by '\n' ("" for other kinds).
    pub choices: *const c_char,
}

#[no_mangle]
pub extern "C" fn kd_new(sample_rate: f64) -> *mut KdMpc {
    let sr = if sample_rate > 0.0 {
        sample_rate
    } else {
        44100.0
    };
    // the engine is large, so it is built on a thread with a roomy stack (hosts may have a small one)
    let built = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || Instrument::new(sr))
        .ok()
        .and_then(|h| h.join().ok());
    let Some(inst) = built else {
        return std::ptr::null_mut();
    };
    let spec = &inst.shared.spec;
    let k = KdMpc {
        ids: inst.defs.iter().map(|d| c(&d.id)).collect(),
        names: inst.defs.iter().map(|d| c(&d.name)).collect(),
        choices: inst.defs.iter().map(|d| c(&d.choices.join("\n"))).collect(),
        slot_names: (0..spec.len())
            .map(|m| spec.params(m).iter().map(|p| c(&p.name)).collect())
            .collect(),
        dash: c("-"),
        inst,
    };
    Box::into_raw(Box::new(k))
}

/// # Safety
/// `k` comes from `kd_new` and is not used afterwards (all `kd_*` functions share this contract).
#[no_mangle]
pub unsafe extern "C" fn kd_free(k: *mut KdMpc) {
    drop(Box::from_raw(k));
}

#[no_mangle]
pub unsafe extern "C" fn kd_param_count(k: *const KdMpc) -> i32 {
    (*k).inst.defs.len() as i32
}

#[no_mangle]
pub unsafe extern "C" fn kd_param_def(k: *const KdMpc, i: i32) -> KdDef {
    let k = &*k;
    let i = i as usize;
    let d = &k.inst.defs[i];
    KdDef {
        id: k.ids[i].as_ptr(),
        name: k.names[i].as_ptr(),
        kind: d.kind as i32,
        logarithmic: d.log as i32,
        min: d.min as f32,
        max: d.max as f32,
        def: k.inst.get(i) as f32,
        choices: k.choices[i].as_ptr(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn kd_get(k: *const KdMpc, i: i32) -> f32 {
    (*k).inst.get(i as usize) as f32
}

#[no_mangle]
pub unsafe extern "C" fn kd_set(k: *mut KdMpc, i: i32, v: f32) {
    (*k).inst.set(i as usize, v as f64);
}

/// Changes when a mod row's target names do, so the screen can be drawn again.
#[no_mangle]
pub unsafe extern "C" fn kd_row_methods(s: *const Shared) -> u64 {
    let rows = (*s).row_method.iter().fold(0, |all, m| {
        (all << 4) | u64::from(m.load(Ordering::Relaxed))
    });
    rows ^ (*s).formula.load(Ordering::Relaxed)
}

/// Screen name of method parameter `slot` (0-based) of method `method`, "-" if it has none.
#[no_mangle]
pub unsafe extern "C" fn kd_slot_name(k: *const KdMpc, method: i32, slot: i32) -> *const c_char {
    let k = &*k;
    k.slot_names
        .get(method as usize)
        .and_then(|m| m.get(slot as usize))
        .unwrap_or(&k.dash)
        .as_ptr()
}

/// Writes the cell text of parameter `i` at `plain` into `out` (NUL terminated) and returns 1,
/// or returns 0 to keep the default text. Safe from the UI thread: it only reads fixed data.
#[no_mangle]
pub unsafe extern "C" fn kd_format(
    s: *const Shared,
    i: i32,
    plain: f32,
    lane: i32,
    out: *mut u8,
    cap: usize,
) -> i32 {
    let shared: &Shared = &*s;
    let Some(text) = shared.keys.get(i as usize).and_then(|&key| match key {
        params::Key::ModCell(row, params::ModField::Target) => {
            Some(shared.target_name(row as usize, plain as usize).to_string())
        }
        params::Key::Formula(col) => shared
            .mirror
            .lock()
            .ok()
            .map(|m| fx::formula(&m.math, col as usize)),
        params::Key::ReverbMix
            if shared
                .mirror
                .lock()
                .is_ok_and(|m| m.reverb.kind == kd_dsp::ReverbKind::Off) =>
        {
            Some("off".to_string())
        }
        _ => params::format(key, plain as f64, lane.max(0) as usize),
    }) else {
        return 0;
    };
    if text.len() >= cap {
        return 0;
    }
    std::ptr::copy_nonoverlapping(text.as_ptr(), out, text.len());
    *out.add(text.len()) = 0;
    1
}

/// Real value of method parameter `slot` at normalised position `unit`; NaN if the method has none.
/// Safe from the UI thread: it only reads the method specs.
#[no_mangle]
pub unsafe extern "C" fn kd_slot_value(s: *const Shared, method: i32, slot: i32, unit: f32) -> f32 {
    (*s).spec
        .params(method as usize)
        .get(slot as usize)
        .map_or(f32::NAN, |p| sound::from_unit(p, unit as f64) as f32)
}

#[no_mangle]
pub unsafe extern "C" fn kd_set_sample_rate(k: *mut KdMpc, sr: f64) {
    (*k).inst.set_sample_rate(sr);
}

#[no_mangle]
pub unsafe extern "C" fn kd_reset(k: *mut KdMpc) {
    (*k).inst.reset();
}

#[no_mangle]
pub unsafe extern "C" fn kd_midi(k: *mut KdMpc, status: u8, d1: u8, d2: u8, offset: i32) {
    (*k).inst.midi(status, d1, d2, offset.max(0) as usize);
}

/// Returns 1 if parameter values may have changed since the last call (re-read them with `kd_get`).
#[no_mangle]
pub unsafe extern "C" fn kd_take_changes(k: *mut KdMpc) -> i32 {
    let inst = &mut (*k).inst;
    inst.apply_staged();
    if !inst.dirty {
        return 0;
    }
    inst.dirty = !inst.sync_mirror(); // retry next block if the UI thread is saving
    inst.prewarm();
    1
}

#[no_mangle]
pub unsafe extern "C" fn kd_process(
    k: *mut KdMpc,
    left: *mut f32,
    right: *mut f32,
    frames: i32,
    playing: i32,
    tempo: f64,
    beat: f64,
) {
    let n = frames.max(0) as usize;
    let l = std::slice::from_raw_parts_mut(left, n);
    let r = std::slice::from_raw_parts_mut(right, n);
    let t = (tempo > 0.0).then_some(Transport {
        playing: playing != 0,
        tempo,
        beat,
    });
    (*k).inst.process(l, r, t);
}

/// A handle for the UI thread. Release it with `kd_shared_free`.
#[no_mangle]
pub unsafe extern "C" fn kd_shared(k: *const KdMpc) -> *const Shared {
    Arc::into_raw(Arc::clone(&(*k).inst.shared))
}

#[no_mangle]
pub unsafe extern "C" fn kd_shared_free(s: *const Shared) {
    drop(Arc::from_raw(s));
}

/// Writes the project state (JSON) into `out` and returns its length; call with `cap` 0 to size it.
#[no_mangle]
pub unsafe extern "C" fn kd_save(s: *const Shared, out: *mut u8, cap: usize) -> usize {
    let json = match (*s).mirror.lock() {
        Ok(m) => m.to_json(),
        Err(_) => return 0,
    };
    if json.len() <= cap {
        std::ptr::copy_nonoverlapping(json.as_ptr(), out, json.len());
    }
    json.len()
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PresetRequest {
    preset: String,
}

/// Stage a saved state; the audio thread takes it at its next reset or block.
///
/// `{"preset": "<name>"}` (the files the MPC's preset browser loads) changes only the sound:
/// the kit, patterns and mod table stay.
#[no_mangle]
pub unsafe extern "C" fn kd_load(s: *const Shared, data: *const u8, len: usize) -> i32 {
    let s = &*s;
    let bytes = std::slice::from_raw_parts(data, len);
    let Ok(json) = std::str::from_utf8(bytes) else {
        return 0;
    };
    if let Ok(p) = serde_json::from_str::<PresetRequest>(json) {
        let Some(i) = s.preset_names.iter().position(|n| *n == p.preset) else {
            return 0;
        };
        s.wanted_preset.store(i, Ordering::Release);
        return 1;
    }
    let Some(state) = state::State::from_json(&s.spec, json) else {
        return 0;
    };
    s.wanted_preset.store(NO_PRESET, Ordering::Release);
    if let Ok(mut m) = s.mirror.lock() {
        m.copy_from(&state);
    }
    match s.staged.lock() {
        Ok(mut st) => {
            st.1.copy_from(&state);
            st.0 = true;
            1
        }
        Err(_) => 0,
    }
}
