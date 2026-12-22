//! Raw C-ABI exports for the AudioWorklet / Node host (no wasm-bindgen, no allocation).
//!
//! Patch layout in `kd_patch_ptr()`: 10 elements × 43 f64, then the globals
//! `[beater_kind, hardness, layer, tone, reverb_kind, reverb_time_s, reverb_mix, reverb_damp,
//! choke_group, steal, duck, grain_amount, size_ms, density, spray_ms, jitter_ct, reverse, octave, freeze, tune amount, note, ring, sample math (see `kd_engine::layout`)]` (beater kind: 0 none, 1 felt, 2 metal ball, 3 plastic, 4 wood, 5 brush;
//! steal: 0 oldest, 1 quietest), followed by the LFOs (see `kd_engine::layout`). Per element:
//! `[enabled, method, gain, delay_ms, dur_ms, params[32], norm, attack_ms, shape_kind, shape_amount, pan, width]`
//! (shape kind: 0 off, 1 fold, 2 crush, 3 decimate, 4 asym). `norm` is the peak-normalisation
//! gain from `kd_probe_norm` (0 = unknown: the engine then probes on trigger, which is ~ms of work
//! and must not happen on the audio thread). Compute norms on the main thread and pass them in. Write it, then `kd_commit_patch()`.
#![cfg_attr(target_arch = "wasm32", no_std)]
#![allow(static_mut_refs)]

use kd_dsp::{Method, MAX_PARAMS};
use kd_engine::Engine;

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

const BLOCK: usize = 4096;

static mut ENGINE: Engine = Engine::new_const();
/// The globals follow the elements: beater kind, hardness, layer, tone, then reverb kind
/// (0 off, 1 room, 2 hall, 3 plate), time (s), mix, damp, then choke group (0 = none), voice
/// stealing (0 oldest, 1 quietest), reverb ducking (0..1) the granular, tuned comb and sample math settings.
use kd_engine::layout::PATCH_LEN;
static mut PATCH: [f64; PATCH_LEN] = [0.0; PATCH_LEN];
static mut SCRATCH: [f64; MAX_PARAMS] = [0.0; MAX_PARAMS];
static mut OUT: [f32; BLOCK] = [0.0; BLOCK];
static mut OUT_R: [f32; BLOCK] = [0.0; BLOCK];
static SPEC: &str = include_str!("../../../spec/methods.json");

#[no_mangle]
pub extern "C" fn kd_init(sr: f64) {
    unsafe { ENGINE.set_sample_rate(sr) }
}

#[no_mangle]
pub extern "C" fn kd_patch_ptr() -> *mut f64 {
    unsafe { PATCH.as_mut_ptr() }
}

#[no_mangle]
pub extern "C" fn kd_patch_len() -> usize {
    PATCH_LEN
}

#[no_mangle]
pub extern "C" fn kd_commit_patch() {
    unsafe { kd_engine::layout::apply(&mut ENGINE, &PATCH) }
}

/// Params for `kd_probe_norm` go here (`MAX_PARAMS` f64).
#[no_mangle]
pub extern "C" fn kd_scratch_ptr() -> *mut f64 {
    unsafe { SCRATCH.as_mut_ptr() }
}

/// Peak-normalisation gain for `method` with the params in the scratch buffer, at the engine's
/// sample rate. Expensive (renders ~0.4 s): call from the main thread, never from the worklet.
#[no_mangle]
pub extern "C" fn kd_probe_norm(method: usize) -> f64 {
    match Method::from_index(method) {
        Some(m) => unsafe { kd_dsp::Hit::norm(m, &SCRATCH, ENGINE.sample_rate()) },
        None => 1.0,
    }
}

#[no_mangle]
pub extern "C" fn kd_trigger(velocity: f64) {
    unsafe { ENGINE.trigger(velocity) }
}

/// A hit from a held key: `kd_release(note)` damps it if the sound has a damper.
#[no_mangle]
pub extern "C" fn kd_trigger_note(velocity: f64, note: i32) {
    unsafe { ENGINE.trigger_note(velocity, note) }
}

#[no_mangle]
pub extern "C" fn kd_release(note: i32) {
    unsafe { ENGINE.release(note) }
}

/// The mod wheel's rotor speed switch: 0 slow, 1 fast, anything negative = as the sound says.
#[no_mangle]
pub extern "C" fn kd_rotary(fast: i32) {
    unsafe { ENGINE.set_rotary_fast((fast >= 0).then_some(fast > 0)) }
}

/// Highest pre-limiter level since the last call (> 1.0 = the limiter is saturating).
#[no_mangle]
pub extern "C" fn kd_take_peak() -> f64 {
    unsafe { ENGINE.take_peak() }
}

/// Silence the reverb tail (call before an offline render).
#[no_mangle]
pub extern "C" fn kd_reset_reverb() {
    unsafe { ENGINE.reset_reverb() }
}

/// Clear all running state (voices, reverb, compressor, random stream) before an offline render,
/// so the same input always gives the same output.
#[no_mangle]
pub extern "C" fn kd_reset() {
    unsafe { ENGINE.reset() }
}

#[no_mangle]
pub extern "C" fn kd_set_master(g: f64) {
    unsafe { ENGINE.master = g }
}

#[no_mangle]
pub extern "C" fn kd_out_ptr() -> *const f32 {
    unsafe { OUT.as_ptr() }
}

/// Right channel of the last `kd_process_stereo` (the left is at `kd_out_ptr()`).
#[no_mangle]
pub extern "C" fn kd_out_r_ptr() -> *const f32 {
    unsafe { OUT_R.as_ptr() }
}

/// Render `n` (≤ 4096) stereo samples: left at `kd_out_ptr()`, right at `kd_out_r_ptr()`.
#[no_mangle]
pub extern "C" fn kd_process_stereo(n: usize) {
    let n = n.min(BLOCK);
    unsafe { ENGINE.process_stereo(&mut OUT[..n], &mut OUT_R[..n]) }
}

/// Render `n` (≤ 4096) mono samples into the buffer at `kd_out_ptr()`.
#[no_mangle]
pub extern "C" fn kd_process(n: usize) {
    let n = n.min(BLOCK);
    unsafe { ENGINE.process(&mut OUT[..n]) }
}

#[no_mangle]
pub extern "C" fn kd_active_voices() -> usize {
    unsafe { ENGINE.active_voices() }
}

#[no_mangle]
pub extern "C" fn kd_n_methods() -> usize {
    kd_dsp::methods::METHODS.len()
}

#[no_mangle]
pub extern "C" fn kd_method_nparams(i: usize) -> usize {
    Method::from_index(i).map_or(0, |m| m.n_params())
}

#[no_mangle]
pub extern "C" fn kd_spec_ptr() -> *const u8 {
    SPEC.as_ptr()
}

#[no_mangle]
pub extern "C" fn kd_spec_len() -> usize {
    SPEC.len()
}
