//! Polyphonic element engine: up to 10 elements per voice, 16 voices, no allocation.
//!
//! An *element* is one synthesis method with its own gain, onset delay and duration. A hit
//! on the instrument starts all enabled elements on one voice; elements are summed. This is
//! the first slice of the architecture in `docs/architecture.svg` (parameter maps, routing
//! and the shaper stage come next).
#![cfg_attr(not(test), no_std)]

use kd_dsp::util::TAU;
const PI: f64 = TAU * 0.5;
use kd_dsp::{
    BeaterKind, Contact, Hit, Method, Reverb, ReverbKind, ReverbSettings, ToneFilter, MAX_PARAMS,
};
use libm::{cos, exp, log10, tanh};

pub const MAX_ELEMENTS: usize = 10;
pub const VOICES: usize = 16;
pub const FADE_MS: f64 = 20.0;

#[derive(Clone, Copy)]
pub struct Element {
    pub enabled: bool,
    pub method: Method,
    pub gain: f64,
    pub delay_ms: f64,
    pub dur_ms: f64,
    /// Raised-cosine fade-in at the element's start, 0–5 ms (0 = hard onset).
    pub attack_ms: f64,
    pub params: [f64; MAX_PARAMS],
    /// Precomputed peak-normalisation gain from `Hit::norm` (computed off the audio thread);
    /// `0.0` = unknown, in which case `trigger` probes synchronously (fine offline, not in real time).
    pub norm: f64,
}

impl Element {
    pub const OFF: Element = Element {
        enabled: false,
        method: Method::Osc,
        gain: 1.0,
        delay_ms: 0.0,
        dur_ms: 400.0,
        attack_ms: 0.0,
        params: [0.0; MAX_PARAMS],
        norm: 0.0,
    };
}

/// The thing that strikes the instrument; applies to every element (see `kd_dsp::beater`).
#[derive(Clone, Copy)]
pub struct Beater {
    pub kind: BeaterKind,
    /// 0 (softer/longer contact) .. 1 (harder/shorter), 0.5 = the beater's nominal hardness.
    pub hardness: f64,
    /// Level of the audible contact transient (the tick/thud/swish of the beater itself).
    pub layer: f64,
    /// Wet amount of the beater's tone filter (0 = off).
    pub tone: f64,
}

impl Beater {
    pub const NONE: Beater = Beater {
        kind: BeaterKind::None,
        hardness: 0.5,
        layer: 0.25,
        tone: 1.0,
    };
}

const NO_HIT: Option<Hit> = None;

struct Voice {
    active: bool,
    started: u64,
    age: usize,
    delay: [usize; MAX_ELEMENTS],
    len: [usize; MAX_ELEMENTS],
    attack: [usize; MAX_ELEMENTS],
    gain: [f64; MAX_ELEMENTS],
    hits: [Option<Hit>; MAX_ELEMENTS],
    contact: Contact,
    tone: ToneFilter,
    layer: f64,
}

// A `const` is required to repeat a non-Copy value in `[IDLE; VOICES]` inside a `const fn`.
#[allow(clippy::large_const_arrays)]
const IDLE: Voice = Voice {
    active: false,
    started: 0,
    age: 0,
    delay: [0; MAX_ELEMENTS],
    len: [0; MAX_ELEMENTS],
    attack: [0; MAX_ELEMENTS],
    gain: [0.0; MAX_ELEMENTS],
    hits: [NO_HIT; MAX_ELEMENTS],
    contact: Contact::IDLE,
    tone: ToneFilter::OFF,
    layer: 0.0,
};

const COMP_THRESH_DB: f64 = -3.0;
const COMP_KNEE_DB: f64 = 6.0;
const COMP_RATIO: f64 = 8.0;
const COMP_ATTACK_MS: f64 = 0.5;
const COMP_RELEASE_MS: f64 = 150.0;

pub struct Engine {
    sr: f64,
    pub master: f64,
    pub patch: [Element; MAX_ELEMENTS],
    pub beater: Beater,
    /// Master-bus reverb (off by default in the engine; the lab defaults to a 4 s hall).
    pub reverb: ReverbSettings,
    rv: Reverb,
    voices: [Voice; VOICES],
    clock: u64,
    seed: u64,
    peak: f64,
    /// Master compressor gain (linear, 1 = no reduction).
    cg: f64,
    /// Gentle master compressor on/off (the tanh safety stage always stays on).
    pub comp: bool,
}

impl Engine {
    /// `const` so a host (e.g. the WASM module) can place it in static memory.
    pub const fn new_const() -> Engine {
        Engine {
            sr: 48000.0,
            master: 0.7,
            patch: [Element::OFF; MAX_ELEMENTS],
            beater: Beater::NONE,
            reverb: ReverbSettings::OFF,
            rv: Reverb::new_const(),
            voices: [IDLE; VOICES],
            clock: 0,
            seed: 1,
            peak: 0.0,
            cg: 1.0,
            comp: true,
        }
    }

    pub fn set_sample_rate(&mut self, sr: f64) {
        self.sr = sr;
    }

    pub fn sample_rate(&self) -> f64 {
        self.sr
    }

    /// Highest level reached before the limiter (master gain applied) since the last call, then
    /// reset. Above 1.0 the limiter is saturating: audible clipping.
    pub fn take_peak(&mut self) -> f64 {
        core::mem::take(&mut self.peak)
    }

    /// Silence the reverb tail (e.g. before an offline render).
    pub fn reset_reverb(&mut self) {
        self.rv.reset();
    }

    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    /// Start the patch on a free voice (or steal the oldest). `velocity` scales every element.
    pub fn trigger(&mut self, velocity: f64) {
        let mut idx = 0;
        let mut oldest = u64::MAX;
        for (i, v) in self.voices.iter().enumerate() {
            if !v.active {
                idx = i;
                break;
            }
            if v.started < oldest {
                oldest = v.started;
                idx = i;
            }
        }
        self.clock += 1;
        let sr = self.sr;
        let (patch, voice) = (&self.patch, &mut self.voices[idx]);
        let b = self.beater;
        self.seed = self
            .seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        voice.contact = Contact::new(b.kind, b.hardness, velocity, sr, self.seed >> 11);
        voice.tone = ToneFilter::new(b.kind, b.hardness, velocity, b.tone, sr);
        voice.layer = if b.kind == BeaterKind::None {
            0.0
        } else {
            b.layer * velocity
        };
        voice.active = true;
        voice.started = self.clock;
        voice.age = 0;
        for (e, el) in patch.iter().enumerate() {
            if el.enabled {
                self.seed = self
                    .seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                voice.hits[e] = Some(Hit::with_norm(
                    el.method,
                    &el.params,
                    sr,
                    self.seed >> 11,
                    (el.norm > 0.0).then_some(el.norm),
                ));
                voice.delay[e] = (el.delay_ms * 1e-3 * sr) as usize;
                voice.len[e] = (el.dur_ms * 1e-3 * sr) as usize;
                voice.attack[e] = (el.attack_ms.clamp(0.0, 5.0) * 1e-3 * sr) as usize;
                voice.gain[e] = el.gain * velocity;
            } else {
                voice.hits[e] = None;
            }
        }
    }

    /// Render `out.len()` mono samples (overwrites `out`).
    pub fn process(&mut self, out: &mut [f32]) {
        let fade = (FADE_MS * 1e-3 * self.sr) as usize;
        for s in out.iter_mut() {
            *s = 0.0;
        }
        for v in self.voices.iter_mut().filter(|v| v.active) {
            let mut any = false;
            for (i, o) in out.iter_mut().enumerate() {
                let age = v.age + i;
                let (force, layer) = v.contact.tick();
                let mut acc = 0.0;
                for e in 0..MAX_ELEMENTS {
                    if let Some(h) = v.hits[e].as_mut() {
                        if age < v.delay[e] {
                            any = true;
                            continue;
                        }
                        let a = age - v.delay[e];
                        if a >= v.len[e] {
                            continue;
                        }
                        any = true;
                        let mut y = h.tick_with(force) * v.gain[e];
                        if a < v.attack[e] {
                            // raised-cosine fade-in over the first attack_ms
                            y *= 0.5 * (1.0 - cos(PI * a as f64 / v.attack[e] as f64));
                        }
                        let left = v.len[e] - a;
                        if left < fade {
                            // half-Hann fade-out over the last FADE_MS
                            y *= 0.5 * (1.0 + cos(TAU * 0.5 * (1.0 - left as f64 / fade as f64)));
                        }
                        acc += y;
                    }
                }
                let acc = v.tone.tick(acc) + v.layer * layer;
                *o += acc as f32;
            }
            v.age += out.len();
            if !any {
                v.active = false;
                for h in v.hits.iter_mut() {
                    *h = None;
                }
            }
        }
        // reverb on the summed voices, before master gain and the limiter; its tail keeps ringing
        // after the voices have ended
        let sr = self.sr;
        self.rv.configure(self.reverb, sr);
        if self.reverb.kind != ReverbKind::Off {
            let mix = self.reverb.mix;
            for s in out.iter_mut() {
                let dry = *s as f64;
                *s = (dry + mix * self.rv.tick(dry)) as f32;
            }
        }
        let m = self.master;
        let mut peak = self.peak;
        // very gentle feed-forward limiting compressor: untouched below ~-3 dBFS, then a soft
        // knee into a high ratio with a fast attack and a slow release, so stacked voices are
        // tamed smoothly instead of being squashed by the tanh stage alone
        let on = self.comp;
        let atk = exp(-1.0 / (COMP_ATTACK_MS * 1e-3 * self.sr));
        let rel = exp(-1.0 / (COMP_RELEASE_MS * 1e-3 * self.sr));
        let mut g = self.cg;
        let lo = COMP_THRESH_DB - 0.5 * COMP_KNEE_DB;
        let lo_lin = exp(lo * core::f64::consts::LN_10 / 20.0);
        for s in out.iter_mut() {
            let mut v = m * *s as f64;
            peak = peak.max(v.abs());
            if on {
                let lvl = v.abs();
                let target = if lvl <= lo_lin {
                    1.0
                } else {
                    let x = 20.0 * log10(lvl);
                    let over = x - COMP_THRESH_DB;
                    let y = if 2.0 * over > COMP_KNEE_DB {
                        COMP_THRESH_DB + over / COMP_RATIO
                    } else {
                        let k = over + 0.5 * COMP_KNEE_DB;
                        x + (1.0 / COMP_RATIO - 1.0) * k * k / (2.0 * COMP_KNEE_DB)
                    };
                    exp((y - x) * core::f64::consts::LN_10 / 20.0)
                };
                let c = if target < g { atk } else { rel };
                g = c * g + (1.0 - c) * target;
                v *= g;
            }
            *s = tanh(v) as f32; // master gain + soft safety clip
        }
        self.cg = g;
        self.peak = peak;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kick(e: &mut Engine) {
        e.patch[0] = Element {
            enabled: true,
            method: Method::Osc,
            gain: 1.0,
            delay_ms: 0.0,
            dur_ms: 400.0,
            attack_ms: 0.0,
            // f_end, ratio, tau_ms, t60, click, click_hp, click_ms, drive
            params: {
                let mut p = [0.0; MAX_PARAMS];
                p[..8].copy_from_slice(&[50.0, 4.0, 15.0, 0.4, 0.2, 3000.0, 6.0, 2.0]);
                p
            },
            norm: 0.0,
        };
    }

    fn render(e: &mut Engine, n: usize) -> std::vec::Vec<f32> {
        let mut out = std::vec![0.0f32; n];
        for chunk in out.chunks_mut(128) {
            e.process(chunk);
        }
        out
    }

    #[test]
    fn silent_until_triggered_then_sounds_then_ends() {
        let mut e = Engine::new_const();
        kick(&mut e);
        assert!(render(&mut e, 512).iter().all(|&x| x == 0.0));
        e.trigger(1.0);
        assert_eq!(e.active_voices(), 1);
        let out = render(&mut e, 48000);
        assert!(out.iter().all(|x| x.is_finite()));
        assert!(out.iter().any(|&x| x.abs() > 0.3));
        assert_eq!(e.active_voices(), 0, "voice must be released after dur_ms");
        assert!(out[out.len() - 256..].iter().all(|&x| x == 0.0));
    }

    #[test]
    fn block_size_does_not_change_the_sound() {
        let (mut a, mut b) = (Engine::new_const(), Engine::new_const());
        kick(&mut a);
        kick(&mut b);
        a.trigger(0.8);
        b.trigger(0.8);
        let x = render(&mut a, 4096);
        let mut y = std::vec![0.0f32; 4096];
        b.process(&mut y);
        assert_eq!(x, y);
    }

    #[test]
    fn velocity_scales_level() {
        let (mut a, mut b) = (Engine::new_const(), Engine::new_const());
        kick(&mut a);
        kick(&mut b);
        a.trigger(1.0);
        b.trigger(0.25);
        let pk = |v: &[f32]| v.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(pk(&render(&mut a, 4800)) > pk(&render(&mut b, 4800)));
    }

    #[test]
    fn voice_stealing_never_exceeds_16() {
        let mut e = Engine::new_const();
        kick(&mut e);
        for _ in 0..40 {
            e.trigger(1.0);
            let _ = render(&mut e, 64);
            assert!(e.active_voices() <= VOICES);
        }
    }

    #[test]
    fn all_methods_run_as_elements_with_delay() {
        let mut e = Engine::new_const();
        for (i, m) in kd_dsp::methods::METHODS.iter().enumerate() {
            let mut p = [0.0; MAX_PARAMS];
            // mid-range-ish safe values per method, click off
            let set: &[f64] = match m {
                Method::Osc => &[50.0, 4.0, 15.0, 0.4, 0.0, 3000.0, 6.0, 2.0],
                Method::Duffing => &[60.0, 0.05, 10.0, 0.0, 3000.0, 6.0, 2.0],
                Method::Dispersion => &[0.5, 80.0, -0.9, -0.6, 0.4, 60.0, 0.4, 0.5, 2.0],
                Method::Cycle => &[200.0, 50.0, 5.0, 0.5, 0.5, 8.0, 0.0, 5.0, 2.0],
                Method::Modal => &[
                    80.0, 0.1, 50.0, 0.0, 5.0, 1.6, 2.1, 2.3, 2.7, 3.0, 0.6, 0.4, 0.3, 0.2, 0.2,
                    0.1, 1.0, 0.6, 0.4, 0.3, 0.2, 0.1,
                ],
                Method::Reson => &[
                    150.0, 2.0, 3.1, 4.7, 6.3, 7.9, 9.4, 11.0, 0.5, 0.4, 0.3, 0.3, 0.2, 0.2, 0.15,
                    0.1, 1.0, 0.7, 0.6, 0.5, 0.4, 0.3, 0.2, 0.1,
                ],
                Method::Fm => &[60.0, 3.0, 10.0, 0.4, 1.41, 4.0, 40.0, 0.3, 0.0, 5.0, 2.0],
            };
            p[..set.len()].copy_from_slice(set);
            e.patch[i] = Element {
                enabled: true,
                method: *m,
                gain: 0.3,
                delay_ms: 2.0 * i as f64,
                dur_ms: 300.0,
                attack_ms: 0.0,
                params: p,
                norm: 0.0,
            };
        }
        e.trigger(1.0);
        let out = render(&mut e, 24000);
        assert!(out.iter().all(|x| x.is_finite()));
        assert!(out.iter().any(|&x| x.abs() > 0.1));
    }

    #[test]
    fn precomputed_norm_matches_trigger_time_probe() {
        for m in [Method::Duffing, Method::Dispersion, Method::Modal] {
            let mut p = [0.0; MAX_PARAMS];
            // mid-range-ish values valid for each method's first 9 params
            for (i, v) in [60.0, 0.05, 20.0, 0.2, 0.3, 0.4, 0.3, 0.5, 1.5]
                .iter()
                .enumerate()
            {
                p[i] = *v;
            }
            if m == Method::Dispersion {
                p[..9].copy_from_slice(&[0.5, 60.0, -0.8, -0.5, 0.3, 55.0, 0.5, 0.5, 1.5]);
            }
            if m == Method::Modal {
                p[..22].copy_from_slice(&[
                    100.0, 0.1, 40.0, 0.3, 4.0, 1.6, 2.1, 2.3, 2.6, 2.9, 0.5, 0.4, 0.3, 0.3, 0.2,
                    0.2, 1.0, 0.6, 0.5, 0.4, 0.3, 0.2,
                ]);
            }
            let norm = Hit::norm(m, &p, 24000.0);
            assert!(norm.is_finite() && norm > 0.0);
            let mut out = std::vec::Vec::new();
            for n in [0.0, norm] {
                let mut e = Engine::new_const();
                e.set_sample_rate(24000.0);
                e.patch[0] = Element {
                    enabled: true,
                    method: m,
                    gain: 0.5,
                    delay_ms: 0.0,
                    dur_ms: 300.0,
                    params: p,
                    attack_ms: 0.0,
                    norm: n,
                };
                e.trigger(1.0);
                out.push(render(&mut e, 4096));
            }
            assert_eq!(out[0], out[1], "{m:?}");
        }
    }

    #[test]
    fn attack_fades_in_the_element() {
        let early = |attack_ms: f64| {
            let mut e = Engine::new_const();
            e.set_sample_rate(24000.0);
            kick(&mut e);
            e.patch[0].attack_ms = attack_ms;
            e.trigger(1.0);
            let out = render(&mut e, 2400);
            let first: f64 = out[..60].iter().map(|v| (*v as f64).powi(2)).sum();
            let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            (first, peak)
        };
        let (hard, p0) = early(0.0);
        let (soft, p5) = early(5.0);
        assert!(
            soft < 0.1 * hard,
            "first 2.5 ms should be much quieter: {soft} vs {hard}"
        );
        assert!(p5 > 0.3 * p0, "the sound must still arrive after the fade");
    }

    /// High-frequency share of the signal: energy of the first difference over total energy.
    fn brightness(x: &[f32]) -> f64 {
        let total: f64 = x.iter().map(|v| (*v as f64).powi(2)).sum();
        let diff: f64 = x.windows(2).map(|w| ((w[1] - w[0]) as f64).powi(2)).sum();
        diff / total.max(1e-18)
    }

    fn reson_patch(e: &mut Engine) {
        let mut p = [0.0; MAX_PARAMS];
        p[..24].copy_from_slice(&[
            150.0, 2.0, 3.1, 4.7, 6.3, 7.9, 9.4, 11.0, 0.5, 0.4, 0.3, 0.3, 0.2, 0.2, 0.15, 0.1,
            1.0, 0.7, 0.6, 0.5, 0.4, 0.3, 0.2, 0.1,
        ]);
        e.patch[0] = Element {
            enabled: true,
            method: Method::Reson,
            gain: 1.0,
            delay_ms: 0.0,
            dur_ms: 500.0,
            attack_ms: 0.0,
            params: p,
            norm: 0.0,
        };
    }

    #[test]
    fn harder_beaters_excite_brighter_resonances() {
        let mut b = std::vec::Vec::new();
        for kind in [
            BeaterKind::Felt,
            BeaterKind::Wood,
            BeaterKind::Plastic,
            BeaterKind::MetalBall,
        ] {
            let mut e = Engine::new_const();
            e.set_sample_rate(24000.0);
            e.master = 0.2;
            e.beater = Beater {
                kind,
                hardness: 0.5,
                layer: 0.0,
                tone: 0.0,
            };
            reson_patch(&mut e);
            e.trigger(1.0);
            let out = render(&mut e, 12000);
            assert!(out.iter().all(|v| v.is_finite()));
            b.push(brightness(&out));
        }
        assert!(
            b.windows(2).all(|w| w[0] < w[1]),
            "felt < wood < plastic < metal ball: {b:?}"
        );
    }

    #[test]
    fn hardness_and_velocity_brighten_the_hit() {
        let run = |h: f64, vel: f64| {
            let mut e = Engine::new_const();
            e.set_sample_rate(24000.0);
            e.master = 0.2;
            e.beater = Beater {
                kind: BeaterKind::Felt,
                hardness: h,
                layer: 0.0,
                tone: 0.0,
            };
            reson_patch(&mut e);
            e.trigger(vel);
            brightness(&render(&mut e, 12000))
        };
        assert!(run(0.9, 1.0) > run(0.1, 1.0));
        assert!(run(0.5, 1.0) > run(0.5, 0.2));
    }

    #[test]
    fn tone_filter_dulls_every_method_and_brush_is_audible() {
        let run = |kind: BeaterKind, tone: f64, layer: f64| {
            let mut e = Engine::new_const();
            e.set_sample_rate(24000.0);
            e.beater = Beater {
                kind,
                hardness: 0.5,
                layer,
                tone,
            };
            kick(&mut e);
            e.trigger(1.0);
            render(&mut e, 12000)
        };
        let dry = run(BeaterKind::None, 0.0, 0.0);
        let felt = run(BeaterKind::Felt, 1.0, 0.0);
        assert!(
            brightness(&felt) < brightness(&dry),
            "felt must dull the kick's click"
        );
        let brush = run(BeaterKind::Brush, 1.0, 1.0);
        let swish: f64 = brush[..2400]
            .iter()
            .zip(&felt[..2400])
            .map(|(a, b)| ((a - b) as f64).powi(2))
            .sum();
        assert!(
            swish > 1e-3,
            "brush layer should add audible noise: {swish}"
        );
        assert!(brush.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn reverb_tail_outlives_the_voices_and_mix_zero_is_dry() {
        let run = |mix: f64, kind: ReverbKind| {
            let mut e = Engine::new_const();
            e.set_sample_rate(24000.0);
            e.reverb = ReverbSettings {
                kind,
                time: 4.0,
                mix,
                damp: 0.4,
            };
            kick(&mut e);
            e.trigger(1.0);
            let out = render(&mut e, 24000 * 3);
            (out, e.active_voices())
        };
        let (dry, _) = run(0.0, ReverbKind::Hall);
        let (off, _) = run(0.5, ReverbKind::Off);
        assert_eq!(dry, off, "mix 0 and reverb off must both be the dry signal");
        let (wet, active) = run(0.5, ReverbKind::Hall);
        assert_eq!(active, 0, "voices have ended");
        let tail = |x: &[f32]| {
            x[24000 * 2..]
                .iter()
                .map(|v| (*v as f64).powi(2))
                .sum::<f64>()
        };
        assert!(tail(&dry) < 1e-12, "kick is over after 2 s");
        assert!(
            tail(&wet) > 1e-6,
            "the hall must still ring after the kick has ended"
        );
        assert!(wet.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
    }

    #[test]
    fn peak_meter_reports_pre_limiter_level_and_resets() {
        let mut e = Engine::new_const();
        e.set_sample_rate(24000.0);
        kick(&mut e);
        e.master = 0.5;
        e.trigger(1.0);
        render(&mut e, 4800);
        let quiet = e.take_peak();
        assert!(quiet > 0.1 && quiet < 1.0, "{quiet}");
        assert_eq!(e.take_peak(), 0.0, "reading the meter resets it");
        e.master = 8.0;
        e.trigger(1.0);
        render(&mut e, 4800);
        assert!(
            e.take_peak() > 1.0,
            "a hot patch must read above 1.0 (limiter saturating)"
        );
    }

    #[test]
    fn compressor_is_transparent_for_quiet_signals_and_tames_stacked_hits() {
        let run = |comp: bool, master: f64, n: usize| {
            let mut e = Engine::new_const();
            e.set_sample_rate(24000.0);
            kick(&mut e);
            e.comp = comp;
            e.master = master;
            for _ in 0..n {
                e.trigger(1.0);
            }
            let mut buf = vec![0.0f32; 4800];
            e.process(&mut buf);
            buf
        };
        // a single quiet hit is bit-identical with the compressor on or off
        assert_eq!(run(true, 0.2, 1), run(false, 0.2, 1));
        // many stacked voices: peak is lower with the compressor, finite, and never above 1
        let peak = |b: &[f32]| b.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let (on, off) = (run(true, 0.7, 8), run(false, 0.7, 8));
        assert!(on.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        assert!(peak(&on) < peak(&off), "{} vs {}", peak(&on), peak(&off));
    }
}
