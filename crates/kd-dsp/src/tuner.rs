//! A subtle tuned comb: a short feedback delay that gives noisy or broken sounds a pitch.
//! Off by default. One [`Tuner`] processes one channel.
use libm::{exp, fabs, pow};

const LEN: usize = 1 << 12;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TuneSettings {
    /// How much of the comb is blended in, 0 (off) .. 1. Even 1 keeps a third of the dry sound.
    pub amount: f64,
    /// Pitch as a MIDI note number, 24 (C1) .. 84 (C6).
    pub note: f64,
    /// How long the pitch rings, 0..1.
    pub ring: f64,
}

impl TuneSettings {
    pub const OFF: TuneSettings = TuneSettings {
        amount: 0.0,
        note: 45.0,
        ring: 0.5,
    };

    pub fn clamped(self) -> TuneSettings {
        TuneSettings {
            amount: self.amount.clamp(0.0, 1.0),
            note: self.note.clamp(24.0, 84.0),
            ring: self.ring.clamp(0.0, 1.0),
        }
    }
}

pub struct Tuner {
    buf: [f32; LEN],
    head: usize,
    low: f64,
}

impl Tuner {
    pub const fn new_const() -> Tuner {
        Tuner {
            buf: [0.0; LEN],
            head: 0,
            low: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.buf.fill(0.0);
        self.head = 0;
        self.low = 0.0;
    }

    /// One sample. Returns `x` unchanged at amount 0.
    pub fn tick(&mut self, set: &TuneSettings, x: f64, sr: f64) -> f64 {
        if set.amount <= 0.0 {
            return x;
        }
        let hz = 440.0 * pow(2.0, (set.note - 69.0) / 12.0);
        // the loop's low-pass delays by about 2/3 of a sample
        let period = (sr / hz - 0.67).clamp(2.0, (LEN - 2) as f64);
        let at = (self.head + LEN) as f64 - period;
        let i = at as usize;
        let f = at - i as f64;
        let a = f64::from(self.buf[i % LEN]);
        let delayed = a + f * (f64::from(self.buf[(i + 1) % LEN]) - a);
        self.low += (delayed - self.low) * 0.6;
        // feedback for a decay of 30 ms .. 1.2 s to -60 dB
        let t60 = 0.03 * pow(40.0, set.ring);
        let g = exp(-6.907755 / (t60 * hz));
        let mut y = x * (1.0 - g) + g * self.low;
        if fabs(y) < 1e-20 {
            y = 0.0;
        }
        self.buf[self.head] = y as f32;
        self.head = (self.head + 1) % LEN;
        // make up some of the level the narrow peaks lose on noise
        let wet = (y * (1.0 + 2.0 * g)).clamp(-1.0, 1.0);
        x + (wet - x) * 0.65 * set.amount
    }
}
