//! Beater model: what the thing that hits the instrument does to the sound, for every method.
//!
//! * [`Contact`] makes the contact *force* signal of one strike. Hard beaters give a short
//!   pulse (bright spectrum); soft ones a long pulse (dull). Resonator elements are driven by
//!   it, so a felt beater really does excite fewer high resonances than a metal ball.
//! * The same pulse is also mixed in as an audible *contact transient* (the "tick" of the
//!   beater itself), scaled by the `layer` amount.
//! * [`ToneFilter`] is a velocity-dependent two-pole low-pass over the whole voice (soft
//!   beaters and brushes lose treble across all methods, not just resonators).
//!
//! Pulse: `sin(pi (k+0.5)/len)^1.5` (Hertzian contact), normalised to unit area, so every
//! beater delivers the same impulse and only the spectrum changes. Python reference:
//! `experiments/kdeval/synth/beater.py`; the deterministic parts are checked in `tests/parity.rs`.
use libm::{cos, exp, pow, rint, sin, sqrt};

use crate::util::{decay_mul, Rng, TAU};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum BeaterKind {
    None = 0,
    Felt = 1,
    MetalBall = 2,
    Plastic = 3,
    Wood = 4,
    Brush = 5,
}

pub const BEATERS: [BeaterKind; 6] = [
    BeaterKind::None,
    BeaterKind::Felt,
    BeaterKind::MetalBall,
    BeaterKind::Plastic,
    BeaterKind::Wood,
    BeaterKind::Brush,
];

impl BeaterKind {
    pub fn from_index(i: usize) -> BeaterKind {
        BEATERS.get(i).copied().unwrap_or(BeaterKind::None)
    }
    pub fn name(self) -> &'static str {
        [
            "none",
            "felt",
            "metal ball",
            "plastic",
            "wood stick",
            "brush",
        ][self as usize]
    }
    /// Contact duration in ms at hardness 0.5 and velocity 1.
    fn base_ms(self) -> f64 {
        match self {
            BeaterKind::Felt => 4.0,
            BeaterKind::MetalBall => 0.12,
            BeaterKind::Plastic => 0.6,
            BeaterKind::Wood => 0.9,
            _ => 0.0,
        }
    }
    /// Tone-filter cutoff in Hz at hardness 0.5 and velocity 1 (`INFINITY` = no filtering).
    fn base_hz(self) -> f64 {
        match self {
            BeaterKind::Felt => 1800.0,
            BeaterKind::MetalBall => 22000.0,
            BeaterKind::Plastic => 12000.0,
            BeaterKind::Wood => 9000.0,
            BeaterKind::Brush => 5000.0,
            BeaterKind::None => f64::INFINITY,
        }
    }
}

#[inline]
fn clamp_vel(v: f64) -> f64 {
    v.clamp(0.05, 1.0)
}

/// Contact length in samples (at least 2).
pub fn contact_len(kind: BeaterKind, hardness: f64, velocity: f64, sr: f64) -> usize {
    let t_ms = kind.base_ms() * pow(4.0, 0.5 - hardness) * pow(clamp_vel(velocity), -0.2);
    (rint(t_ms * 1e-3 * sr) as usize).max(2)
}

#[inline]
fn pulse(k: usize, len: usize) -> f64 {
    let s = sin(core::f64::consts::PI * (k as f64 + 0.5) / len as f64);
    s * sqrt(s.max(0.0))
}

/// Extra wood-stick bounces: (offset ms, relative weight).
const WOOD_BOUNCES: [(f64, f64); 2] = [(9.0, 0.3), (17.0, 0.12)];

#[derive(Clone)]
pub struct Contact {
    kind: BeaterKind,
    n: usize,
    len: usize,
    area: f64,
    bounce_off: [usize; 2],
    // brush: noise through HP(1.5 kHz) -> LP(7 kHz) with a swelling-then-decaying envelope
    rng: Rng,
    rise: usize,
    env_mul: f64,
    env: f64,
    a_hp: f64,
    a_lp: f64,
    lp_a: f64,
    lp_b: f64,
}

impl Contact {
    pub const IDLE: Contact = Contact {
        kind: BeaterKind::None,
        n: 1,
        len: 2,
        area: 1.0,
        bounce_off: [0; 2],
        rng: Rng::new(1),
        rise: 1,
        env_mul: 0.0,
        env: 0.0,
        a_hp: 0.0,
        a_lp: 0.0,
        lp_a: 0.0,
        lp_b: 0.0,
    };

    pub fn new(kind: BeaterKind, hardness: f64, velocity: f64, sr: f64, seed: u64) -> Contact {
        let mut c = Contact::IDLE;
        c.kind = kind;
        c.n = 0;
        match kind {
            BeaterKind::None => {}
            BeaterKind::Brush => {
                c.rng = Rng::new(seed);
                c.rise = (0.006 * sr) as usize + 1;
                c.env_mul = decay_mul(0.05 * (1.0 + (1.0 - hardness)), sr);
                c.env = 1.0;
                c.a_hp = exp(-TAU * 1500.0 / sr);
                c.a_lp = exp(-TAU * 7000.0_f64.min(0.45 * sr) / sr);
            }
            _ => {
                c.len = contact_len(kind, hardness, velocity, sr);
                c.area = (0..c.len).map(|k| pulse(k, c.len)).sum();
                if kind == BeaterKind::Wood {
                    for (i, (ms, _)) in WOOD_BOUNCES.iter().enumerate() {
                        c.bounce_off[i] = rint(ms * 1e-3 * sr) as usize;
                    }
                }
            }
        }
        c
    }

    /// One sample of `(force, layer)`: the excitation for resonators and the audible contact
    /// transient (`layer` is the force on a peak-1 scale).
    #[inline]
    pub fn tick(&mut self) -> (f64, f64) {
        let n = self.n;
        self.n += 1;
        match self.kind {
            BeaterKind::None => (if n == 0 { 1.0 } else { 0.0 }, 0.0),
            BeaterKind::Brush => {
                let rise = if n < self.rise {
                    let s = n as f64 / self.rise as f64;
                    s * s * (3.0 - 2.0 * s)
                } else {
                    1.0
                };
                let x = self.rng.gauss();
                self.lp_a = self.a_hp * self.lp_a + (1.0 - self.a_hp) * x;
                let hp = x - self.lp_a;
                self.lp_b = self.a_lp * self.lp_b + (1.0 - self.a_lp) * hp;
                let f = 0.2 * rise * self.env * self.lp_b;
                crate::util::decay(&mut self.env, self.env_mul);
                (f, 4.0 * f)
            }
            _ => {
                let mut f = 0.0;
                if n < self.len {
                    f += pulse(n, self.len);
                }
                if self.kind == BeaterKind::Wood {
                    for (i, (_, w)) in WOOD_BOUNCES.iter().enumerate() {
                        let off = self.bounce_off[i];
                        if n >= off && n - off < self.len {
                            f += w * pulse(n - off, self.len);
                        }
                    }
                }
                (f / self.area, f)
            }
        }
    }
}

/// Velocity-dependent two-pole low-pass, mixed `mix` wet over the dry signal.
#[derive(Clone)]
pub struct ToneFilter {
    on: bool,
    a: f64,
    mix: f64,
    z1: f64,
    z2: f64,
}

impl ToneFilter {
    pub const OFF: ToneFilter = ToneFilter {
        on: false,
        a: 0.0,
        mix: 0.0,
        z1: 0.0,
        z2: 0.0,
    };

    pub fn new(kind: BeaterKind, hardness: f64, velocity: f64, mix: f64, sr: f64) -> ToneFilter {
        let fc = kind.base_hz() * pow(4.0, hardness - 0.5) * (0.4 + 0.6 * clamp_vel(velocity));
        if mix <= 0.0 || fc.is_infinite() || fc >= 0.45 * sr {
            return ToneFilter::OFF;
        }
        ToneFilter {
            on: true,
            a: exp(-TAU * fc / sr),
            mix,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    pub fn tick(&mut self, x: f64) -> f64 {
        if !self.on {
            return x;
        }
        self.z1 = crate::util::flush((1.0 - self.a) * x + self.a * self.z1);
        self.z2 = crate::util::flush((1.0 - self.a) * self.z1 + self.a * self.z2);
        x + self.mix * (self.z2 - x)
    }
}

const RING_MODES: usize = 4;

/// The beater's own ring: (Hz, T60 s, level) of four modes per beater kind, excited by the contact
/// force. A metal ball sings at 2-9 kHz for a third of a second, a stick knocks at 0.6-5 kHz for
/// 30 ms, felt thuds at 90-400 Hz, plastic ticks high and short. The brush has no ring (its force
/// already is the swish). Levels were measured so that `layer = 1` gives a ring peak of about 1.
fn ring_modes(kind: BeaterKind) -> [(f64, f64, f64); RING_MODES] {
    match kind {
        BeaterKind::Felt => [
            (90.0, 0.14, 0.9),
            (190.0, 0.09, 0.6),
            (390.0, 0.05, 0.35),
            (700.0, 0.03, 0.2),
        ],
        BeaterKind::Wood => [
            (620.0, 0.07, 0.9),
            (1480.0, 0.05, 0.7),
            (2900.0, 0.03, 0.5),
            (4700.0, 0.02, 0.3),
        ],
        BeaterKind::Plastic => [
            (1800.0, 0.05, 0.8),
            (3300.0, 0.035, 0.6),
            (5100.0, 0.025, 0.45),
            (7400.0, 0.02, 0.3),
        ],
        BeaterKind::MetalBall => [
            (2400.0, 0.4, 0.8),
            (3870.0, 0.32, 0.7),
            (6720.0, 0.25, 0.55),
            (9400.0, 0.2, 0.4),
        ],
        _ => [(1000.0, 0.01, 0.0); RING_MODES],
    }
}

/// Four resonators driven by the contact force: the beater rings, not only ticks. Harder beaters
/// ring higher and brighter, velocity lengthens and strengthens the ring.
#[derive(Clone)]
pub struct BodyRing {
    on: bool,
    c1: [f64; RING_MODES],
    c2: [f64; RING_MODES],
    b: [f64; RING_MODES],
    y1: [f64; RING_MODES],
    y2: [f64; RING_MODES],
}

impl BodyRing {
    pub const OFF: BodyRing = BodyRing {
        on: false,
        c1: [0.0; RING_MODES],
        c2: [0.0; RING_MODES],
        b: [0.0; RING_MODES],
        y1: [0.0; RING_MODES],
        y2: [0.0; RING_MODES],
    };

    pub fn new(kind: BeaterKind, hardness: f64, velocity: f64, sr: f64) -> BodyRing {
        if matches!(kind, BeaterKind::None | BeaterKind::Brush) {
            return BodyRing::OFF;
        }
        let v = clamp_vel(velocity);
        let mut r = BodyRing::OFF;
        r.on = true;
        for (i, (f, t60, g)) in ring_modes(kind).into_iter().enumerate() {
            let f = (f * pow(2.0, hardness - 0.5) * (0.9 + 0.2 * v)).min(0.45 * sr);
            let w = TAU * f / sr;
            let rad = decay_mul(t60 * (0.6 + 0.8 * v), sr);
            r.c1[i] = 2.0 * rad * cos(w);
            r.c2[i] = rad * rad;
            r.b[i] = g * sin(w) * (0.4 + 0.6 * v);
        }
        r
    }

    /// Still ringing audibly (the voice must outlive its elements while this holds).
    pub fn alive(&self) -> bool {
        self.on
            && self
                .y1
                .iter()
                .zip(&self.y2)
                .any(|(a, b)| a.abs() > 1e-6 || b.abs() > 1e-6)
    }

    #[inline]
    pub fn tick(&mut self, x: f64) -> f64 {
        if !self.on {
            return 0.0;
        }
        let mut s = 0.0;
        for i in 0..RING_MODES {
            let y = self.c1[i] * self.y1[i] - self.c2[i] * self.y2[i] + self.b[i] * x;
            self.y2[i] = self.y1[i];
            self.y1[i] = crate::util::flush(y);
            s += y;
        }
        s
    }
}
