//! The synthesis methods (five under evaluation, plus the resonator bank and FM), as streaming per-sample sources.
//!
//! Parameters are a flat `&[f64]` of *physical* values in the order of the Python `Spec`
//! (see `spec/golden.json`). Methods whose Python reference peak-normalises over the first
//! 0.4 s (Duffing, dispersion chirp, modal) do the same here by probing a clone at trigger
//! time. That costs one 0.4 s render per hit; fine offline, to be moved off the audio thread.
use libm::{cos, exp, pow, rint, sin, tanh};

use crate::util::{decay, decay_mul, flush, soft_drive, Click, TAU};

pub const MAX_PARAMS: usize = 32;
const NORM_SECONDS: f64 = 0.4;
const MAX_SECTIONS: usize = 150;
use crate::cymbal_data::{BANDS, EDGES, HIT_T60, MODES, N_BANDS, N_KINDS, N_MODES as N_CYM_MODES};

use crate::shaker_data::{
    Stroke, EDGES as SH_EDGES, JINGLES, N_BANDS as SH_BANDS, N_JINGLES as SH_JINGLES,
    N_KINDS as SH_KINDS, N_POINTS as SH_POINTS, STROKES,
};

const N_CYCLES: usize = 120;
const K_FREE: usize = 8;
const N_MODES: usize = 6;
const N_RES: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Method {
    Osc = 0,
    Duffing = 1,
    Dispersion = 2,
    Cycle = 3,
    Modal = 4,
    Reson = 5,
    Fm = 6,
    Fm4 = 7,
    Metal = 8,
    Hat = 9,
    Rattle = 10,
    Tine = 11,
    Organ = 12,
    Shaker = 13,
    Cymbal = 14,
    Pot = 15,
}

pub const METHODS: [Method; 16] = [
    Method::Osc,
    Method::Duffing,
    Method::Dispersion,
    Method::Cycle,
    Method::Modal,
    Method::Reson,
    Method::Fm,
    Method::Fm4,
    Method::Metal,
    Method::Hat,
    Method::Rattle,
    Method::Tine,
    Method::Organ,
    Method::Shaker,
    Method::Cymbal,
    Method::Pot,
];

impl Method {
    pub fn from_index(i: usize) -> Option<Method> {
        METHODS.get(i).copied()
    }
    pub fn name(self) -> &'static str {
        [
            "osc",
            "duffing",
            "dispersion",
            "cycle",
            "modal",
            "reson",
            "fm",
            "fm4",
            "metal",
            "hat",
            "rattle",
            "tine",
            "organ",
            "shaker",
            "cymbal",
            "pot",
        ][self as usize]
    }
    pub fn n_params(self) -> usize {
        [8, 7, 9, 25, 22, 25, 11, 18, 10, 12, 9, 19, 21, 14, 13, 17][self as usize]
    }
}

fn probe_peak(mut f: impl FnMut() -> f64, n: usize) -> f64 {
    let mut peak = 0.0f64;
    for _ in 0..n {
        let y = f();
        if y.abs() > peak {
            peak = y.abs();
        }
    }
    peak
}

// ---------------------------------------------------------------------------- tine
/// Velocity at which the tine sounds exactly as its parameters say.
const TINE_NOMINAL_VEL: f64 = 0.8;

/// Struck tine in front of an electromagnetic pickup (tine electric piano; also bells, tuned
/// percussion and kicks). The tine swings almost as a sine (fundamental, plus a tone bar a fraction of a
/// hertz away) with a short inharmonic overtone for the bell. The pickup sees it through a bell-shaped
/// flux curve `exp(-z^2)`, `z = offset + depth * x`, and puts out the flux's rate of change, which is
/// where the harmonics come from: a larger swing barks, an offset of 0 jumps to the octave.
/// Params: f0, drop, drop_ms, t60, depth, offset, bell, bell_ratio, bell_t60, punch, punch_t60, beat,
/// vel_sens, click, click_ms, drive, then trem_hz, trem and release_ms (used by the engine).
/// Mirrors `experiments/kdeval/synth/tine.py`.
#[derive(Clone)]
struct Tine {
    sr: f64,
    f0: f64,
    drop_m1: f64,
    drop_env: f64,
    drop_mul: f64,
    amp: f64,
    amp_mul: f64,
    punch: f64,
    punch0: f64,
    punch_mul: f64,
    bell: f64,
    bell0: f64,
    bell_ratio: f64,
    bell_mul: f64,
    beat: f64,
    depth: f64,
    offset: f64,
    vel_sens: f64,
    norm: f64,
    phase: f64,
    bar: f64,
    over: f64,
    flux: f64,
}

impl Tine {
    fn new(p: &[f64], sr: f64) -> Self {
        let (depth, offset) = (p[4], p[5]);
        // level: the largest pickup output of a steady sine swing of this depth (independent of pitch)
        let mut top = 0.05f64;
        for i in 0..64 {
            let a = TAU * i as f64 / 64.0;
            let z = offset + depth * sin(a);
            top = top.max((2.0 * z * exp(-z * z) * depth * cos(a)).abs());
        }
        // an overtone above 0.4 x the sample rate would alias: leave it out
        let bell = if p[0] * p[7] < 0.4 * sr { p[6] } else { 0.0 };
        Tine {
            sr,
            f0: p[0],
            drop_m1: p[1] - 1.0,
            drop_env: 1.0,
            drop_mul: exp(-1.0 / (p[2] * 1e-3 * sr)),
            amp: 1.0,
            amp_mul: decay_mul(p[3], sr),
            punch: p[9],
            punch0: p[9],
            punch_mul: decay_mul(p[10], sr),
            bell,
            bell0: bell,
            bell_ratio: p[7],
            bell_mul: decay_mul(p[8], sr),
            beat: p[11],
            depth,
            offset,
            vel_sens: p[12],
            norm: 1.0 / top,
            phase: 0.0,
            bar: 0.0,
            over: 0.0,
            flux: exp(-offset * offset),
        }
    }

    fn set_velocity(&mut self, velocity: f64) {
        let v = velocity.clamp(0.05, 1.0) / TINE_NOMINAL_VEL;
        self.depth *= pow(v, 1.5 * self.vel_sens);
        self.bell *= pow(v, 2.0 * self.vel_sens);
        self.bell0 = self.bell;
    }

    #[inline]
    fn tick(&mut self) -> f64 {
        let f = self.f0 * (1.0 + self.drop_m1 * self.drop_env);
        self.phase += f / self.sr;
        self.bar += (f + 1.5 * self.beat) / self.sr;
        self.over += f * self.bell_ratio / self.sr;
        let mix = 0.3 * self.beat;
        let body = (1.0 - mix) * sin(TAU * self.phase) + mix * sin(TAU * self.bar);
        let x = body * self.amp * (1.0 + self.punch) + self.bell * sin(TAU * self.over);
        let z = self.offset + self.depth * x;
        let flux = exp(-z * z);
        let y = (flux - self.flux) * self.sr / (TAU * f) * self.norm;
        self.flux = flux;
        decay(&mut self.drop_env, self.drop_mul);
        decay(&mut self.amp, self.amp_mul);
        decay(&mut self.punch, self.punch_mul);
        decay(&mut self.bell, self.bell_mul);
        y
    }
}

// --------------------------------------------------------------------------- organ
/// Frequencies of the nine drawbars relative to the 8' pitch: 16', 5 1/3', 8', 4', 2 2/3', 2',
/// 1 3/5', 1 1/3', 1'.
const DRAWBARS: [f64; 9] = [0.5, 1.5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0];
const ORGAN_ATTACK_S: f64 = 0.004;

/// Tonewheel organ: nine sine "drawbars" (each step is 3 dB, 0 = off) that hold as long as the voice
/// does, plus the decaying percussion tone on the 2nd or 3rd harmonic. The key click is the hit's
/// noise click; the drive is the hit's drive. Rotary speaker, preamp, gate and release are the
/// engine's. Params: f0, the nine drawbars, perc, perc_harm, perc_t60, click, click_ms, drive, then
/// gate_ms, release_ms, rotary, fast and preamp (engine).
/// Mirrors `experiments/kdeval/synth/organ.py`.
#[derive(Clone)]
struct Organ {
    sr: f64,
    inc: f64,
    phase: f64,
    level: [f64; 9],
    norm: f64,
    perc: f64,
    perc0: f64,
    perc_harm: f64,
    perc_mul: f64,
}

impl Organ {
    fn new(p: &[f64], sr: f64) -> Self {
        let mut level = [0.0; 9];
        let mut sum = 0.0;
        for (k, l) in level.iter_mut().enumerate() {
            let bar = rint(p[1 + k]).clamp(0.0, 8.0);
            // a drawbar above 0.45 x the sample rate would alias: leave it out
            if bar > 0.0 && p[0] * DRAWBARS[k] < 0.45 * sr {
                *l = pow(10.0, (bar - 8.0) * 3.0 / 20.0);
                sum += *l;
            }
        }
        Organ {
            sr,
            inc: p[0] / sr,
            phase: 0.0,
            level,
            // more drawbars are louder, but less than in proportion
            norm: 0.6 / pow(sum.max(1.0), 0.7),
            perc: p[10],
            perc0: p[10],
            perc_harm: rint(p[11]),
            perc_mul: decay_mul(p[12], sr),
        }
    }

    #[inline]
    fn tick(&mut self) -> f64 {
        self.phase += self.inc;
        let mut y = 0.0;
        for (k, l) in self.level.iter().enumerate() {
            if *l > 0.0 {
                y += l * sin(TAU * self.phase * DRAWBARS[k]);
            }
        }
        let y = y * self.norm + 0.5 * self.perc * sin(TAU * self.phase * self.perc_harm);
        decay(&mut self.perc, self.perc_mul);
        let t = self.phase / (self.inc * self.sr);
        y * (t / ORGAN_ATTACK_S).min(1.0)
    }
}

// ---------------------------------------------------------------------------- osc
#[derive(Clone)]
struct Osc {
    sr: f64,
    phase: f64,
    f_end: f64,
    ratio_m1: f64,
    env: f64,
    env_mul: f64,
    amp: f64,
    amp_mul: f64,
}

impl Osc {
    fn new(p: &[f64], sr: f64) -> Self {
        Osc {
            sr,
            phase: 0.0,
            f_end: p[0],
            ratio_m1: p[1] - 1.0,
            env: 1.0,
            env_mul: exp(-1.0 / (p[2] * 1e-3 * sr)),
            amp: 1.0,
            amp_mul: decay_mul(p[3], sr),
        }
    }
    #[inline]
    fn tick(&mut self) -> f64 {
        let f = self.f_end * (1.0 + self.ratio_m1 * self.env);
        self.phase += f / self.sr;
        let y = sin(TAU * self.phase) * self.amp;
        decay(&mut self.env, self.env_mul);
        decay(&mut self.amp, self.amp_mul);
        y
    }
}

// ------------------------------------------------------------------------ duffing
#[derive(Clone)]
struct Duffing {
    x: f64,
    v: f64,
    c1: f64,
    c2: f64,
    nl: f64,
    dt: f64,
    gain: f64,
}

impl Duffing {
    const OS: usize = 2;
    fn build(p: &[f64], sr: f64) -> Self {
        let w0 = TAU * p[0];
        Duffing {
            x: 0.0,
            v: w0,
            c1: 2.0 * p[1] * w0,
            c2: w0 * w0,
            nl: p[2],
            dt: 1.0 / (sr * Self::OS as f64),
            gain: 1.0,
        }
    }
    fn norm(p: &[f64], sr: f64) -> f64 {
        let mut probe = Self::build(p, sr);
        1.0 / (probe_peak(|| probe.core(), (NORM_SECONDS * sr + 0.5) as usize) + 1e-12)
    }
    fn new(p: &[f64], sr: f64, norm: Option<f64>) -> Self {
        let mut d = Self::build(p, sr);
        d.gain = norm.unwrap_or_else(|| Self::norm(p, sr));
        d
    }
    #[inline]
    fn step(&mut self) {
        let a = -self.c1 * self.v - self.c2 * self.x * (1.0 + self.nl * self.x * self.x);
        self.v = flush(self.v + a * self.dt); // semi-implicit (symplectic) Euler
        self.x = flush(self.x + self.v * self.dt);
    }
    #[inline]
    fn core(&mut self) -> f64 {
        self.step();
        let out = self.x; // recorded after the first sub-step, like the reference
        for _ in 1..Self::OS {
            self.step();
        }
        out
    }
    #[inline]
    fn tick(&mut self) -> f64 {
        self.core() * self.gain
    }
}

// ---------------------------------------------------------------------- dispersion
#[derive(Clone)]
struct Chain {
    m: usize,
    a: [f64; MAX_SECTIONS],
    z: [f64; MAX_SECTIONS],
}

impl Chain {
    #[inline]
    fn tick(&mut self, mut x: f64) -> f64 {
        for k in 0..self.m {
            let y = self.a[k] * x + self.z[k];
            self.z[k] = x - self.a[k] * y;
            x = y;
        }
        x
    }
}

#[derive(Clone)]
struct Dispersion {
    sr: f64,
    chain: Chain,
    pulse_len: usize,
    n: usize,
    gain: f64,
    env: f64,
    env_mul: f64,
    tail_f: f64,
    tail_env: f64,
    tail_mul: f64,
    tail_level: f64,
    /// Keeps the tail continuous when a retune changes its frequency (radians).
    tail_off: f64,
}

impl Dispersion {
    fn build(p: &[f64], sr: f64) -> Self {
        let m = (rint(p[1]) as usize).clamp(1, MAX_SECTIONS);
        let mut chain = Chain {
            m,
            a: [0.0; MAX_SECTIONS],
            z: [0.0; MAX_SECTIONS],
        };
        for (k, a) in chain.a.iter_mut().enumerate().take(m) {
            let f = if m > 1 {
                k as f64 / (m - 1) as f64
            } else {
                0.0
            };
            *a = p[2] + (p[3] - p[2]) * f;
        }
        Dispersion {
            sr,
            chain,
            pulse_len: ((p[0] * 1e-3 * sr) as usize).max(2),
            n: 0,
            gain: 1.0,
            env: 1.0,
            env_mul: decay_mul(p[4], sr),
            tail_f: p[5],
            tail_env: 1.0,
            tail_mul: decay_mul(p[6], sr),
            tail_level: p[7],
            tail_off: 0.0,
        }
    }
    fn norm(p: &[f64], sr: f64) -> f64 {
        let mut probe = Self::build(p, sr);
        1.0 / (probe_peak(|| probe.chirp(), (NORM_SECONDS * sr + 0.5) as usize) + 1e-12)
    }
    fn new(p: &[f64], sr: f64, norm: Option<f64>) -> Self {
        let mut d = Self::build(p, sr);
        d.gain = norm.unwrap_or_else(|| Self::norm(p, sr));
        d
    }
    #[inline]
    fn chirp(&mut self) -> f64 {
        let x = if self.n < self.pulse_len {
            sin(core::f64::consts::PI * self.n as f64 / self.pulse_len as f64)
        } else {
            0.0
        };
        self.n += 1;
        self.chain.tick(x)
    }
    #[inline]
    fn tick(&mut self) -> f64 {
        let n = self.n;
        // once the chirp envelope has decayed to 0 the allpass chain no longer matters: skip it
        let c = if self.env > 0.0 {
            self.chirp() * self.gain * self.env
        } else {
            self.n += 1;
            0.0
        };
        let tail = sin(TAU * self.tail_f * n as f64 / self.sr + self.tail_off)
            * self.tail_env
            * self.tail_level;
        decay(&mut self.env, self.env_mul);
        decay(&mut self.tail_env, self.tail_mul);
        c + tail
    }
}

// -------------------------------------------------------------------------- cycle
#[derive(Clone)]
struct Cycle {
    sr: f64,
    bounds: [f64; N_CYCLES + 1],
    period: [f64; N_CYCLES],
    amp_lin: [f64; N_CYCLES],
    m0: f64,
    kc: f64,
    ci: usize,
    /// Sample position (fractional after a retune).
    n: f64,
    amp: f64,
    amp_mul: f64,
}

impl Cycle {
    fn new(p: &[f64], sr: f64) -> Self {
        let mut c = Cycle {
            sr,
            bounds: [0.0; N_CYCLES + 1],
            period: [0.0; N_CYCLES],
            amp_lin: [1.0; N_CYCLES],
            m0: p[4],
            kc: p[5],
            ci: 0,
            n: 0.0,
            amp: 1.0,
            amp_mul: decay_mul(p[3], sr),
        };
        for k in 0..N_CYCLES {
            let f = p[1] + (p[0] - p[1]) * exp(-(k as f64) / p[2]);
            let mut per = sr / f;
            if k < K_FREE {
                per *= 1.0 + p[9 + k];
                c.amp_lin[k] = libm::pow(10.0, p[17 + k] / 20.0);
            }
            c.period[k] = per;
            c.bounds[k + 1] = c.bounds[k] + per;
        }
        c
    }
    #[inline]
    fn tick(&mut self) -> f64 {
        let n = self.n;
        while self.ci < N_CYCLES - 1 && n >= self.bounds[self.ci + 1] {
            self.ci += 1;
        }
        let phi = (n - self.bounds[self.ci]) / self.period[self.ci];
        let morph = self.m0 * exp(-(self.ci as f64) / self.kc);
        let s = sin(TAU * phi);
        let shaped = tanh(4.0 * s) / tanh(4.0);
        let y = ((1.0 - morph) * s + morph * shaped) * self.amp * self.amp_lin[self.ci];
        decay(&mut self.amp, self.amp_mul);
        self.n += 1.0;
        y
    }
}

// -------------------------------------------------------------------------- modal
#[derive(Clone)]
struct Modal {
    sr: f64,
    f0: f64,
    glide: f64,
    genv: f64,
    gmul: f64,
    ratio: [f64; N_MODES],
    phase: [f64; N_MODES],
    amp: [f64; N_MODES],
    mul: [f64; N_MODES],
    gain_i: [f64; N_MODES],
    norm: f64,
}

impl Modal {
    fn build(p: &[f64], sr: f64) -> Self {
        let mut m = Modal {
            sr,
            f0: p[0],
            glide: p[1],
            genv: 1.0,
            gmul: exp(-1.0 / (p[2] * 1e-3 * sr)),
            ratio: [1.0; N_MODES],
            phase: [0.0; N_MODES],
            amp: [1.0; N_MODES],
            mul: [0.0; N_MODES],
            gain_i: [0.0; N_MODES],
            norm: 1.0,
        };
        for i in 0..N_MODES {
            if i > 0 {
                m.ratio[i] = p[4 + i];
            }
            m.mul[i] = decay_mul(p[10 + i], sr);
            m.gain_i[i] = p[16 + i];
        }
        m
    }
    fn norm(p: &[f64], sr: f64) -> f64 {
        let mut probe = Self::build(p, sr);
        1.0 / (probe_peak(|| probe.core(), (NORM_SECONDS * sr + 0.5) as usize) + 1e-12)
    }
    fn new(p: &[f64], sr: f64, norm: Option<f64>) -> Self {
        let mut m = Self::build(p, sr);
        m.norm = norm.unwrap_or_else(|| Self::norm(p, sr));
        m
    }
    #[inline]
    fn core(&mut self) -> f64 {
        let g = 1.0 + self.glide * self.genv;
        let mut x = 0.0;
        for i in 0..N_MODES {
            self.phase[i] += self.f0 * self.ratio[i] * g / self.sr;
            x += self.gain_i[i] * sin(TAU * self.phase[i]) * self.amp[i];
            decay(&mut self.amp[i], self.mul[i]);
        }
        decay(&mut self.genv, self.gmul);
        x
    }
    #[inline]
    fn tick(&mut self) -> f64 {
        self.core() * self.norm
    }
}

// -------------------------------------------------------------------------- reson
/// Bank of 8 damped resonators driven by the strike's contact force (beater): shell, cavity,
/// rim, sympathetic ring. Params: f0, r1..r7 (frequency ratios), t0..t7 (T60 s), g0..g7 (gains).
/// Each mode is a 2-pole resonator `y = c1 y1 - c2 y2 + g sin(w) x`, whose impulse response
/// peaks at about `g`; a unit-area force pulse therefore excites low modes at full level.
#[derive(Clone)]
struct Reson {
    sr: f64,
    c1: [f64; 2 * N_RES],
    c2: [f64; 2 * N_RES],
    b: [f64; 2 * N_RES],
    y1: [f64; 2 * N_RES],
    y2: [f64; 2 * N_RES],
    /// Modes in use: `N_RES`, or twice that with `doublet` (each mode gets a detuned partner).
    n: usize,
}

/// Frequency factors of the detuned partners (1 + up to 0.6 % x `doublet`) from an integer LCG;
/// mirrors `doublet_partners` in `experiments/kdeval/synth/beater.py`.
fn doublet_factor(seed: &mut u32, doublet: f64) -> f64 {
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    1.0 + doublet * 0.006 * (0.4 + 0.6 * (*seed as f64 / 4294967296.0))
}

impl Reson {
    fn new(p: &[f64], sr: f64) -> Self {
        let mut r = Reson {
            sr,
            c1: [0.0; 2 * N_RES],
            c2: [0.0; 2 * N_RES],
            b: [0.0; 2 * N_RES],
            y1: [0.0; 2 * N_RES],
            y2: [0.0; 2 * N_RES],
            n: N_RES,
        };
        let doublet = p[24];
        let mut seed: u32 = 2468;
        for i in 0..N_RES {
            let ratio = if i == 0 { 1.0 } else { p[i] };
            let f = (p[0] * ratio).min(0.45 * sr);
            let w = TAU * f / sr;
            let rad = decay_mul(p[8 + i], sr);
            r.c1[i] = 2.0 * rad * cos(w);
            r.c2[i] = rad * rad;
            r.b[i] = p[16 + i] * sin(w);
            let fac = doublet_factor(&mut seed, doublet);
            if doublet > 0.0 {
                let w2 = TAU * (f * fac).min(0.45 * sr) / sr;
                r.c1[N_RES + i] = 2.0 * rad * cos(w2);
                r.c2[N_RES + i] = rad * rad;
                r.b[N_RES + i] = 0.8 * p[16 + i] * sin(w2);
            }
        }
        if doublet > 0.0 {
            r.n = 2 * N_RES;
        }
        r
    }
    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        let mut s = 0.0;
        for i in 0..self.n {
            let y = self.c1[i] * self.y1[i] - self.c2[i] * self.y2[i] + self.b[i] * x;
            self.y2[i] = self.y1[i];
            self.y1[i] = flush(y);
            s += y;
        }
        s
    }
}

// ------------------------------------------------------------------------------ fm
/// 2-operator FM drum: carrier with an exponential pitch drop (as `osc`), modulator at
/// `mod_ratio` x the carrier with self-feedback, and a decaying modulation index.
/// Params: f_end, ratio, tau_ms, t60, mod_ratio, index, index_ms, fb, click, click_ms, drive.
#[derive(Clone)]
struct Fm {
    sr: f64,
    pc: f64,
    pm: f64,
    m: f64,
    f_end: f64,
    ratio_m1: f64,
    mod_ratio: f64,
    fb: f64,
    env: f64,
    env_mul: f64,
    idx: f64,
    idx0: f64,
    idx_mul: f64,
    amp: f64,
    amp_mul: f64,
}

impl Fm {
    fn new(p: &[f64], sr: f64) -> Self {
        Fm {
            sr,
            pc: 0.0,
            pm: 0.0,
            m: 0.0,
            f_end: p[0],
            ratio_m1: p[1] - 1.0,
            mod_ratio: p[4],
            fb: p[7],
            env: 1.0,
            env_mul: exp(-1.0 / (p[2] * 1e-3 * sr)),
            idx: p[5],
            idx0: p[5],
            idx_mul: exp(-1.0 / (p[6] * 1e-3 * sr)),
            amp: 1.0,
            amp_mul: decay_mul(p[3], sr),
        }
    }
    #[inline]
    fn tick(&mut self) -> f64 {
        let f = self.f_end * (1.0 + self.ratio_m1 * self.env);
        self.pc += f / self.sr;
        self.pm += f * self.mod_ratio / self.sr;
        self.m = sin(TAU * self.pm + self.fb * self.m);
        let y = sin(TAU * self.pc + self.idx * self.m) * self.amp;
        decay(&mut self.env, self.env_mul);
        decay(&mut self.idx, self.idx_mul);
        decay(&mut self.amp, self.amp_mul);
        y
    }
}

// ---------------------------------------------------------------------------- fm4
/// Modulators of ops 1..3 (op 4 has only self-feedback) and the carrier set, per algorithm.
/// Bit k-1 set = op k. Mirrors `ALGOS` in `experiments/kdeval/synth/fm.py`.
const FM4_ALGOS: [([u8; 3], u8); 8] = [
    ([0b0010, 0b0100, 0b1000], 0b0001), // 0: 4 > 3 > 2 > 1
    ([0b0010, 0b1100, 0b0000], 0b0001), // 1: (3 + 4) > 2 > 1
    ([0b0110, 0b0000, 0b1000], 0b0001), // 2: 4 > 3 > 1, 2 > 1
    ([0b1110, 0b0000, 0b0000], 0b0001), // 3: 2, 3, 4 > 1
    ([0b0010, 0b0000, 0b1000], 0b0101), // 4: 2 > 1, 4 > 3
    ([0b1000, 0b1000, 0b1000], 0b0111), // 5: 4 > 1, 2, 3
    ([0b0000, 0b0000, 0b1000], 0b0111), // 6: 4 > 3, plus 1 and 2
    ([0b0000, 0b0000, 0b0000], 0b1111), // 7: additive
];

/// 4-operator FM with 8 algorithms. Params: f_end, ratio, tau_ms, t60, algo, r2..r4, i2..i4
/// (index as modulator, level index/12 as carrier), d2..d4 (decay ms), fb (op 4), click,
/// click_ms, drive.
#[derive(Clone)]
struct Fm4 {
    sr: f64,
    f_end: f64,
    ratio_m1: f64,
    env: f64,
    env_mul: f64,
    ratio: [f64; 4],
    phase: [f64; 4],
    amp: [f64; 4],
    amp_mul: [f64; 4],
    idx: [f64; 4],
    mods: [u8; 3],
    carriers: u8,
    inv_n: f64,
    fb: f64,
    s4: f64,
}

impl Fm4 {
    fn new(p: &[f64], sr: f64) -> Self {
        let algo = (rint(p[4]) as i64).clamp(0, 7) as usize;
        let (mods, carriers) = FM4_ALGOS[algo];
        Fm4 {
            sr,
            f_end: p[0],
            ratio_m1: p[1] - 1.0,
            env: 1.0,
            env_mul: exp(-1.0 / (p[2] * 1e-3 * sr)),
            ratio: [1.0, p[5], p[6], p[7]],
            phase: [0.0; 4],
            amp: [1.0; 4],
            amp_mul: [
                decay_mul(p[3], sr),
                exp(-1.0 / (p[11] * 1e-3 * sr)),
                exp(-1.0 / (p[12] * 1e-3 * sr)),
                exp(-1.0 / (p[13] * 1e-3 * sr)),
            ],
            idx: [1.0, p[8], p[9], p[10]],
            mods,
            carriers,
            inv_n: 1.0 / carriers.count_ones() as f64,
            fb: p[14],
            s4: 0.0,
        }
    }
    #[inline]
    fn tick(&mut self) -> f64 {
        let f = self.f_end * (1.0 + self.ratio_m1 * self.env);
        for k in 0..4 {
            self.phase[k] += f * self.ratio[k] / self.sr;
        }
        let mut o = [0.0f64; 4];
        let mut y = 0.0;
        for k in (0..4).rev() {
            let s = if k == 3 {
                self.s4 = sin(TAU * self.phase[3] + self.fb * self.s4);
                self.s4
            } else {
                let mut m = 0.0;
                for (j, oj) in o.iter().enumerate() {
                    if self.mods[k] & (1 << j) != 0 {
                        m += oj;
                    }
                }
                sin(TAU * self.phase[k] + m)
            };
            o[k] = self.idx[k] * self.amp[k] * s;
            if self.carriers & (1 << k) != 0 {
                y += if k == 0 {
                    self.amp[0] * s
                } else {
                    self.idx[k] / 12.0 * self.amp[k] * s
                };
            }
        }
        decay(&mut self.env, self.env_mul);
        for k in 0..4 {
            decay(&mut self.amp[k], self.amp_mul[k]);
        }
        y * self.inv_n
    }
}

// --------------------------------------------------------------------------- metal
/// The TR-808 hat / cowbell oscillator ratios, normalised to the first (205.3 Hz).
const METAL_RATIOS: [f64; 6] = [
    1.0,
    304.4 / 205.3,
    369.6 / 205.3,
    522.7 / 205.3,
    540.0 / 205.3,
    800.0 / 205.3,
];

/// Six square waves at warped 808 ratios, band-passed (two one-pole high-pass + two low-pass
/// sections), one exponential decay. Params: f_end, ratio, tau_ms, t60, warp, lo, hi, click,
/// click_ms, drive.
#[derive(Clone)]
struct Metal {
    sr: f64,
    f_end: f64,
    ratio_m1: f64,
    env: f64,
    env_mul: f64,
    amp: f64,
    amp_mul: f64,
    r: [f64; 6],
    phase: [f64; 6],
    g_lo: f64,
    g_hi: f64,
    s: [f64; 4],
}

impl Metal {
    fn new(p: &[f64], sr: f64) -> Self {
        let mut r = [0.0; 6];
        for (k, rk) in r.iter_mut().enumerate() {
            *rk = libm::pow(METAL_RATIOS[k], 1.0 + p[4]);
        }
        let hi = if p[6] < 0.45 * sr { p[6] } else { 0.45 * sr };
        Metal {
            sr,
            f_end: p[0],
            ratio_m1: p[1] - 1.0,
            env: 1.0,
            env_mul: exp(-1.0 / (p[2] * 1e-3 * sr)),
            amp: 1.0,
            amp_mul: decay_mul(p[3], sr),
            r,
            phase: [0.0; 6],
            g_lo: 1.0 - exp(-TAU * p[5] / sr),
            g_hi: 1.0 - exp(-TAU * hi / sr),
            s: [0.0; 4],
        }
    }
    #[inline]
    fn tick(&mut self) -> f64 {
        let f = self.f_end * (1.0 + self.ratio_m1 * self.env);
        let mut x = 0.0;
        for k in 0..6 {
            self.phase[k] += f * self.r[k] / self.sr;
            x += if self.phase[k] - libm::floor(self.phase[k]) < 0.5 {
                1.0
            } else {
                -1.0
            };
        }
        x /= 6.0;
        self.s[0] += self.g_lo * (x - self.s[0]);
        x -= self.s[0];
        self.s[1] += self.g_lo * (x - self.s[1]);
        x -= self.s[1];
        self.s[2] += self.g_hi * (x - self.s[2]);
        x = self.s[2];
        self.s[3] += self.g_hi * (x - self.s[3]);
        x = self.s[3];
        let y = x * self.amp;
        decay(&mut self.env, self.env_mul);
        decay(&mut self.amp, self.amp_mul);
        y
    }
}

// ----------------------------------------------------------------------------- hat
const N_PLATE: usize = 32;

/// Dense inharmonic plate: 32 resonators on a jittered log lattice, driven by the contact force
/// (a unit impulse without a beater). Params: f_lo, span, chaos, t60, damp, edge, bloom, snap,
/// click, click_ms, drive. Mirrors `experiments/kdeval/synth/hat.py` (same integer LCG).
#[derive(Clone)]
struct Hat {
    sr: f64,
    c1: [f64; 2 * N_PLATE],
    c2: [f64; 2 * N_PLATE],
    b: [f64; 2 * N_PLATE],
    y1: [f64; 2 * N_PLATE],
    y2: [f64; 2 * N_PLATE],
    /// Modes in use: `N_PLATE`, or twice that with `doublet`.
    n: usize,
    /// Swell: `rem` is the part of the swell still to come (1 -> 0), `keep` its per-sample factor.
    rem: [f64; N_PLATE],
    keep: [f64; N_PLATE],
    norm: f64,
    snap: f64,
    snap_env: f64,
    snap_mul: f64,
}

impl Hat {
    fn new(p: &[f64], sr: f64) -> Self {
        let mut h = Hat {
            sr,
            c1: [0.0; 2 * N_PLATE],
            c2: [0.0; 2 * N_PLATE],
            b: [0.0; 2 * N_PLATE],
            y1: [0.0; 2 * N_PLATE],
            y2: [0.0; 2 * N_PLATE],
            n: N_PLATE,
            rem: [1.0; N_PLATE],
            keep: [0.0; N_PLATE],
            norm: 0.0,
            snap: p[7],
            snap_env: 1.0,
            snap_mul: exp(-1.0 / (0.002 * sr)),
        };
        let mut s: u32 = 12345;
        let mut energy = 0.0;
        let doublet = p[11];
        let mut pseed: u32 = 54321;
        for k in 0..N_PLATE {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            let ja = s as f64 / 4294967296.0;
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            let gb = s as f64 / 4294967296.0;
            let pos = ((k as f64 + (ja - 0.5) * p[2] * 2.4) / (N_PLATE - 1) as f64).clamp(0.0, 1.0);
            let f = (p[0] * libm::exp2(p[1] * pos)).min(0.45 * sr);
            let t60 = (p[3] * libm::pow(p[0] / f, p[4])).max(0.004);
            let g = (0.35 + 0.65 * gb) * libm::pow(f / p[0], p[5] - 0.5);
            let w = TAU * f / sr;
            let rad = decay_mul(t60, sr);
            h.c1[k] = 2.0 * rad * cos(w);
            h.c2[k] = rad * rad;
            h.b[k] = g * sin(w);
            let tau = p[6] * 0.03 * pos;
            h.keep[k] = if tau <= 0.0 {
                0.0
            } else {
                exp(-1.0 / (tau * sr))
            };
            energy += g * g;
            let fac = doublet_factor(&mut pseed, doublet);
            if doublet > 0.0 {
                let w2 = TAU * (f * fac).min(0.45 * sr) / sr;
                h.c1[N_PLATE + k] = 2.0 * rad * cos(w2);
                h.c2[N_PLATE + k] = rad * rad;
                h.b[N_PLATE + k] = 0.8 * g * sin(w2);
            }
        }
        if doublet > 0.0 {
            h.n = 2 * N_PLATE;
            energy *= 1.64;
        }
        h.norm = 1.5 / libm::sqrt(energy);
        h
    }
    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        let mut s = 0.0;
        for k in 0..N_PLATE {
            let y = self.c1[k] * self.y1[k] - self.c2[k] * self.y2[k] + self.b[k] * x;
            self.y2[k] = self.y1[k];
            self.y1[k] = flush(y);
            let mut yy = y;
            if self.n > N_PLATE {
                let j = N_PLATE + k;
                let yp = self.c1[j] * self.y1[j] - self.c2[j] * self.y2[j] + self.b[j] * x;
                self.y2[j] = self.y1[j];
                self.y1[j] = flush(yp);
                yy += yp;
            }
            self.rem[k] *= self.keep[k];
            s += yy * (1.0 - self.rem[k]);
        }
        let out = s * self.norm * (1.0 + self.snap * self.snap_env);
        self.snap_env *= self.snap_mul;
        out
    }
}

// --------------------------------------------------------------------------- rattle
const N_RATTLE: usize = 16;

/// Stream of micro-impacts (bouncing ball, gravel, chain, rattling can). Params: rate, accel,
/// jitter, f_lo, f_span, hit_t60, amp_var, t60, drive. Mirrors `experiments/kdeval/synth/rattle.py`
/// (same integer LCG, so the stream is identical).
#[derive(Clone)]
struct Rattle {
    sr: f64,
    p: [f64; 9],
    seed: u32,
    next: f64,
    gap: f64,
    voice: usize,
    i: f64,
    c1: [f64; N_RATTLE],
    c2: [f64; N_RATTLE],
    b: [f64; N_RATTLE],
    y1: [f64; N_RATTLE],
    y2: [f64; N_RATTLE],
    amp: f64,
    amp_mul: f64,
}

impl Rattle {
    fn new(p: &[f64], sr: f64) -> Self {
        let mut q = [0.0; 9];
        q.copy_from_slice(&p[..9]);
        Rattle {
            sr,
            p: q,
            seed: 987654321,
            next: 0.0,
            gap: sr / p[0],
            voice: 0,
            i: 0.0,
            c1: [0.0; N_RATTLE],
            c2: [0.0; N_RATTLE],
            b: [0.0; N_RATTLE],
            y1: [0.0; N_RATTLE],
            y2: [0.0; N_RATTLE],
            amp: 1.0,
            amp_mul: decay_mul(p[7], sr),
        }
    }
    #[inline]
    fn rnd(&mut self) -> f64 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        self.seed as f64 / 4294967296.0
    }
    #[inline]
    fn tick(&mut self) -> f64 {
        let mut hit = [false; N_RATTLE];
        while self.i >= self.next && self.gap >= 2.0 {
            let f = (self.p[3] * libm::exp2(self.p[4] * self.rnd())).min(0.45 * self.sr);
            let a = 1.0 - self.p[6] * self.rnd();
            let w = TAU * f / self.sr;
            let rad = decay_mul(self.p[5], self.sr);
            let v = self.voice;
            self.c1[v] = 2.0 * rad * cos(w);
            self.c2[v] = rad * rad;
            self.b[v] = a * sin(w);
            self.y1[v] = 0.0;
            self.y2[v] = 0.0;
            hit[v] = true;
            self.voice = (v + 1) % N_RATTLE;
            let j = 1.0 + self.p[2] * (self.rnd() - 0.5) * 2.0;
            self.next += self.gap * j;
            self.gap *= self.p[1];
        }
        let mut s = 0.0;
        for (k, &h) in hit.iter().enumerate() {
            let x = if h { 1.0 } else { 0.0 };
            let y = self.c1[k] * self.y1[k] - self.c2[k] * self.y2[k] + self.b[k] * x;
            self.y2[k] = self.y1[k];
            self.y1[k] = flush(y);
            s += y;
        }
        self.i += 1.0;
        let out = s * self.amp;
        decay(&mut self.amp, self.amp_mul);
        out
    }
}

// --------------------------------------------------------------------------- band filter
/// Two-pole band-pass with about unity gain at its centre.
#[derive(Clone, Copy, Default)]
struct Band {
    b0: f64,
    a1: f64,
    a2: f64,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl Band {
    fn new(f: f64, q: f64, sr: f64) -> Band {
        let w = TAU * f.min(0.45 * sr) / sr;
        let alpha = sin(w) / (2.0 * q);
        let a0 = 1.0 + alpha;
        Band {
            b0: alpha / a0,
            a1: -2.0 * cos(w) / a0,
            a2: (1.0 - alpha) / a0,
            ..Band::default()
        }
    }
    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        let y = flush(self.b0 * (x - self.x2) - self.a1 * self.y1 - self.a2 * self.y2);
        (self.x2, self.x1) = (self.x1, x);
        (self.y2, self.y1) = (self.y1, y);
        y
    }
    fn carry(&mut self, o: &Band) {
        (self.x1, self.x2, self.y1, self.y2) = (o.x1, o.x2, o.y1, o.y2);
    }
}

#[inline]
fn lcg(seed: &mut u32) -> f64 {
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    *seed as f64 / 4294967296.0
}

// --------------------------------------------------------------------------- shaker
const SHOT_MEAN: f64 = 0.7;
const SHOT_SQUARE: f64 = 0.879;
const SHOT_FLOOR: f64 = 0.02;

/// Beads in a shell, played down (forward) and up (return), rebuilt from recordings of real
/// shakers (`shaker_data`): each direction has its measured loudness curve, spectrum and graininess.
/// Beads collide at random and each collision rings for a few milliseconds; that gates white noise
/// into 24 bands. Jingles and bells add ringing partials struck by the same collisions. Params: kind,
/// tune (440 = as recorded), length, strokes, gap_ms, back, beads, grain, clump, bright, jingle,
/// vary, drive, start (1 = the first stroke is the return).
#[derive(Clone)]
struct Shaker {
    sr: f64,
    p: [f64; 14],
    hit: u64,
    seed: u32,
    n: usize,
    kind: usize,
    stroke: usize,
    /// (start, length) in samples and level of the stroke playing and the one before it.
    now: [f64; 3],
    last: [f64; 3],
    back: bool,
    last_back: bool,
    rate: f64,
    grain_mul: f64,
    shot: f64,
    shot_norm: f64,
    clump: f64,
    lp: [f64; 2],
    b0: [f32; SH_BANDS],
    a1: [f32; SH_BANDS],
    a2: [f32; SH_BANDS],
    z: [[f32; 4]; SH_BANDS],
    gain: [f32; SH_BANDS],
    target: [f32; SH_BANDS],
    jc1: [f32; SH_JINGLES],
    jc2: [f32; SH_JINGLES],
    jb: [f32; SH_JINGLES],
    jy1: [f32; SH_JINGLES],
    jy2: [f32; SH_JINGLES],
    tilt: f64,
}

/// A strike's own random number, -1..1, the same every time it is asked for.
fn draw(hit: u64, which: u64) -> f64 {
    let x = (hit ^ which.wrapping_mul(0x9E37_79B9_7F4A_7C15)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let x = (x ^ (x >> 31)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (x >> 32) as u32 as f64 / 2147483648.0 - 1.0
}

// bands and jingles are parallel arrays, so plain indices read best
#[allow(clippy::needless_range_loop)]
impl Shaker {
    fn new(p: &[f64], sr: f64, hit: u64) -> Self {
        let mut q = [0.0; 14];
        q.copy_from_slice(&p[..14]);
        let mut s = Shaker {
            sr,
            p: q,
            hit,
            seed: (hit as u32 ^ (hit >> 32) as u32) | 1,
            n: 0,
            kind: (rint(p[0]) as i64).clamp(0, SH_KINDS as i64 - 1) as usize,
            stroke: 0,
            now: [0.0, 1.0, 0.0],
            last: [0.0, 1.0, 0.0],
            back: false,
            last_back: false,
            rate: 0.0,
            grain_mul: 0.0,
            shot: 0.0,
            shot_norm: 1.0,
            clump: 0.0,
            lp: [0.0; 2],
            b0: [0.0; SH_BANDS],
            a1: [0.0; SH_BANDS],
            a2: [0.0; SH_BANDS],
            z: [[0.0; 4]; SH_BANDS],
            gain: [0.0; SH_BANDS],
            target: [0.0; SH_BANDS],
            jc1: [0.0; SH_JINGLES],
            jc2: [0.0; SH_JINGLES],
            jb: [0.0; SH_JINGLES],
            jy1: [0.0; SH_JINGLES],
            jy2: [0.0; SH_JINGLES],
            tilt: p[9] + 0.15 * p[11] * draw(hit, 1),
        };
        let tune = p[1] / 440.0 * (1.0 + 0.03 * p[11] * draw(hit, 2));
        for j in 0..SH_BANDS {
            let (lo, hi) = (SH_EDGES[j] as f64 * tune, SH_EDGES[j + 1] as f64 * tune);
            let fc = libm::sqrt(lo * hi);
            if fc > 0.42 * sr {
                continue;
            }
            let w = TAU * fc / sr;
            let al = sin(w) / (2.0 * 0.9 * fc / (hi - lo));
            s.b0[j] = (al / (1.0 + al)) as f32;
            s.a1[j] = (-2.0 * cos(w) / (1.0 + al)) as f32;
            s.a2[j] = ((1.0 - al) / (1.0 + al)) as f32;
        }
        s.begin(0);
        s.gain = s.target;
        // jingles: scaled so that the stream of collisions leaves them at a steady level
        let total: f64 = JINGLES[s.kind].iter().map(|m| (m[1] * m[1]) as f64).sum();
        for (k, m) in JINGLES[s.kind].iter().enumerate() {
            let [f, a, t] = m.map(|v| v as f64);
            let f = f * tune * (1.0 + 0.01 * p[11] * draw(hit, 100 + k as u64));
            if a <= 0.0 || f > 0.45 * sr {
                continue;
            }
            let w = TAU * f / sr;
            let r = decay_mul(t, sr);
            let ringing = s.rate * SHOT_SQUARE * (t / 6.9) / 4.0;
            s.jc1[k] = (2.0 * r * cos(w)) as f32;
            s.jc2[k] = (r * r) as f32;
            s.jb[k] = (0.09 * p[10] * a / libm::sqrt(total * (ringing + 1.0)) * sin(w)) as f32;
        }
        s
    }
    /// Start stroke `i`: even ones go down (forward), odd ones come back.
    fn begin(&mut self, i: usize) {
        let vary = self.p[11];
        let back = (i + rint(self.p[13]) as usize) % 2 == 1;
        let data: &Stroke = &STROKES[self.kind][back as usize];
        let id = i as u64 * 8 + 10;
        let gap = self.p[4] * 1e-3 * self.sr;
        let start = if i == 0 {
            0.0
        } else {
            i as f64 * gap * (1.0 + 0.05 * vary * draw(self.hit, id))
        };
        let length = data.seconds as f64
            * self.p[2]
            * (1.0 + 0.18 * vary * draw(self.hit, id + 1))
            * self.sr;
        let level =
            (1.0 + 0.3 * vary * draw(self.hit, id + 2)) * if back { self.p[5] } else { 1.0 };
        (self.last, self.last_back) = (self.now, self.back);
        self.now = [start, length.max(1.0), level];
        self.back = back;
        self.stroke = i;
        self.rate = data.rate as f64 * self.p[6] * (1.0 + 0.3 * vary * draw(self.hit, id + 3));
        let grain = data.grain_ms as f64 * self.p[7];
        let k = exp(-1.0 / (grain * 1e-3 * self.sr));
        self.grain_mul = k;
        let per = (self.rate / self.sr).min(1.0);
        let mean = per * SHOT_MEAN / (1.0 - k) + SHOT_FLOOR;
        self.shot_norm = 1.0 / libm::sqrt(per * SHOT_SQUARE / (1.0 - k * k) + mean * mean);
        self.clump = data.clump as f64 * self.p[8];
        // the fit was made at 48 kHz: white noise is spread over a different width at other rates
        let rate = libm::sqrt(self.sr / 48000.0);
        for j in 0..SH_BANDS {
            let fc = SH_EDGES[j] as f64;
            let g = rate
                * libm::pow(fc / 6000.0, 0.7 * self.tilt)
                * (1.0 + 0.25 * vary * draw(self.hit, id * 64 + j as u64));
            self.target[j] = (data.bands[j] as f64 * g) as f32;
        }
    }
    /// The measured loudness curve at this sample for a stroke of (start, length, level).
    #[inline]
    fn curve(&self, stroke: [f64; 3], back: bool) -> f64 {
        let u = (self.n as f64 - stroke[0]) / stroke[1];
        if !(0.0..1.0).contains(&u) {
            return 0.0;
        }
        let env = &STROKES[self.kind][back as usize].env;
        let x = u * (SH_POINTS - 1) as f64;
        let i = x as usize;
        let a = env[i] as f64;
        let b = env[(i + 1).min(SH_POINTS - 1)] as f64;
        stroke[2] * (a + (b - a) * (x - i as f64))
    }
    #[inline]
    fn tick(&mut self) -> f64 {
        let strokes = (rint(self.p[3]) as usize).max(1);
        if self.stroke + 1 < strokes
            && self.n as f64 >= (self.stroke + 1) as f64 * self.p[4] * 1e-3 * self.sr
        {
            self.begin(self.stroke + 1);
        }
        let level = self
            .curve(self.now, self.back)
            .max(self.curve(self.last, self.last_back));
        let white = xor_noise(&mut self.seed);
        let chance = xor_noise(&mut self.seed).abs() as f64;
        let mut struck = 0.0;
        if level > 0.0 && chance < self.rate / self.sr {
            let r = xor_noise(&mut self.seed).abs() as f64;
            let a = 0.15 + 2.2 * r * r * r;
            self.shot += a;
            struck = a * level * if white < 0.0 { -1.0 } else { 1.0 };
        }
        // the beads bunch: a slow random swell, about 60 times a second
        let k = (TAU * 60.0 / self.sr).min(0.5);
        let drift = xor_noise(&mut self.seed) as f64;
        self.lp[0] += k * (drift - self.lp[0]);
        self.lp[1] += k * (self.lp[0] - self.lp[1]);
        let bunch = (1.0 + self.clump * self.lp[1] / libm::sqrt(k / 12.0)).max(0.0);
        let x = ((self.shot + SHOT_FLOOR) * self.shot_norm * bunch * level) as f32 * white;
        self.shot = flush(self.shot * self.grain_mul);
        let mut y = 0.0f32;
        for j in 0..SH_BANDS {
            self.gain[j] += 0.004 * (self.target[j] - self.gain[j]);
            let z = &mut self.z[j];
            let (b, a1, a2) = (self.b0[j], self.a1[j], self.a2[j]);
            let u = b * x + z[0];
            z[0] = z[1] - a1 * u;
            z[1] = -b * x - a2 * u;
            let v = b * u + z[2];
            z[2] = z[3] - a1 * v;
            z[3] = -b * u - a2 * v;
            // let silent filters settle to zero
            if v.abs() < 1e-6 && z[0].abs() < 1e-6 && x == 0.0 {
                *z = [0.0; 4];
            }
            y += v * self.gain[j];
        }
        for k in 0..SH_JINGLES {
            let mut v =
                self.jc1[k] * self.jy1[k] - self.jc2[k] * self.jy2[k] + self.jb[k] * struck as f32;
            if v.abs() < 1e-9 && self.jy1[k].abs() < 1e-9 {
                v = 0.0;
            }
            self.jy2[k] = self.jy1[k];
            self.jy1[k] = v;
            y += v;
        }
        self.n += 1;
        y as f64
    }
    fn carry(&mut self, o: &Shaker) {
        (self.seed, self.n, self.shot, self.lp) = (o.seed, o.n, o.shot, o.lp);
        (self.z, self.jy1, self.jy2) = (o.z, o.jy1, o.jy2);
        for i in 1..=o.stroke {
            self.begin(i);
        }
        self.gain = o.gain;
    }
}

// --------------------------------------------------------------------------- cymbal
const CYM_BLOCK: usize = 16;

/// A real cymbal as overhead microphones hear it: noise in 20 bands, each with its own fast and slow
/// decay, and the strongest partials, all measured from recordings (`cymbal_data`). Every strike is a
/// little different: `vary` moves levels, decays, partial pitches and the grain of the noise.
/// Params: kind, tune (440 = as recorded), decay, damp, bright, ring, wash, sizzle, shimmer, stick,
/// bloom, vary, drive.
#[derive(Clone)]
struct Cymbal {
    sr: f64,
    p: [f64; 13],
    hit: u64,
    seed: u32,
    n: usize,
    b0: [f32; N_BANDS],
    a1: [f32; N_BANDS],
    a2: [f32; N_BANDS],
    z: [[f32; 4]; N_BANDS],
    fast: [f32; N_BANDS],
    fast_mul: [f32; N_BANDS],
    slow: [f32; N_BANDS],
    slow_mul: [f32; N_BANDS],
    bloom: [f32; N_BANDS],
    bloom_mul: [f32; N_BANDS],
    crack: [f32; N_BANDS],
    crack_mul: f32,
    gain: [f32; N_BANDS],
    /// Each band's loudness, worked out once per block (the `_mul`s are per block too).
    env: [f32; N_BANDS],
    drift: [f32; N_BANDS],
    c1: [f32; N_CYM_MODES],
    c2: [f32; N_CYM_MODES],
    y1: [f32; N_CYM_MODES],
    y2: [f32; N_CYM_MODES],
    rivet: f32,
    stick: f32,
}

/// Uniform -1..1 from a xorshift state (never zero).
#[inline]
fn xor_noise(s: &mut u32) -> f32 {
    *s ^= *s << 13;
    *s ^= *s >> 17;
    *s ^= *s << 5;
    (*s as i32) as f32 * (1.0 / 2147483648.0)
}

// the bands and partials are parallel arrays, so plain indices read best
#[allow(clippy::needless_range_loop)]
impl Cymbal {
    fn new(p: &[f64], sr: f64, hit: u64) -> Self {
        let mut q = [0.0; 13];
        q.copy_from_slice(&p[..13]);
        let kind = (rint(p[0]) as i64).clamp(0, N_KINDS as i64 - 1) as usize;
        let (tune, decay, damp, bright) = (p[1] / 440.0, p[2], p[3], p[4]);
        let vary = p[11];
        let mut c = Cymbal {
            sr,
            p: q,
            hit,
            seed: (hit as u32 ^ (hit >> 32) as u32) | 1,
            n: 0,
            b0: [0.0; N_BANDS],
            a1: [0.0; N_BANDS],
            a2: [0.0; N_BANDS],
            z: [[0.0; 4]; N_BANDS],
            fast: [0.0; N_BANDS],
            fast_mul: [0.0; N_BANDS],
            slow: [0.0; N_BANDS],
            slow_mul: [0.0; N_BANDS],
            bloom: [0.0; N_BANDS],
            bloom_mul: [0.0; N_BANDS],
            crack: [0.0; N_BANDS],
            crack_mul: decay_mul(HIT_T60 as f64, sr / CYM_BLOCK as f64) as f32,
            gain: [1.0; N_BANDS],
            env: [0.0; N_BANDS],
            drift: [0.0; N_BANDS],
            c1: [0.0; N_CYM_MODES],
            c2: [0.0; N_CYM_MODES],
            y1: [0.0; N_CYM_MODES],
            y2: [0.0; N_CYM_MODES],
            rivet: 0.0,
            stick: 1.0,
        };
        // one draw per strike for everything that should differ between two hits
        let mut s = c.seed.wrapping_mul(2654435761) | 1;
        for _ in 0..4 {
            xor_noise(&mut s);
        }
        let mut wobble = move |amount: f64| 1.0 + vary * amount * xor_noise(&mut s) as f64;
        let level = wobble(0.2);
        let tilt = bright + (wobble(0.25) - 1.0);
        let length = wobble(0.2);
        // the fit was made at 48 kHz: white noise is spread over a different width at other rates
        let rate = libm::sqrt(sr / 48000.0);
        // high bands die sooner as `damp` rises
        let life = |f: f64| decay * length * libm::pow(f / 2000.0, -0.6 * damp).min(1.5);
        for j in 0..N_BANDS {
            let (lo, hi) = (EDGES[j] as f64 * tune, EDGES[j + 1] as f64 * tune);
            let fc = libm::sqrt(lo * hi);
            if fc > 0.42 * sr {
                continue;
            }
            let w = TAU * fc / sr;
            let al = sin(w) / (2.0 * 0.9 * fc / (hi - lo));
            c.b0[j] = (al / (1.0 + al)) as f32;
            c.a1[j] = (-2.0 * cos(w) / (1.0 + al)) as f32;
            c.a2[j] = ((1.0 - al) / (1.0 + al)) as f32;
            let [a, ta, b, tb, bloom, crack] = BANDS[kind][j].map(|v| v as f64);
            let g = level * rate * p[6] * libm::pow(fc / 3000.0, 0.7 * tilt) * wobble(0.3);
            c.fast[j] = (a * g) as f32;
            c.crack[j] = (crack * g * wobble(0.3)) as f32;
            let blocks = sr / CYM_BLOCK as f64;
            c.fast_mul[j] = decay_mul((ta * life(fc) * wobble(0.15)).max(0.004), blocks) as f32;
            c.slow[j] = (b * g) as f32;
            c.slow_mul[j] = decay_mul((tb * life(fc) * wobble(0.15)).max(0.004), blocks) as f32;
            let swell = bloom * p[10] + 0.02 * (p[10] - 1.0).max(0.0);
            c.bloom[j] = if swell > 1e-4 { 1.0 } else { 0.0 };
            c.bloom_mul[j] = exp(-1.0 / (swell.max(1e-4) * wobble(0.4) * blocks)) as f32;
        }
        for k in 0..N_CYM_MODES {
            let [f, a, t] = MODES[kind][k].map(|v| v as f64);
            let f = f * tune * wobble(0.012);
            let amp = a * level * p[5] * libm::pow(f / 3000.0, 0.5 * tilt) * wobble(0.6);
            if a <= 0.0 || f > 0.45 * sr {
                continue;
            }
            let w = TAU * f / sr;
            let r = decay_mul((t * life(f)).max(0.004), sr);
            // where in its swing the partial starts differs from hit to hit
            let phase = (wobble(1.0) - 1.0) * core::f64::consts::PI;
            c.c1[k] = (2.0 * r * cos(w)) as f32;
            c.c2[k] = (r * r) as f32;
            c.y1[k] = (amp * sin(phase - w) / r) as f32;
            c.y2[k] = (amp * sin(phase - 2.0 * w) / (r * r)) as f32;
        }
        c
    }
    /// A harder strike is brighter, a softer one duller.
    fn strike(&mut self, velocity: f64) {
        for j in 0..N_BANDS {
            let g = libm::pow(EDGES[j] as f64 / 3000.0, 0.5 * (velocity - 0.8)) as f32;
            self.fast[j] *= g;
            self.slow[j] *= g;
            self.crack[j] *= g;
        }
    }
    #[inline]
    fn tick(&mut self) -> f64 {
        let white = xor_noise(&mut self.seed);
        if self.n.is_multiple_of(CYM_BLOCK) {
            // shimmer: every band drifts on its own; rivets lift the top while they chatter
            let (shimmer, sizzle) = (self.p[8] as f32, self.p[7] as f32);
            for j in 0..N_BANDS {
                self.drift[j] += 0.12 * (xor_noise(&mut self.seed) - self.drift[j]);
                let mut g = (1.0 + 3.0 * shimmer * self.drift[j]).max(0.1);
                if EDGES[j] > 3500.0 {
                    g *= 1.0 + 2.5 * sizzle * self.rivet;
                }
                self.gain[j] = g;
                // the parts are independent noise, so their powers add
                let (f, s, h) = (self.fast[j], self.slow[j], self.crack[j]);
                let body = (f * f + s * s) * (1.0 - self.bloom[j]) * (1.0 - self.bloom[j]);
                self.env[j] = libm::sqrtf(body + h * h) * g;
                self.fast[j] *= self.fast_mul[j];
                self.slow[j] *= self.slow_mul[j];
                self.bloom[j] *= self.bloom_mul[j];
                self.crack[j] *= self.crack_mul;
                // 80 dB down is silence
                if f + s + h < 2e-5 {
                    self.env[j] = 0.0;
                }
            }
        }
        if xor_noise(&mut self.seed).abs() < (500.0 / self.sr) as f32 {
            self.rivet = (self.rivet + 0.5 + 0.5 * xor_noise(&mut self.seed)).min(1.5);
        }
        self.rivet *= 0.99;
        let mut y = 0.0f32;
        for j in 0..N_BANDS {
            let env = self.env[j];
            if env == 0.0 {
                continue;
            }
            // two identical band-passes in a row
            let z = &mut self.z[j];
            let (b, a1, a2) = (self.b0[j], self.a1[j], self.a2[j]);
            let u = b * white + z[0];
            z[0] = z[1] - a1 * u;
            z[1] = -b * white - a2 * u;
            let v = b * u + z[2];
            z[2] = z[3] - a1 * v;
            z[3] = -b * u - a2 * v;
            y += v * env;
        }
        for k in 0..N_CYM_MODES {
            if self.y1[k] == 0.0 && self.y2[k] == 0.0 {
                continue;
            }
            let mut v = self.c1[k] * self.y1[k] - self.c2[k] * self.y2[k];
            if v.abs() < 1e-6 && self.y1[k].abs() < 1e-6 {
                (v, self.y1[k]) = (0.0, 0.0);
            }
            self.y2[k] = self.y1[k];
            self.y1[k] = v;
            y += v;
        }
        y += self.p[9] as f32 * self.stick * 0.4 * white;
        self.stick *= 0.985;
        if self.stick < 1e-6 {
            self.stick = 0.0;
        }
        self.n += 1;
        y as f64
    }
    fn carry(&mut self, o: &Cymbal) {
        (self.seed, self.n, self.z, self.drift) = (o.seed, o.n, o.z, o.drift);
        self.gain = o.gain;
        (self.y1, self.y2, self.rivet, self.stick) = (o.y1, o.y2, o.rivet, o.stick);
        // envelopes stay where they are in their decay
        for j in 0..N_BANDS {
            self.fast[j] = o.fast[j];
            self.slow[j] = o.slow[j];
            self.bloom[j] = o.bloom[j];
            self.crack[j] = o.crack[j];
            self.env[j] = o.env[j];
        }
    }
}

// --------------------------------------------------------------------------- pot
const N_POT: usize = 60;
const N_BELL: usize = 5;

/// Struck pots and lids, in three layers: many inharmonic plate modes (the ring), filtered noise that blooms and
/// darkens as it dies (the wash), and a few strong bell partials (the ping). Shimmer moves the wash
/// about, sizzle adds rivets chattering on it, stick is the tip of the stick. Params: f_lo, span,
/// chaos, t60, damp, ring, wash, wash_hp, wash_t60, bloom_ms, bell, bell_f, bell_t60, shimmer,
/// sizzle, stick, drive.
#[derive(Clone)]
struct Pot {
    sr: f64,
    p: [f64; 16],
    seed: u32,
    n: usize,
    c1: [f64; N_POT + N_BELL],
    c2: [f64; N_POT + N_BELL],
    b: [f64; N_POT + N_BELL],
    y1: [f64; N_POT + N_BELL],
    y2: [f64; N_POT + N_BELL],
    ring_norm: f64,
    peaks: [Band; 3],
    hp: [f64; 2],
    lp: f64,
    wash: f64,
    wash_mul: f64,
    bloom: f64,
    bloom_mul: f64,
    stick: f64,
    stick_mul: f64,
    drift: [f64; 2],
    rivet: f64,
}

impl Pot {
    fn new(p: &[f64], sr: f64) -> Self {
        let mut q = [0.0; 16];
        q.copy_from_slice(&p[..16]);
        let mut c = Pot {
            sr,
            p: q,
            seed: 1357911,
            n: 0,
            c1: [0.0; N_POT + N_BELL],
            c2: [0.0; N_POT + N_BELL],
            b: [0.0; N_POT + N_BELL],
            y1: [0.0; N_POT + N_BELL],
            y2: [0.0; N_POT + N_BELL],
            ring_norm: 0.0,
            peaks: [
                Band::new(p[7] * 1.35, 1.2, sr),
                Band::new(p[7] * 2.1, 2.0, sr),
                Band::new(p[7] * 3.3, 2.5, sr),
            ],
            hp: [0.0; 2],
            lp: 0.0,
            wash: 1.0,
            wash_mul: decay_mul(p[8], sr),
            bloom: 1.0,
            bloom_mul: exp(-1.0 / (p[9].max(0.1) * 1e-3 * sr)),
            stick: 1.0,
            stick_mul: exp(-1.0 / (0.0025 * sr)),
            drift: [0.0; 2],
            rivet: 0.0,
        };
        let mut s: u32 = 8642097;
        let top = (p[0] * libm::exp2(p[1])).min(0.42 * sr);
        let mut energy = 0.0;
        for k in 0..N_POT {
            let ja = lcg(&mut s);
            let gb = lcg(&mut s);
            let pos = ((k as f64 + (ja - 0.5) * p[2] * 6.0) / (N_POT - 1) as f64).clamp(0.0, 1.0);
            // part logarithmic, part linear: modes crowd together towards the top, as on a plate
            let f = 0.5 * p[0] * libm::exp2(libm::log2(top / p[0]) * pos)
                + 0.5 * (p[0] + (top - p[0]) * pos);
            let t60 = (p[3] * libm::pow(p[0] / f, p[4]) * (0.6 + 0.8 * ja)).max(0.004);
            let g = 0.2 + 0.8 * gb * gb;
            let w = TAU * f / sr;
            let rad = decay_mul(t60, sr);
            c.c1[k] = 2.0 * rad * cos(w);
            c.c2[k] = rad * rad;
            c.b[k] = g * sin(w);
            energy += g * g;
        }
        c.ring_norm = 2.2 / libm::sqrt(energy);
        const BELL: [(f64, f64, f64); N_BELL] = [
            (1.0, 1.0, 1.0),
            (1.483, 0.8, 0.8),
            (1.997, 0.6, 0.65),
            (2.74, 0.5, 0.5),
            (3.76, 0.35, 0.4),
        ];
        for (i, (ratio, g, life)) in BELL.into_iter().enumerate() {
            let k = N_POT + i;
            let w = TAU * (p[11] * ratio).min(0.45 * sr) / sr;
            let rad = decay_mul(p[12] * life, sr);
            c.c1[k] = 2.0 * rad * cos(w);
            c.c2[k] = rad * rad;
            c.b[k] = g * sin(w);
        }
        c
    }
    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        let (mut ring, mut bell) = (0.0, 0.0);
        for k in 0..N_POT + N_BELL {
            let y = self.c1[k] * self.y1[k] - self.c2[k] * self.y2[k] + self.b[k] * x;
            self.y2[k] = self.y1[k];
            self.y1[k] = flush(y);
            if k < N_POT {
                ring += y;
            } else {
                bell += y;
            }
        }
        let white = 2.0 * lcg(&mut self.seed) - 1.0;
        let g = 1.0 - exp(-TAU * self.p[7] / self.sr);
        let mut n = white;
        for s in &mut self.hp {
            *s += g * (n - *s);
            n -= *s;
        }
        let mut wash = 0.45 * n;
        for b in &mut self.peaks {
            wash += 0.9 * b.tick(n);
        }
        // the top dies first: a low-pass that closes as the wash fades
        let cut = (3000.0 + 16000.0 * libm::sqrt(self.wash)).min(0.45 * self.sr);
        self.lp += (1.0 - exp(-TAU * cut / self.sr)) * (wash - self.lp);
        // shimmer: slow random swelling, about 30 times a second
        let white2 = 2.0 * lcg(&mut self.seed) - 1.0;
        let k = TAU * 30.0 / self.sr;
        self.drift[0] += k * (white2 - self.drift[0]);
        self.drift[1] += k * (self.drift[0] - self.drift[1]);
        let shim = (1.0 + self.p[13] * 25.0 * self.drift[1]).max(0.0);
        // rivets: random ticks that keep chattering while the cymbal moves
        if lcg(&mut self.seed) < 900.0 / self.sr {
            self.rivet += lcg(&mut self.seed);
        }
        let sizzle = self.p[14] * self.rivet * n * 0.45;
        self.rivet *= 0.992;
        let env = self.wash * (1.0 - 0.85 * self.bloom);
        let mut y = self.ring_norm * self.p[5] * ring
            + self.p[6] * env * shim * self.lp * 0.75
            + self.p[10] * 0.45 * bell
            + sizzle * libm::sqrt(self.wash);
        y += self.p[15] * self.stick * n * 1.5;
        self.wash = flush(self.wash * self.wash_mul);
        self.bloom = flush(self.bloom * self.bloom_mul);
        self.stick = flush(self.stick * self.stick_mul);
        self.n += 1;
        y
    }
    fn carry(&mut self, o: &Pot) {
        (self.seed, self.n, self.y1, self.y2) = (o.seed, o.n, o.y1, o.y2);
        (self.hp, self.lp, self.drift, self.rivet) = (o.hp, o.lp, o.drift, o.rivet);
        (self.wash, self.bloom, self.stick) = (o.wash, o.bloom, o.stick);
        for k in 0..3 {
            self.peaks[k].carry(&o.peaks[k]);
        }
    }
}

// -------------------------------------------------------------------------- retune
// `n.carry(old)`: `n` was just built from new parameters; take over the running state of `old`
// (phases, envelopes, filter memory) so the sound carries on without a restart.

/// A decaying level that started at `old0`, moved to a source that starts at `new0`.
fn rescale(level: f64, old0: f64, new0: f64) -> f64 {
    if old0 != 0.0 {
        level * (new0 / old0)
    } else {
        0.0
    }
}

impl Tine {
    fn carry(&mut self, o: &Tine) {
        self.drop_env = o.drop_env;
        self.amp = o.amp;
        self.punch = rescale(o.punch, o.punch0, self.punch0);
        self.bell = rescale(o.bell, o.bell0, self.bell0);
        self.phase = o.phase;
        self.bar = o.bar;
        self.over = o.over;
        self.flux = o.flux;
    }
}
impl Osc {
    fn carry(&mut self, o: &Osc) {
        (self.phase, self.env, self.amp) = (o.phase, o.env, o.amp);
    }
}
impl Duffing {
    fn carry(&mut self, o: &Duffing) {
        (self.x, self.v) = (o.x, o.v);
    }
}
impl Dispersion {
    fn carry(&mut self, o: &Dispersion) {
        self.chain.z = o.chain.z;
        (self.n, self.env, self.tail_env) = (o.n, o.env, o.tail_env);
        self.tail_off = o.tail_off + TAU * (o.tail_f - self.tail_f) * o.n as f64 / o.sr;
    }
}
impl Cycle {
    fn carry(&mut self, o: &Cycle) {
        // same cycle, same place within it
        let phi = (o.n - o.bounds[o.ci]) / o.period[o.ci];
        self.ci = o.ci;
        self.n = if self.period[o.ci] == o.period[o.ci] && self.bounds[o.ci] == o.bounds[o.ci] {
            o.n
        } else {
            self.bounds[o.ci] + phi * self.period[o.ci]
        };
        self.amp = o.amp;
    }
}
impl Modal {
    fn carry(&mut self, o: &Modal) {
        (self.genv, self.phase, self.amp) = (o.genv, o.phase, o.amp);
    }
}
impl Reson {
    fn carry(&mut self, o: &Reson) {
        (self.y1, self.y2) = (o.y1, o.y2);
    }
}
impl Fm {
    fn carry(&mut self, o: &Fm) {
        (self.pc, self.pm, self.m, self.env, self.amp) = (o.pc, o.pm, o.m, o.env, o.amp);
        self.idx = rescale(o.idx, o.idx0, self.idx0);
    }
}
impl Fm4 {
    fn carry(&mut self, o: &Fm4) {
        (self.env, self.phase, self.amp, self.s4) = (o.env, o.phase, o.amp, o.s4);
    }
}
impl Metal {
    fn carry(&mut self, o: &Metal) {
        (self.env, self.amp, self.phase, self.s) = (o.env, o.amp, o.phase, o.s);
    }
}
impl Hat {
    fn carry(&mut self, o: &Hat) {
        (self.y1, self.y2) = (o.y1, o.y2);
        (self.rem, self.snap_env) = (o.rem, o.snap_env);
    }
}
impl Rattle {
    fn carry(&mut self, o: &Rattle) {
        (self.seed, self.next, self.voice, self.i) = (o.seed, o.next, o.voice, o.i);
        self.gap = if self.p[0] == o.p[0] {
            o.gap
        } else {
            o.gap * (o.p[0] / self.p[0])
        };
        (self.c1, self.c2, self.b) = (o.c1, o.c2, o.b);
        (self.y1, self.y2, self.amp) = (o.y1, o.y2, o.amp);
    }
}

impl Organ {
    fn carry(&mut self, o: &Organ) {
        self.phase = o.phase;
        self.perc = rescale(o.perc, o.perc0, self.perc0);
    }
}

// ----------------------------------------------------------------------------- hit
#[derive(Clone)]
// no_std without alloc: variants live inline in static voice storage, so boxing is not an option.
#[allow(clippy::large_enum_variant)]
enum Src {
    Osc(Osc),
    Duffing(Duffing),
    Dispersion(Dispersion),
    Cycle(Cycle),
    Modal(Modal),
    Reson(Reson),
    Fm(Fm),
    Fm4(Fm4),
    Metal(Metal),
    Hat(Hat),
    Rattle(Rattle),
    Tine(Tine),
    Organ(Organ),
    Shaker(Shaker),
    Cymbal(Cymbal),
    Pot(Pot),
}

/// One struck sound: a source, an optional noise click, and the output drive.
#[derive(Clone)]
pub struct Hit {
    src: Src,
    click: Click,
    drive: f64,
    pub age: usize,
}

impl Hit {
    /// `p` holds `method.n_params()` physical values. `seed` fixes the click noise.
    pub fn new(method: Method, p: &[f64], sr: f64, seed: u64) -> Hit {
        Self::with_norm(method, p, sr, seed, None)
    }

    /// Peak-normalisation gain for a source (1.0 for methods that need none). It renders about
    /// 0.4 s of audio, so it must not run on the audio thread: compute it once per patch edit on
    /// a non-real-time thread and pass it to [`Hit::with_norm`].
    pub fn norm(method: Method, p: &[f64], sr: f64) -> f64 {
        assert!(p.len() >= method.n_params());
        match method {
            Method::Duffing => Duffing::norm(p, sr),
            Method::Dispersion => Dispersion::norm(p, sr),
            Method::Modal => Modal::norm(p, sr),
            Method::Osc
            | Method::Cycle
            | Method::Reson
            | Method::Fm
            | Method::Fm4
            | Method::Metal
            | Method::Hat
            | Method::Rattle
            | Method::Tine
            | Method::Organ
            | Method::Shaker
            | Method::Cymbal
            | Method::Pot => 1.0,
        }
    }

    /// Like [`Hit::new`] with a precomputed `norm` (from [`Hit::norm`]); `None` probes now.
    pub fn with_norm(method: Method, p: &[f64], sr: f64, seed: u64, norm: Option<f64>) -> Hit {
        assert!(p.len() >= method.n_params());
        let (src, click, drive) = match method {
            Method::Osc => (
                Src::Osc(Osc::new(p, sr)),
                Click::new(p[4], p[6], p[5], sr, seed),
                p[7],
            ),
            Method::Duffing => (
                Src::Duffing(Duffing::new(p, sr, norm)),
                Click::new(p[3], p[5], p[4], sr, seed),
                p[6],
            ),
            Method::Dispersion => (
                Src::Dispersion(Dispersion::new(p, sr, norm)),
                Click::off(),
                p[8],
            ),
            Method::Cycle => (
                Src::Cycle(Cycle::new(p, sr)),
                Click::new(p[6], p[7], 3000.0, sr, seed),
                p[8],
            ),
            Method::Modal => (
                Src::Modal(Modal::new(p, sr, norm)),
                Click::new(p[3], p[4], 3000.0, sr, seed),
                1.0 + 1e-6,
            ),
            // drive 0 = pass-through: a resonator's level follows its excitation
            Method::Reson => (Src::Reson(Reson::new(p, sr)), Click::off(), 0.0),
            Method::Fm => (
                Src::Fm(Fm::new(p, sr)),
                Click::new(p[8], p[9], 3000.0, sr, seed),
                p[10],
            ),
            Method::Fm4 => (
                Src::Fm4(Fm4::new(p, sr)),
                Click::new(p[15], p[16], 3000.0, sr, seed),
                p[17],
            ),
            Method::Metal => (
                Src::Metal(Metal::new(p, sr)),
                Click::new(p[7], p[8], 3000.0, sr, seed),
                p[9],
            ),
            // the plate is driven by the contact force; its own hiss comes from the click
            Method::Hat => (
                Src::Hat(Hat::new(p, sr)),
                Click::new(p[8], p[9], 7000.0, sr, seed),
                p[10],
            ),
            Method::Rattle => (Src::Rattle(Rattle::new(p, sr)), Click::off(), p[8]),
            Method::Organ => (
                Src::Organ(Organ::new(p, sr)),
                Click::new(p[13], p[14], 1500.0, sr, seed),
                p[15],
            ),
            Method::Shaker => (Src::Shaker(Shaker::new(p, sr, seed)), Click::off(), p[12]),
            Method::Cymbal => (Src::Cymbal(Cymbal::new(p, sr, seed)), Click::off(), p[12]),
            Method::Pot => (Src::Pot(Pot::new(p, sr)), Click::off(), p[16]),
            Method::Tine => (
                Src::Tine(Tine::new(p, sr)),
                Click::new(p[13], p[14], 2000.0, sr, seed),
                p[15],
            ),
        };
        Hit {
            src,
            click,
            drive,
            age: 0,
        }
    }

    pub fn is_tine(&self) -> bool {
        matches!(self.src, Src::Tine(_))
    }

    /// New parameter values for a sounding hit: the source carries on from where it is. The noise
    /// click has already fired and the peak normalisation stays as at the strike. `velocity` and
    /// `drive_scale` are those given to [`Hit::set_velocity`] and [`Hit::scale_drive`].
    pub fn retune(&mut self, p: &[f64], velocity: f64, drive_scale: f64) {
        macro_rules! swap {
            ($old:ident, $new:expr) => {{
                let mut n = $new;
                n.carry($old);
                *$old = n;
            }};
        }
        let drive_at = match &mut self.src {
            Src::Osc(s) => {
                swap!(s, Osc::new(p, s.sr));
                Some(7)
            }
            Src::Duffing(s) => {
                let sr = 1.0 / (s.dt * Duffing::OS as f64);
                swap!(s, Duffing::new(p, sr, Some(s.gain)));
                Some(6)
            }
            Src::Dispersion(s) => {
                swap!(s, Dispersion::new(p, s.sr, Some(s.gain)));
                Some(8)
            }
            Src::Cycle(s) => {
                swap!(s, Cycle::new(p, s.sr));
                Some(8)
            }
            Src::Modal(s) => {
                swap!(s, Modal::new(p, s.sr, Some(s.norm)));
                None
            }
            Src::Reson(s) => {
                swap!(s, Reson::new(p, s.sr));
                None
            }
            Src::Fm(s) => {
                swap!(s, Fm::new(p, s.sr));
                Some(10)
            }
            Src::Fm4(s) => {
                swap!(s, Fm4::new(p, s.sr));
                Some(17)
            }
            Src::Metal(s) => {
                swap!(s, Metal::new(p, s.sr));
                Some(9)
            }
            Src::Hat(s) => {
                swap!(s, Hat::new(p, s.sr));
                Some(10)
            }
            Src::Rattle(s) => {
                swap!(s, Rattle::new(p, s.sr));
                Some(8)
            }
            Src::Shaker(s) => {
                swap!(s, Shaker::new(p, s.sr, s.hit));
                Some(12)
            }
            Src::Cymbal(s) => {
                swap!(s, Cymbal::new(p, s.sr, s.hit));
                Some(12)
            }
            Src::Pot(s) => {
                swap!(s, Pot::new(p, s.sr));
                Some(16)
            }
            Src::Organ(s) => {
                swap!(s, Organ::new(p, s.sr));
                Some(15)
            }
            Src::Tine(s) => {
                swap!(s, {
                    let mut t = Tine::new(p, s.sr);
                    t.set_velocity(velocity);
                    t
                });
                Some(15)
            }
        };
        if let Some(k) = drive_at {
            self.drive = p[k];
            self.scale_drive(drive_scale);
        }
    }

    /// How hard the key was struck (0..1). Only the tine uses it: a harder strike swings further past
    /// the pickup and rings more bell, so the tone changes and not just the level.
    pub fn set_velocity(&mut self, velocity: f64) {
        match &mut self.src {
            Src::Tine(t) => t.set_velocity(velocity),
            Src::Cymbal(c) => c.strike(velocity),
            _ => {}
        }
    }

    /// Beater coupling: a harder or faster strike overdrives the source more (a softer one less).
    pub fn scale_drive(&mut self, s: f64) {
        if self.drive > 0.0 {
            self.drive = (self.drive * s).clamp(0.3, 12.0);
        }
    }

    #[inline]
    pub fn tick(&mut self) -> f64 {
        self.tick_with(0.0)
    }

    /// Like [`Hit::tick`], with the strike's contact force `exc` (used by resonator sources).
    #[inline]
    pub fn tick_with(&mut self, exc: f64) -> f64 {
        let y = match &mut self.src {
            Src::Osc(s) => s.tick(),
            Src::Duffing(s) => s.tick(),
            Src::Dispersion(s) => s.tick(),
            Src::Cycle(s) => s.tick(),
            Src::Modal(s) => s.tick(),
            Src::Reson(s) => s.tick(exc),
            Src::Fm(s) => s.tick(),
            Src::Fm4(s) => s.tick(),
            Src::Metal(s) => s.tick(),
            Src::Hat(s) => s.tick(exc),
            Src::Rattle(s) => s.tick(),
            Src::Tine(s) => s.tick(),
            Src::Organ(s) => s.tick(),
            Src::Shaker(s) => s.tick(),
            Src::Cymbal(s) => s.tick(),
            Src::Pot(s) => s.tick(exc),
        };
        self.age += 1;
        let y = y + self.click.tick();
        if self.drive > 0.0 {
            soft_drive(y, self.drive)
        } else {
            y
        }
    }
}

#[cfg(test)]
mod retune_tests {
    use super::*;

    /// Plausible values for each method, in `METHODS` order.
    fn params(m: Method) -> std::vec::Vec<f64> {
        let v: &[f64] = match m {
            Method::Osc => &[50.0, 4.0, 15.0, 0.4, 0.2, 3000.0, 6.0, 2.0],
            Method::Duffing => &[60.0, 0.05, 10.0, 0.0, 3000.0, 6.0, 2.0],
            Method::Dispersion => &[0.5, 80.0, -0.9, -0.6, 0.4, 60.0, 0.4, 0.5, 2.0],
            Method::Cycle => &[200.0, 50.0, 5.0, 0.5, 0.5, 8.0, 0.0, 5.0, 2.0],
            Method::Modal => &[
                80.0, 0.1, 50.0, 0.0, 5.0, 1.6, 2.1, 2.3, 2.7, 3.0, 0.6, 0.4, 0.3, 0.2, 0.2, 0.1,
                1.0, 0.6, 0.4, 0.3, 0.2, 0.1,
            ],
            Method::Reson => &[
                150.0, 2.0, 3.1, 4.7, 6.3, 7.9, 9.4, 11.0, 0.5, 0.4, 0.3, 0.3, 0.2, 0.2, 0.15, 0.1,
                1.0, 0.7, 0.6, 0.5, 0.4, 0.3, 0.2, 0.1,
            ],
            Method::Fm => &[60.0, 3.0, 10.0, 0.4, 1.41, 4.0, 40.0, 0.3, 0.1, 5.0, 2.0],
            Method::Fm4 => &[
                60.0, 3.0, 10.0, 0.4, 2.0, 1.41, 2.0, 3.5, 4.0, 2.0, 3.0, 40.0, 80.0, 30.0, 0.3,
                0.1, 5.0, 2.0,
            ],
            Method::Metal => &[200.0, 2.0, 10.0, 0.4, 0.2, 1500.0, 9000.0, 0.1, 5.0, 2.0],
            Method::Hat => &[3000.0, 2.5, 0.5, 0.3, 0.5, 0.6, 0.3, 1.0, 0.1, 5.0, 2.0],
            Method::Rattle => &[30.0, 0.9, 0.3, 1500.0, 2.0, 0.05, 0.5, 0.8, 2.0],
            Method::Tine => &[
                220.0, 1.0, 10.0, 4.0, 0.6, 0.3, 0.2, 6.0, 0.2, 0.5, 0.3, 0.2, 0.5, 0.1, 3.0, 1.0,
                4.0, 0.3, 200.0,
            ],
            Method::Organ => &[
                220.0, 8.0, 8.0, 8.0, 4.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.3, 3.0, 0.2, 0.1, 5.0, 1.5,
                500.0, 60.0, 0.5, 0.0, 0.2,
            ],
            Method::Shaker => &[
                0.0, 440.0, 1.0, 2.0, 160.0, 0.8, 1.0, 1.0, 1.0, 0.0, 1.0, 0.5, 1.0, 0.0,
            ],
            Method::Cymbal => &[
                5.0, 440.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.2, 0.3, 0.2, 1.0, 0.5, 1.0,
            ],
            Method::Pot => &[
                400.0, 4.0, 0.8, 1.5, 0.5, 0.5, 0.5, 4000.0, 1.0, 10.0, 0.3, 700.0, 1.0, 0.3, 0.0,
                0.5, 1.0,
            ],
        };
        let mut p = std::vec![0.0; MAX_PARAMS];
        p[..v.len()].copy_from_slice(v);
        p
    }

    fn run(m: Method, change: impl Fn(usize, &mut Hit, &[f64])) -> std::vec::Vec<f64> {
        let p = params(m);
        let mut h = Hit::new(m, &p, 48000.0, 7);
        h.set_velocity(0.5);
        h.scale_drive(1.2);
        (0..4800)
            .map(|i| {
                if i > 0 && i % 32 == 0 {
                    change(i, &mut h, &p);
                }
                h.tick_with(if i < 24 { 0.05 } else { 0.0 })
            })
            .collect()
    }

    #[test]
    fn retuning_to_the_same_values_changes_nothing() {
        for m in METHODS {
            let plain = run(m, |_, _, _| {});
            let same = run(m, |_, h, p| h.retune(p, 0.5, 1.2));
            assert!(plain == same, "{}", m.name());
        }
    }

    #[test]
    fn a_moving_pitch_is_heard_and_stays_bounded() {
        for m in METHODS {
            let plain = run(m, |_, _, _| {});
            let moved = run(m, |i, h, p| {
                let mut q = p.to_vec();
                // the dispersion chirp's first value is a pulse length; its tail pitch is the sixth.
                // Shakers and cymbals start with the kind, then the tuning.
                let pitch = match m {
                    Method::Dispersion => 5,
                    Method::Shaker | Method::Cymbal => 1,
                    _ => 0,
                };
                q[pitch] *= 1.0 + 0.3 * sin(TAU * i as f64 / 1600.0);
                h.retune(&q, 0.5, 1.2);
            });
            assert!(plain != moved, "{}", m.name());
            let top = plain.iter().fold(1.0f64, |a, x| a.max(x.abs()));
            assert!(
                moved.iter().all(|x| x.is_finite() && x.abs() < 4.0 * top),
                "{}",
                m.name()
            );
        }
    }
}
