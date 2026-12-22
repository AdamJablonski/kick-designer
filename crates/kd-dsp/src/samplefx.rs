//! Sample math: four chained operations on every sample, then one "quirk". Allocation-free.
//!
//! Each stage can look back `k` samples at its input or at the math output. The quirks are short
//! effects loosely inspired by tape, physics and so on. Everything is off by default, and then the
//! signal passes through untouched. One [`SampleFx`] processes one channel.
use libm::{cos, exp, fabs, floor, pow, round, sin, tan, tanh};

const PI: f64 = core::f64::consts::PI;
const TAU: f64 = 2.0 * PI;
pub const STAGES: usize = 4;
/// Furthest a stage looks back, in samples at 48 kHz.
pub const MAX_K: u32 = 4800;

/// Operation of a stage, in the order of the packed layout and of the lab's knob.
pub const OPS: [&str; 14] = [
    "off", "+", "−", "×", "mix", "min", "max", "xor", "curve", "expo", "gain", "fold", "crush",
    "hold",
];
/// What a two-input operation reads.
pub const SOURCES: [&str; 4] = ["input", "output", "itself", "constant"];
pub const QUIRKS: [&str; 51] = [
    "off",
    "smooth",
    "jitter",
    "plomp",
    "wobble",
    "stutter",
    "drip",
    "rubber",
    "tape stop",
    "reverse bite",
    "bounce",
    "moths",
    "chop",
    "shimmer",
    "sub ghost",
    "ring bell",
    "vowel",
    "jet swirl",
    "phaser",
    "molasses",
    "radio drop",
    "vinyl dust",
    "breath",
    "spring",
    "card shuffle",
    "inside out",
    "ghost echo",
    "melt",
    "rate droop",
    "swarm",
    "popcorn",
    "buzz tail",
    "schrodinger",
    "quantum leap",
    "tunneling",
    "uncertainty",
    "decoherence",
    "half life",
    "entangled",
    "interference",
    "doppler",
    "red shift",
    "shockwave",
    "brownian",
    "butterfly",
    "pendulum",
    "gravity",
    "stick slip",
    "magnet",
    "string",
    "membrane",
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Stage {
    /// Index into [`OPS`].
    pub op: u8,
    /// Index into [`SOURCES`].
    pub src: u8,
    /// Samples back (at 48 kHz), 0..=[`MAX_K`].
    pub k: u32,
    pub amount: f64,
}

impl Stage {
    pub const OFF: Stage = Stage {
        op: 0,
        src: 0,
        k: 1,
        amount: 0.5,
    };
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct MathSettings {
    pub stages: [Stage; STAGES],
    /// Index into [`QUIRKS`].
    pub quirk: u8,
    pub amount: f64,
    pub speed: f64,
    pub mix: f64,
}

impl MathSettings {
    pub const OFF: MathSettings = MathSettings {
        stages: [Stage::OFF; STAGES],
        quirk: 0,
        amount: 0.6,
        speed: 0.45,
        mix: 1.0,
    };

    fn math_on(&self) -> bool {
        self.stages.iter().any(|s| s.op != 0)
    }

    fn quirk_on(&self) -> bool {
        self.quirk != 0 && (self.quirk as usize) < QUIRKS.len() && self.mix > 0.0
    }

    pub fn active(&self) -> bool {
        self.math_on() || self.quirk_on()
    }
}

const NEAR: usize = 1 << 13;
const FAR: usize = 1 << 16;
const SLICE: usize = 1 << 12;
const MELT: usize = 1 << 13;

/// The scalar state of the quirks: cleared whenever the quirk changes.
#[derive(Clone, Copy)]
struct Q {
    v: [f64; 8],
    z: [f64; 6],
    modes: [[f64; 2]; 6],
    rng: u64,
    count: i64,
}

const Q0: Q = Q {
    v: [0.0; 8],
    z: [0.0; 6],
    modes: [[0.0; 2]; 6],
    rng: 1,
    count: 0,
};

pub struct SampleFx {
    /// Stage input and math output history.
    xr: [f32; NEAR],
    yr: [f32; NEAR],
    /// Quirk input and output history.
    qi: [f32; FAR],
    qo: [f32; FAR],
    slice: [f32; SLICE],
    melt: [[f32; MELT]; 4],
    held: [f64; STAGES],
    dc_x: f64,
    dc_y: f64,
    /// Samples processed.
    n: u64,
    /// Onset follower on the dry input: envelope, its slow average, samples since the last hit.
    env: f64,
    slow: f64,
    since: u32,
    q: Q,
    kind: u8,
}

fn sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

impl SampleFx {
    pub const fn new_const() -> SampleFx {
        SampleFx {
            xr: [0.0; NEAR],
            yr: [0.0; NEAR],
            qi: [0.0; FAR],
            qo: [0.0; FAR],
            slice: [0.0; SLICE],
            melt: [[0.0; MELT]; 4],
            held: [0.0; STAGES],
            dc_x: 0.0,
            dc_y: 0.0,
            n: 0,
            env: 0.0,
            slow: 0.0,
            since: 0,
            q: Q0,
            kind: 0,
        }
    }

    pub fn reset(&mut self) {
        self.xr.fill(0.0);
        self.yr.fill(0.0);
        self.qi.fill(0.0);
        self.qo.fill(0.0);
        self.slice.fill(0.0);
        self.melt = [[0.0; MELT]; 4];
        self.held = [0.0; STAGES];
        self.dc_x = 0.0;
        self.dc_y = 0.0;
        self.n = 0;
        self.env = 0.0;
        self.slow = 0.0;
        self.since = 0;
        self.q = Q0;
        self.kind = 0;
    }

    /// One sample through the stages and the quirk. Returns `x` unchanged when everything is off.
    pub fn tick(&mut self, set: &MathSettings, x: f64, sr: f64) -> f64 {
        let r48 = sr / 48000.0;
        let n = self.n as usize;
        self.xr[n % NEAR] = x as f32;
        // where the hits are, for the quirks that react to them
        self.env = fabs(x).max(self.env * (1.0 - 0.001 / r48));
        self.slow += (self.env - self.slow) * (0.0008 / r48);
        self.since = self.since.saturating_add(1);
        if self.env > self.slow * 1.8 + 0.08 && f64::from(self.since) > sr * 0.12 {
            self.since = 0;
        }
        let mut y = x;
        if set.math_on() {
            y = self.math(set, x, r48);
            self.yr[n % NEAR] = y as f32;
            // a fixed DC filter on the way out; feedback reads the unfiltered result
            self.dc_y = y - self.dc_x + (1.0 - 0.003 / r48) * self.dc_y;
            self.dc_x = y;
            y = self.dc_y.clamp(-1.0, 1.0);
        } else {
            self.yr[n % NEAR] = x as f32;
        }
        if set.quirk != self.kind {
            self.kind = set.quirk;
            self.q = Q0;
            self.qo.fill(0.0);
            self.slice.fill(0.0);
            self.melt = [[0.0; MELT]; 4];
        }
        self.qi[n % FAR] = y as f32;
        let mut out = y;
        if set.quirk_on() {
            let mut w = self.quirk(set.quirk, y, set.amount, set.speed, sr);
            if !w.is_finite() {
                self.q = Q0;
                w = 0.0;
            }
            self.qo[n % FAR] = w as f32;
            out = (y + (w - y) * set.mix).clamp(-1.0, 1.0);
        }
        self.n += 1;
        out
    }

    fn math(&mut self, set: &MathSettings, x: f64, r48: f64) -> f64 {
        let n = self.n as usize;
        let mut r = x;
        for (i, s) in set.stages.iter().enumerate() {
            let a = s.amount;
            let k = (round(f64::from(s.k.min(MAX_K)) * r48) as usize).min(NEAR - 1);
            let past = |ring: &[f32; NEAR], k: usize| {
                if n >= k {
                    f64::from(ring[(n - k) % NEAR])
                } else {
                    0.0
                }
            };
            let v = match s.src {
                0 => past(&self.xr, k),
                1 => past(&self.yr, k.max(1)),
                2 => r,
                _ => 1.0,
            };
            r = match OPS.get(s.op as usize).copied().unwrap_or("off") {
                "+" => r + a * v,
                "−" => r - a * v,
                "×" => (1.0 - a) * r + a * r * v * 2.0,
                "mix" => (1.0 - a) * r + a * v,
                "min" => r.min(a * v),
                "max" => r.max(a * v),
                "xor" => f64::from(((r * 32767.0) as i32) ^ ((a * v * 32767.0) as i32)) / 32768.0,
                "curve" => sign(r) * pow(fabs(r), pow(2.0, (a - 0.5) * 4.0)),
                "expo" => {
                    let e = (a - 0.5) * 10.0;
                    if fabs(e) < 0.01 {
                        r
                    } else {
                        sign(r) * (exp(e * fabs(r)) - 1.0) / (exp(e) - 1.0)
                    }
                }
                "gain" => r * pow(16.0, a),
                "fold" => sin(r * PI / 2.0 * (1.0 + 4.0 * a)),
                "crush" => {
                    let q = pow(2.0, round((1.0 - a) * 11.0));
                    round(r * q) / q
                }
                "hold" => {
                    if n.is_multiple_of(k.max(1)) {
                        self.held[i] = r;
                    }
                    self.held[i]
                }
                _ => r,
            };
            r = r.clamp(-1.0, 1.0);
        }
        r
    }

    /// The quirk's input `d` samples ago (interpolated).
    fn tap(&self, d: f64) -> f64 {
        read(&self.qi, self.n as usize, d)
    }

    /// The quirk's own output `d` (at least 1) samples ago.
    fn echo(&self, d: usize) -> f64 {
        let d = d.clamp(1, FAR - 1);
        if (self.n as usize) >= d {
            f64::from(self.qo[(self.n as usize - d) % FAR])
        } else {
            0.0
        }
    }

    /// Uniform in (0, 1).
    fn rand(&mut self) -> f64 {
        self.q.rng = (self.q.rng * 48271) % 2147483647;
        self.q.rng as f64 / 2147483647.0
    }

    /// State-variable filter on the pair `z[at..at + 2]`: `(low, band)`.
    fn svf(&mut self, at: usize, x: f64, fc: f64, damp: f64, sr: f64) -> (f64, f64) {
        let f = 2.0 * sin(PI * fc.min(7000.0).min(sr * 0.15) / sr);
        self.q.z[at] += f * self.q.z[at + 1];
        let high = x - self.q.z[at] - damp * self.q.z[at + 1];
        self.q.z[at + 1] += f * high;
        (self.q.z[at], self.q.z[at + 1])
    }

    fn quirk(&mut self, kind: u8, x: f64, a: f64, sp: f64, sr: f64) -> f64 {
        let r48 = sr / 48000.0;
        let n = self.n as usize;
        let t = self.n as f64 / sr;
        let env = self.env;
        let s = f64::from(self.since);
        let secs = s / sr;
        let samples = |seconds: f64| ((seconds * sr) as usize).max(1);
        // fade over `edge` samples at both ends of a slice of length `len`
        let window = |i: f64, len: f64| 1.0f64.min(i / (96.0 * r48)).min((len - i) / (96.0 * r48));
        match QUIRKS[kind as usize] {
            "smooth" => {
                let g = 1.0 - exp(-TAU * (150.0 * pow(80.0, 1.0 - a)) / sr);
                self.q.v[0] += g * (x - self.q.v[0]);
                self.q.v[1] += g * (self.q.v[0] - self.q.v[1]);
                self.q.v[1]
            }
            "jitter" => {
                self.q.count -= 1;
                if self.q.count <= 0 {
                    self.q.v[1] = self.rand() * a * 240.0 * r48;
                    self.q.count = (sr / (4.0 * pow(200.0, sp))) as i64;
                }
                self.q.v[0] += (self.q.v[1] - self.q.v[0]) * (0.02 / r48);
                self.tap(self.q.v[0])
            }
            "plomp" => {
                let fc = 90.0 + 3500.0 * exp(-secs * 4.0 * pow(20.0, sp));
                let d = 1.2 - 1.12 * a;
                tanh(self.svf(0, x, fc, d, sr).0 * (0.5 + d * 0.5))
            }
            "wobble" => self.tap(a * 180.0 * r48 * (1.0 + sin(TAU * t * 0.5 * pow(24.0, sp)))),
            "stutter" => {
                let len = samples(0.25 / pow(8.0, sp));
                let i = n % len;
                if i == 0 {
                    self.q.v[0] = f64::from(self.rand() < a);
                }
                if self.q.v[0] > 0.0 && n - i >= len {
                    self.tap(len as f64) * window(i as f64, len as f64)
                } else {
                    x
                }
            }
            "drip" => {
                if self.rand() < (2.0 + 28.0 * sp) / sr && env > 0.03 {
                    self.q.v[0] = 500.0 + self.rand() * 2500.0;
                    self.q.v[1] = env;
                }
                if self.q.v[0] == 0.0 {
                    self.q.v[0] = 900.0;
                }
                self.q.v[0] *= 1.0 + 12.8 / sr;
                let y = self.svf(0, self.q.v[1], self.q.v[0], 0.03, sr).1;
                self.q.v[1] *= 0.9;
                x + a * y * 0.6
            }
            "rubber" => {
                let d = a
                    * 500.0
                    * r48
                    * (1.0 - exp(-secs * 8.0) * cos(TAU * secs * (2.0 + 10.0 * sp)));
                self.tap(d)
            }
            "tape stop" => {
                let stop = sr * (0.9 - 0.8 * sp);
                let u = s.min(stop);
                let w = self.tap(s - u + a * u * u / (2.0 * stop));
                w * if s < stop {
                    1.0
                } else {
                    (1.0 - (s - stop) / (2000.0 * r48)).max(0.0)
                }
            }
            "reverse bite" => {
                let len = sr * (0.25 - 0.22 * sp);
                if s >= len {
                    return x;
                }
                // the moment before the hit, played backwards
                let w = window(s, len);
                x * (1.0 - a * w) + a * w * self.tap(2.0 * s)
            }
            "bounce" => {
                let (mut gap, mut at, mut g, mut y) = (0.22 - 0.17 * sp, 0.0, 1.0, x);
                for _ in 0..9 {
                    at += gap;
                    gap *= 0.74;
                    g *= 0.45 + 0.45 * a;
                    y += a * g * self.tap(floor(at * sr));
                }
                y * 0.8
            }
            "moths" => {
                if self.q.count <= 0 {
                    self.q.v[1] = self.rand();
                    self.q.count = (sr / (8.0 + 90.0 * sp) * (0.3 + self.rand())) as i64;
                }
                self.q.count -= 1;
                self.q.v[0] += (self.q.v[1] - self.q.v[0]) * (0.01 / r48);
                x * (1.0 - a + a * self.q.v[0] * 1.6)
            }
            "chop" => {
                let len = samples(1.0 / (4.0 + 28.0 * sp));
                if n == 0 || self.q.count == 0 {
                    self.q.v[0] = 1.0;
                    self.q.count = 1;
                }
                let target = if n % len < len / 2 { 1.0 } else { 1.0 - a };
                self.q.v[0] += (target - self.q.v[0]) * (0.02 / r48);
                x * self.q.v[0]
            }
            "shimmer" => {
                let w = samples(0.08 - 0.06 * sp);
                let mut y = 0.0;
                for h in [0.0, 0.5] {
                    let p = (n as f64 / w as f64 + h) % 1.0;
                    let g = sin(PI * p);
                    y += g * g * self.tap(w as f64 * (1.0 - p));
                }
                x * (1.0 - 0.4 * a) + a * (y + self.echo(w) * 0.25 * a)
            }
            "sub ghost" => {
                if self.q.count == 0 {
                    self.q.v[0] = 1.0;
                    self.q.count = 1;
                }
                self.q.v[2] += (x - self.q.v[2]) * (0.03 / r48);
                if self.q.v[1] <= 0.0 && self.q.v[2] > 0.0 {
                    self.q.v[0] = -self.q.v[0];
                }
                self.q.v[1] = self.q.v[2];
                self.q.v[3] += (self.q.v[0] * env * 0.7 - self.q.v[3]) * ((0.01 + 0.08 * sp) / r48);
                x * (1.0 - 0.5 * a) + a * self.q.v[3]
            }
            "ring bell" => x * (1.0 - a) + a * x * sin(TAU * t * 60.0 * pow(50.0, sp)) * 1.4,
            "vowel" => {
                const V: [[f64; 2]; 5] = [
                    [730.0, 1090.0],
                    [270.0, 2290.0],
                    [300.0, 870.0],
                    [530.0, 1840.0],
                    [570.0, 840.0],
                ];
                let p = secs * (1.0 + 9.0 * sp);
                let (i, f) = (p as usize, p - floor(p));
                let (u, v) = (V[i % 5], V[(i + 1) % 5]);
                let y = self.svf(0, x, u[0] + (v[0] - u[0]) * f, 0.12, sr).1 * 0.35
                    + self.svf(2, x, u[1] + (v[1] - u[1]) * f, 0.1, sr).1 * 0.3;
                x * (1.0 - a) + a * y * 2.0
            }
            "jet swirl" => {
                let d = (4.0 + 200.0 * (1.0 + sin(TAU * t * 0.15 * pow(30.0, sp)))) * r48;
                (x + self.tap(d) * a + self.echo(d as usize) * a * 0.55) * 0.6
            }
            "phaser" => {
                let f = 200.0 * pow(12.0, 0.5 + 0.5 * sin(TAU * t * 0.2 * pow(20.0, sp)));
                let k = tan(PI * f / sr);
                let c = (k - 1.0) / (k + 1.0);
                let mut v = x + self.q.v[0] * 0.6 * a;
                for z in self.q.z.iter_mut() {
                    let y = c * v + *z;
                    *z = v - c * y;
                    v = y;
                }
                self.q.v[0] = v;
                (x + v * a) * 0.65
            }
            "molasses" => {
                let step = (0.002 + 0.25 * pow(1.0 - a, 3.0)) / r48;
                self.q.v[0] += (x - self.q.v[0]).clamp(-step, step);
                self.q.v[0] * (1.0 + a * sp * 3.0)
            }
            "radio drop" => {
                if self.q.count <= 0 {
                    // v[1] is 1 while the signal is dropped
                    self.q.v[1] = f64::from(self.rand() <= a * 0.7);
                    self.q.count = (sr * (0.12 - 0.11 * sp) * (0.3 + self.rand())) as i64;
                }
                self.q.count -= 1;
                if n == 0 {
                    self.q.v[0] = 1.0;
                }
                self.q.v[0] += (1.0 - self.q.v[1] - self.q.v[0]) * (0.05 / r48);
                let hiss = if self.q.v[1] > 0.0 {
                    (self.rand() - 0.5) * 0.04 * env
                } else {
                    0.0
                };
                x * self.q.v[0] + hiss
            }
            "vinyl dust" => {
                if self.rand() < (5.0 + 300.0 * sp) / sr {
                    self.q.v[0] = (self.rand() - 0.5) * 2.0 * a;
                }
                self.q.v[0] *= 0.86;
                // the dust fades out with the sound, so an idle instrument is silent
                x + self.q.v[0] * (0.15 * (env * 20.0).min(1.0) + env)
            }
            "breath" => {
                let noise = (self.rand() - 0.5) * 2.0;
                let band = self.svf(0, noise, 400.0 * pow(14.0, sp), 0.7, sr).1;
                x * (1.0 - 0.4 * a) + a * band * env
            }
            "spring" => {
                let w = TAU * (80.0 * pow(30.0, sp)).min(sr * 0.12) / sr;
                let d = w * (1.2 - 1.17 * a);
                self.q.v[1] += w * w * (x - self.q.v[0]) - d * self.q.v[1];
                self.q.v[0] += self.q.v[1];
                tanh(self.q.v[0])
            }
            "card shuffle" => {
                let len = samples(0.12 - 0.1 * sp);
                let i = n % len;
                if i == 0 {
                    self.q.v[0] = if self.rand() < a {
                        floor(1.0 + self.rand() * 4.0) * len as f64
                    } else {
                        0.0
                    };
                }
                let off = self.q.v[0];
                if off > 0.0 && n as f64 >= off {
                    self.tap(off) * window(i as f64, len as f64)
                } else {
                    x
                }
            }
            "inside out" => {
                let rel = 1.0 - 1.0 / (sr * (0.002 + 0.05 * (1.0 - sp)));
                self.q.v[0] = fabs(x).max(self.q.v[0] * rel);
                let y = if x >= 0.0 { 1.0 } else { -1.0 } * (self.q.v[0] - fabs(x));
                x * (1.0 - a) + a * y
            }
            "ghost echo" => {
                let e = self.echo(samples(0.33 - 0.27 * sp));
                self.q.v[0] += (e - self.q.v[0]) * (0.18 / r48).min(1.0);
                x - self.q.v[0] * a * 0.85
            }
            "melt" => {
                // four all-pass diffusers in series
                let g = 0.75 * a;
                let mut y = x;
                for (line, ms) in self.melt.iter_mut().zip([5.1, 8.3, 13.7, 21.9]) {
                    let d = ((round(sr * ms / 1000.0 * (0.3 + 2.0 * (1.0 - sp)))) as usize)
                        .clamp(1, MELT - 1);
                    let delayed = f64::from(line[(n + MELT - d) % MELT]);
                    let w = y + g * delayed;
                    line[n % MELT] = w as f32;
                    y = delayed - g * w;
                }
                y
            }
            "rate droop" => {
                let period = 1.0 + a * 90.0 * r48 * (1.0 - exp(-secs * (1.0 + 12.0 * sp)));
                self.q.v[1] += 1.0;
                if self.q.v[1] >= period {
                    self.q.v[1] -= period;
                    self.q.v[0] = x;
                }
                self.q.v[0]
            }
            "swarm" => {
                let mut y = x;
                for i in 1..=5 {
                    let i = f64::from(i);
                    let d = 120.0 * i
                        + 90.0 * a * sin(TAU * t * (0.3 + 4.0 * sp) * (1.0 + i * 0.23) + i * 2.0);
                    y += a * self.tap(d * r48);
                }
                y / (1.0 + a * 2.2)
            }
            "popcorn" => {
                if self.q.count <= 0 && self.rand() < a * (3.0 + 40.0 * sp) / sr {
                    self.q.v[0] = floor(self.rand() * sr * 0.2);
                    self.q.count = ((200.0 + self.rand() * 900.0) * r48) as i64;
                }
                if self.q.count > 0 {
                    self.q.count -= 1;
                    self.tap(self.q.v[0]) * (self.q.count as f64 / (60.0 * r48)).min(1.0)
                } else {
                    x
                }
            }
            "buzz tail" => {
                let len = ((sr / (30.0 * pow(10.0, sp))) as usize).clamp(1, SLICE - 1);
                let start = (sr * 0.04) as usize;
                let age = self.since as usize;
                if age >= start && age < start + len {
                    self.slice[age - start] = x as f32;
                }
                if age < start + len {
                    return x;
                }
                let held = f64::from(self.slice[(age - start) % len]);
                x * (1.0 - a) + a * held * exp(-((age - start) as f64) / sr * 2.5) * 0.9
            }
            "schrodinger" => {
                // v[2] remembers the time since the hit, to see the next one
                if self.q.count == 0 || s < self.q.v[2] || self.rand() < sp * 6.0 / sr {
                    self.q.v[0] = f64::from(self.rand() < 0.5);
                    self.q.count = 1;
                }
                self.q.v[2] = s;
                self.q.v[1] += (self.q.v[0] - self.q.v[1]) * (0.01 / r48);
                x + (sin(x * (3.0 + 9.0 * a)) * 0.8 - x) * self.q.v[1]
            }
            "quantum leap" => {
                let levels = round(12.0 - 9.0 * a);
                let target = round(x * levels) / levels;
                if self.rand() < (0.02 + 0.5 * sp) / r48 {
                    self.q.v[0] = target;
                }
                self.q.v[0]
            }
            "tunneling" => {
                let wall = a * 0.45;
                if fabs(x) > wall {
                    self.q.v[0] = 1.0;
                } else if self.rand() < (20.0 + 400.0 * sp) / sr {
                    self.q.v[0] = f64::from(self.rand() < 0.5);
                }
                self.q.v[1] += (self.q.v[0] - self.q.v[1]) * (0.05 / r48);
                if fabs(x) > wall {
                    x
                } else {
                    x * self.q.v[1] * 2.5
                }
            }
            "uncertainty" => {
                let len = samples(0.02 * pow(8.0, 1.0 - sp));
                let sharp = env > 0.25;
                let g = if sharp {
                    1.0
                } else {
                    (1.0 - 0.995 * a).max(0.02) / r48
                };
                self.q.v[0] += (x - self.q.v[0]) * g;
                if sharp {
                    x
                } else {
                    x * (1.0 - a) + a * (self.q.v[0] + self.tap(len as f64)) * 0.9
                }
            }
            "decoherence" => {
                let spread = (secs * (1.0 + 8.0 * sp)).min(1.0);
                let (p, q) = (self.rand(), self.rand());
                self.tap(p * q * a * 900.0 * r48 * spread)
            }
            "half life" => {
                let p = 1.0 - exp(-secs * (1.0 + 10.0 * sp));
                if self.rand() > p * (0.5 + 0.49 * a) {
                    self.q.v[0] = x;
                }
                self.q.v[0]
            }
            "entangled" => {
                let d = samples(0.21 - 0.17 * sp);
                let other = self.tap(2.0 * d as f64);
                let flip = if n >= 2 * d && other < 0.0 { -1.0 } else { 1.0 };
                x - a * self.tap(d as f64) * flip * 0.9
            }
            "interference" => {
                let d = (90.0 + 60.0 * sin(TAU * t * (0.3 + 6.0 * sp))) * r48;
                x * (1.0 - 0.5 * a) + a * 0.5 * (self.tap(d) - self.tap(190.0 * r48 - d) + x)
            }
            "doppler" => {
                let pass = sr * (2.0 - 1.6 * sp);
                let u = (s % pass) / pass * 2.0 - 1.0;
                let dist = libm::sqrt(u * u + 0.04);
                self.tap(a * 1800.0 * r48 * (dist - 0.19)) * (1.0 - a + a * 0.45 / (dist + 0.25))
            }
            "red shift" => {
                let w = sr * 0.06;
                let rate = (0.05 + 0.45 * a) * (1.0 - 0.6 * sp);
                self.q.v[0] = (self.q.v[0] + rate / w) % 1.0;
                let mut y = 0.0;
                for h in [0.0, 0.5] {
                    let p = (self.q.v[0] + h) % 1.0;
                    let g = sin(PI * p);
                    y += g * g * self.tap(p * w);
                }
                x * (1.0 - a) + a * y
            }
            "shockwave" => {
                self.q.v[0] += (x - self.q.v[0]) * ((0.02 + 0.6 * sp) / r48).min(1.0);
                tanh(self.tap(a * 260.0 * r48 * (1.0 - self.q.v[0])) * (1.0 + a))
            }
            "brownian" => {
                if self.q.count == 0 {
                    self.q.v[0] = 200.0;
                    self.q.count = 1;
                }
                self.q.v[0] =
                    (self.q.v[0] + (self.rand() - 0.5) * (1.0 + 14.0 * sp) * a).clamp(0.0, 500.0);
                self.tap(self.q.v[0] * r48)
            }
            "butterfly" => {
                // the Lorenz attractor steering a filter
                if self.q.count == 0 {
                    self.q.v[0] = 1.0;
                    self.q.v[1] = 1.0;
                    self.q.v[2] = 20.0;
                    self.q.count = 1;
                }
                if n.is_multiple_of(32) {
                    let dt = (0.3 + 5.0 * sp) * 32.0 / sr;
                    let [px, py, pz] = [self.q.v[0], self.q.v[1], self.q.v[2]];
                    self.q.v[0] += 10.0 * (py - px) * dt;
                    self.q.v[1] += (px * (28.0 - pz) - py) * dt;
                    self.q.v[2] += (px * py - 8.0 / 3.0 * pz) * dt;
                    self.q.v[3] = self.q.v[0] / 20.0;
                }
                let fc = 900.0 * pow(4.0, self.q.v[3]);
                x * (1.0 - a) + a * self.svf(0, x, fc, 0.15, sr).1 * 0.9
            }
            "pendulum" => {
                // a double pendulum steering a filter
                if self.q.count == 0 {
                    self.q.v = [2.2, 2.8, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
                    self.q.count = 1;
                }
                if n.is_multiple_of(64) {
                    let dt = (1.0 + 6.0 * sp) * 64.0 / sr;
                    let [t1, t2, w1, w2] = [self.q.v[0], self.q.v[1], self.q.v[2], self.q.v[3]];
                    let (d, g) = (t1 - t2, 9.8);
                    let den = 3.0 - cos(2.0 * d);
                    let a1 = (-3.0 * g * sin(t1)
                        - g * sin(t1 - 2.0 * t2)
                        - 2.0 * sin(d) * (w2 * w2 + w1 * w1 * cos(d)))
                        / den;
                    let a2 =
                        2.0 * sin(d) * (2.0 * w1 * w1 + 2.0 * g * cos(t1) + w2 * w2 * cos(d)) / den;
                    self.q.v[2] = (w1 + a1 * dt) * 0.9999;
                    self.q.v[3] = (w2 + a2 * dt) * 0.9999;
                    self.q.v[0] += self.q.v[2] * dt;
                    self.q.v[1] += self.q.v[3] * dt;
                }
                let fc = 700.0 * pow(5.0, sin(self.q.v[1]));
                x * (1.0 - a) + a * self.svf(0, x, fc, 0.25, sr).0
            }
            "gravity" => {
                // a ball falling onto the waveform and bouncing
                let g = pow(10.0, -5.0 + 2.0 * sp) / (r48 * r48);
                self.q.v[1] -= g;
                self.q.v[0] += self.q.v[1];
                if self.q.v[0] < x {
                    self.q.v[0] = x;
                    self.q.v[1] = fabs(self.q.v[1]) * (0.3 + 0.69 * a) + x.max(0.0) * g * 4.0;
                }
                self.q.v[0] = self.q.v[0].clamp(-1.0, 1.0);
                self.q.v[0]
            }
            "stick slip" => {
                let d = x - self.q.v[0];
                // v[1] is 1 while slipping
                if fabs(d) > 0.02 + 0.3 * a {
                    self.q.v[1] = 1.0;
                }
                if self.q.v[1] > 0.0 {
                    self.q.v[0] += d * ((0.03 + 0.4 * sp) / r48).min(1.0);
                    if fabs(d) < 0.01 {
                        self.q.v[1] = 0.0;
                    }
                }
                // a stuck value slowly relaxes, so silence in ends in silence out
                self.q.v[0] *= 1.0 - 0.0001 / r48;
                self.q.v[0]
            }
            "magnet" => {
                let h = x * (1.0 + 5.0 * a);
                let dir = if h >= self.q.v[1] { 1.0 } else { -1.0 };
                let target = tanh(h - dir * a * 0.8);
                self.q.v[0] += (target - self.q.v[0]) * ((0.05 + 0.9 * sp) / r48).min(1.0);
                self.q.v[1] = h;
                // the magnet keeps a remanence: take that constant offset out
                self.q.v[2] += (self.q.v[0] - self.q.v[2]) * (0.002 / r48);
                (self.q.v[0] - self.q.v[2]) * 0.9
            }
            "string" => {
                // a plucked-string loop excited by the signal
                let d = samples(1.0 / (55.0 * pow(16.0, sp)));
                self.q.v[0] += (self.echo_raw(d) - self.q.v[0]) * 0.45;
                let v = x * 0.35 + self.q.v[0] * (0.9 + 0.099 * a);
                self.slice_put(v);
                x * (1.0 - a) + a * tanh(v)
            }
            "membrane" => {
                let f = 70.0 * pow(8.0, sp);
                let e = x - if n > 0 { self.tap(1.0) } else { 0.0 };
                let mut sum = 0.0;
                for (m, z) in [1.0, 1.59, 2.14, 2.3, 2.65, 2.92]
                    .into_iter()
                    .zip(self.q.modes.iter_mut())
                {
                    let r = 1.0 - (3.0 + 14.0 * (1.0 - a)) * m / sr;
                    let w = TAU * f * m / sr;
                    let y = 2.0 * r * cos(w) * z[0] - r * r * z[1] + e * sin(w) * 0.48 / m;
                    z[1] = z[0];
                    z[0] = y;
                    sum += y;
                }
                x * (1.0 - 0.6 * a) + a * tanh(sum)
            }
            _ => x,
        }
    }

    /// The string's loop: its raw (unshaped) value `d` samples ago, kept in the slice buffer (the
    /// quirks that use it never run together).
    fn echo_raw(&self, d: usize) -> f64 {
        let d = d.clamp(1, SLICE - 1);
        if self.n as usize >= d {
            f64::from(self.slice[(self.n as usize - d) % SLICE])
        } else {
            0.0
        }
    }

    fn slice_put(&mut self, v: f64) {
        self.slice[self.n as usize % SLICE] = v as f32;
    }
}

/// `ring` at `d` samples before `n`, linearly interpolated; silence before the start.
fn read(ring: &[f32; FAR], n: usize, d: f64) -> f64 {
    let d = d.clamp(0.0, (FAR - 2) as f64);
    let p = n as f64 - d;
    if p < 0.0 {
        return 0.0;
    }
    let i = p as usize;
    let f = p - i as f64;
    let a = f64::from(ring[i % FAR]);
    if f == 0.0 {
        a
    } else {
        a + f * (f64::from(ring[(i + 1) % FAR]) - a)
    }
}
