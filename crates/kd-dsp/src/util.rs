use libm::{cos, exp, pow, sin, tanh};

pub const TAU: f64 = core::f64::consts::TAU;

/// Below this a decaying state is set to exactly 0 (-400 dB, far below audibility). Without it,
/// envelopes and filter states decay into denormal numbers, which are many times slower on x86
/// (also in WebAssembly in the browser, where flush-to-zero cannot be switched on).
pub const TINY: f64 = 1e-20;

/// `x *= mul` for a positive decaying envelope, snapped to 0 once it is inaudible.
#[inline]
pub fn decay(x: &mut f64, mul: f64) {
    *x *= mul;
    if *x < TINY {
        *x = 0.0;
    }
}

/// A filter state snapped to 0 once it is inaudible.
#[inline]
pub fn flush(x: f64) -> f64 {
    if x.abs() < TINY {
        0.0
    } else {
        x
    }
}

/// Per-sample multiplier giving a 60 dB fall in `t60` seconds.
#[inline]
pub fn decay_mul(t60: f64, sr: f64) -> f64 {
    pow(10.0, -3.0 / (t60 * sr))
}

#[inline]
pub fn soft_drive(x: f64, drive: f64) -> f64 {
    tanh(drive * x) / tanh(drive)
}

/// xorshift64* with a Box-Muller-free Gaussian (sum of 12 uniforms). Deterministic.
#[derive(Clone)]
pub struct Rng(u64);

impl Rng {
    pub const fn new(seed: u64) -> Self {
        Rng(seed | 1)
    }
    #[inline]
    pub fn next_u32(&mut self) -> u32 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545F4914F6CDD1D) >> 32) as u32
    }
    #[inline]
    pub fn uniform(&mut self) -> f64 {
        self.next_u32() as f64 / 4294967296.0
    }
    #[inline]
    pub fn gauss(&mut self) -> f64 {
        let mut s = 0.0;
        for _ in 0..12 {
            s += self.uniform();
        }
        s - 6.0
    }
}

/// Second-order Butterworth high-pass (RBJ form), direct form II transposed.
#[derive(Clone, Default)]
pub struct HighPass {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl HighPass {
    pub fn new(fc: f64, sr: f64) -> Self {
        let fc = if fc > 0.45 * sr { 0.45 * sr } else { fc };
        let w0 = TAU * fc / sr;
        let alpha = sin(w0) / (2.0 * core::f64::consts::FRAC_1_SQRT_2);
        let c = cos(w0);
        let a0 = 1.0 + alpha;
        HighPass {
            b0: (1.0 + c) / 2.0 / a0,
            b1: -(1.0 + c) / a0,
            b2: (1.0 + c) / 2.0 / a0,
            a1: -2.0 * c / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }
    #[inline]
    pub fn tick(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = flush(self.b1 * x - self.a1 * y + self.z2);
        self.z2 = flush(self.b2 * x - self.a2 * y);
        y
    }
}

/// High-passed noise burst with exponential decay (attack "click").
#[derive(Clone)]
pub struct Click {
    level: f64,
    env: f64,
    mul: f64,
    rng: Rng,
    hp: HighPass,
}

impl Click {
    pub fn off() -> Self {
        Click {
            level: 0.0,
            env: 0.0,
            mul: 0.0,
            rng: Rng::new(1),
            hp: HighPass::default(),
        }
    }
    pub fn new(level: f64, t60_ms: f64, hp_hz: f64, sr: f64, seed: u64) -> Self {
        if level <= 0.0 {
            return Self::off();
        }
        Click {
            level,
            env: 1.0,
            mul: decay_mul(t60_ms * 1e-3, sr),
            rng: Rng::new(seed),
            hp: HighPass::new(hp_hz, sr),
        }
    }
    #[inline]
    pub fn tick(&mut self) -> f64 {
        if self.level <= 0.0 {
            return 0.0;
        }
        let y = self.level * self.hp.tick(self.rng.gauss() * self.env);
        self.env *= self.mul;
        if self.env < 1e-7 {
            self.level = 0.0; // -140 dB: the burst is over; stop generating noise
        }
        y
    }
}

#[inline]
pub fn exp_neg(x: f64) -> f64 {
    exp(-x)
}
