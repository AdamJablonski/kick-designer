//! Raw C-ABI exports for the AudioWorklet / Node host (no wasm-bindgen, no allocation).
//!
//! Patch layout in `kd_patch_ptr()`: 10 elements × 37 f64:
//! `[enabled, method, gain, delay_ms, dur_ms, params[32]]`. Write it, then `kd_commit_patch()`.
#![cfg_attr(target_arch = "wasm32", no_std)]
#![allow(static_mut_refs)]

use kd_dsp::{Method, MAX_PARAMS};
use kd_engine::{Element, Engine, MAX_ELEMENTS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

const STRIDE: usize = 5 + MAX_PARAMS;
const BLOCK: usize = 4096;

static mut ENGINE: Engine = Engine::new_const();
static mut PATCH: [f64; MAX_ELEMENTS * STRIDE] = [0.0; MAX_ELEMENTS * STRIDE];
static mut OUT: [f32; BLOCK] = [0.0; BLOCK];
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
    MAX_ELEMENTS * STRIDE
}

#[no_mangle]
pub extern "C" fn kd_commit_patch() {
    unsafe {
        for e in 0..MAX_ELEMENTS {
            let r = &PATCH[e * STRIDE..(e + 1) * STRIDE];
            let method = Method::from_index(r[1] as usize);
            ENGINE.patch[e] = match method {
                Some(m) if r[0] != 0.0 => {
                    let mut params = [0.0; MAX_PARAMS];
                    params.copy_from_slice(&r[5..]);
                    Element {
                        enabled: true,
                        method: m,
                        gain: r[2],
                        delay_ms: r[3],
                        dur_ms: r[4],
                        params,
                    }
                }
                _ => Element::OFF,
            };
        }
    }
}

#[no_mangle]
pub extern "C" fn kd_trigger(velocity: f64) {
    unsafe { ENGINE.trigger(velocity) }
}

#[no_mangle]
pub extern "C" fn kd_set_master(g: f64) {
    unsafe { ENGINE.master = g }
}

#[no_mangle]
pub extern "C" fn kd_out_ptr() -> *const f32 {
    unsafe { OUT.as_ptr() }
}

/// Render `n` (≤ 4096) samples into the buffer at `kd_out_ptr()`.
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
