//! The synthesis methods (five under evaluation, plus the resonator bank and FM), as streaming per-sample sources.
//!
//! Parameters are a flat `&[f64]` of *physical* values in the order of the Python `Spec`
//! (see `spec/golden.json`). Methods whose Python reference peak-normalises over the first
//! 0.4 s (Duffing, dispersion chirp, modal) do the same here by probing a clone at trigger
//! time. That costs one 0.4 s render per hit; fine offline, to be moved off the audio thread.
use libm::{cos, exp, rint, sin, tanh};

use crate::util::{decay_mul, soft_drive, Click, TAU};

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
}

pub const METHODS: [Method; 7] = [
    Method::Osc,
    Method::Duffing,
    Method::Dispersion,
    Method::Cycle,
    Method::Modal,
    Method::Reson,
    Method::Fm,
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
        ][self as usize]
    }
    pub fn n_params(self) -> usize {
        [8, 7, 9, 25, 22, 24, 11][self as usize]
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
        self.env *= self.env_mul;
        self.amp *= self.amp_mul;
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
        self.v += a * self.dt; // semi-implicit (symplectic) Euler
        self.x += self.v * self.dt;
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
        let c = self.chirp() * self.gain * self.env;
        let tail = sin(TAU * self.tail_f * n as f64 / self.sr) * self.tail_env * self.tail_level;
        self.env *= self.env_mul;
        self.tail_env *= self.tail_mul;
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
        self.amp *= self.amp_mul;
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
            self.amp[i] *= self.mul[i];
        }
        self.genv *= self.gmul;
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
    c1: [f64; N_RES],
    c2: [f64; N_RES],
    b: [f64; N_RES],
    y1: [f64; N_RES],
    y2: [f64; N_RES],
}

impl Reson {
    fn new(p: &[f64], sr: f64) -> Self {
        let mut r = Reson {
            c1: [0.0; N_RES],
            c2: [0.0; N_RES],
            b: [0.0; N_RES],
            y1: [0.0; N_RES],
            y2: [0.0; N_RES],
        };
        for i in 0..N_RES {
            let ratio = if i == 0 { 1.0 } else { p[i] };
            let f = (p[0] * ratio).min(0.45 * sr);
            let w = TAU * f / sr;
            let rad = decay_mul(p[8 + i], sr);
            r.c1[i] = 2.0 * rad * cos(w);
            r.c2[i] = rad * rad;
            r.b[i] = p[16 + i] * sin(w);
        }
        r
    }
    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        let mut s = 0.0;
        for i in 0..N_RES {
            let y = self.c1[i] * self.y1[i] - self.c2[i] * self.y2[i] + self.b[i] * x;
            self.y2[i] = self.y1[i];
            self.y1[i] = y;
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
        self.env *= self.env_mul;
        self.idx *= self.idx_mul;
        self.amp *= self.amp_mul;
        y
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
            Method::Osc | Method::Cycle | Method::Reson | Method::Fm => 1.0,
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
        };
        Hit {
            src,
            click,
            drive,
            age: 0,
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
