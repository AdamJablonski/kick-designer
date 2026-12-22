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
}

pub const METHODS: [Method; 13] = [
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
        ][self as usize]
    }
    pub fn n_params(self) -> usize {
        [8, 7, 9, 25, 22, 25, 11, 18, 10, 12, 9, 19, 21][self as usize]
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
    punch_mul: f64,
    bell: f64,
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
            punch_mul: decay_mul(p[10], sr),
            bell,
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
        let tail = sin(TAU * self.tail_f * n as f64 / self.sr) * self.tail_env * self.tail_level;
        decay(&mut self.env, self.env_mul);
        decay(&mut self.tail_env, self.tail_mul);
        c + tail
    }
}

// -------------------------------------------------------------------------- cycle
#[derive(Clone)]
struct Cycle {
    bounds: [f64; N_CYCLES + 1],
    period: [f64; N_CYCLES],
    amp_lin: [f64; N_CYCLES],
    m0: f64,
    kc: f64,
    ci: usize,
    n: usize,
    amp: f64,
    amp_mul: f64,
}

impl Cycle {
    fn new(p: &[f64], sr: f64) -> Self {
        let mut c = Cycle {
            bounds: [0.0; N_CYCLES + 1],
            period: [0.0; N_CYCLES],
            amp_lin: [1.0; N_CYCLES],
            m0: p[4],
            kc: p[5],
            ci: 0,
            n: 0,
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
        let n = self.n as f64;
        while self.ci < N_CYCLES - 1 && n >= self.bounds[self.ci + 1] {
            self.ci += 1;
        }
        let phi = (n - self.bounds[self.ci]) / self.period[self.ci];
        let morph = self.m0 * exp(-(self.ci as f64) / self.kc);
        let s = sin(TAU * phi);
        let shaped = tanh(4.0 * s) / tanh(4.0);
        let y = ((1.0 - morph) * s + morph * shaped) * self.amp * self.amp_lin[self.ci];
        decay(&mut self.amp, self.amp_mul);
        self.n += 1;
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
            | Method::Organ => 1.0,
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

    /// How hard the key was struck (0..1). Only the tine uses it: a harder strike swings further past
    /// the pickup and rings more bell, so the tone changes and not just the level.
    pub fn set_velocity(&mut self, velocity: f64) {
        if let Src::Tine(t) = &mut self.src {
            t.set_velocity(velocity);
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
