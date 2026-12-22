//! Granular smear on the master bus: the last moments of the engine's own output are kept in a ring
//! buffer, and short windowed grains replay slices of it. No samples are involved. Allocation-free.
//!
//! `amount` 0 adds nothing, so the engine stays bit-identical; the history is still recorded, so the
//! effect has material as soon as it is turned up.
use libm::{log, pow, sqrt};

/// History length in frames: 2.7 s at 48 kHz, 1.4 s at 96 kHz (longer reaches are clamped).
const LEN: usize = 1 << 17;
const MASK: usize = LEN - 1;
pub const MAX_GRAINS: usize = 64;
/// Samples above this level count as "sound" for freeze.
const AUDIBLE: f32 = 0.02;
/// Freeze engages only once this much audible sound has been recorded.
const MIN_HELD_S: f64 = 0.05;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct GrainSettings {
    /// Level of the grains added to the dry sound, 0..1.
    pub amount: f64,
    /// Grain length, 20..500 ms (each grain varies by ±30 %).
    pub size_ms: f64,
    /// Grains started per second, 5..100.
    pub density: f64,
    /// How far back a grain may reach (the smear), 0..1500 ms.
    pub spray_ms: f64,
    /// Random detune of each grain, 0..100 cents.
    pub jitter_ct: f64,
    /// Share of grains played backwards, 0..1.
    pub reverse: f64,
    /// Share of grains played an octave up, 0..1.
    pub octave: f64,
    /// Hold the last audible moment: stop recording and keep playing it.
    pub freeze: bool,
}

impl GrainSettings {
    pub const OFF: GrainSettings = GrainSettings {
        amount: 0.0,
        size_ms: 90.0,
        density: 45.0,
        spray_ms: 120.0,
        jitter_ct: 8.0,
        reverse: 0.0,
        octave: 0.0,
        freeze: false,
    };

    /// Every value forced into its range.
    pub fn clamped(self) -> GrainSettings {
        GrainSettings {
            amount: self.amount.clamp(0.0, 1.0),
            size_ms: self.size_ms.clamp(20.0, 500.0),
            density: self.density.clamp(5.0, 100.0),
            spray_ms: self.spray_ms.clamp(0.0, 1500.0),
            jitter_ct: self.jitter_ct.clamp(0.0, 100.0),
            reverse: self.reverse.clamp(0.0, 1.0),
            octave: self.octave.clamp(0.0, 1.0),
            freeze: self.freeze,
        }
    }
}

#[derive(Clone, Copy)]
struct Grain {
    /// Read position in the ring, and its step per sample (negative = backwards).
    pos: f64,
    rate: f64,
    age: u32,
    /// 0 = free.
    len: u32,
    left: f32,
    right: f32,
}

const IDLE: Grain = Grain {
    pos: 0.0,
    rate: 1.0,
    age: 0,
    len: 0,
    left: 0.0,
    right: 0.0,
};

pub struct Granular {
    buf: [[f32; 2]; LEN],
    head: usize,
    grains: [Grain; MAX_GRAINS],
    /// Samples until the next grain starts.
    wait: f64,
    rng: u64,
    /// Audible samples recorded so far (saturating), and where the last one is.
    heard: u32,
    last_loud: usize,
    frozen: bool,
    anchor: usize,
    /// Grains may be sounding.
    running: bool,
}

impl Granular {
    pub const fn new_const() -> Granular {
        Granular {
            buf: [[0.0; 2]; LEN],
            head: 0,
            grains: [IDLE; MAX_GRAINS],
            wait: 0.0,
            rng: 1,
            heard: 0,
            last_loud: 0,
            frozen: false,
            anchor: 0,
            running: false,
        }
    }

    /// Forget the history and every grain.
    pub fn reset(&mut self) {
        self.buf.fill([0.0; 2]);
        self.grains = [IDLE; MAX_GRAINS];
        self.head = 0;
        self.wait = 0.0;
        self.rng = 1;
        self.heard = 0;
        self.last_loud = 0;
        self.frozen = false;
        self.anchor = 0;
        self.running = false;
    }

    /// Uniform in [0, 1).
    fn random(&mut self) -> f64 {
        self.rng = self
            .rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.rng >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Record one stereo sample of the dry sound and return the grains to add to it.
    pub fn tick(&mut self, set: &GrainSettings, l: f32, r: f32, sr: f64) -> (f64, f64) {
        if !set.freeze {
            self.frozen = false;
        } else if !self.frozen && self.heard as f64 >= MIN_HELD_S * sr {
            self.frozen = true;
            self.anchor = (self.last_loud + 1) & MASK;
        }
        if !self.frozen {
            self.buf[self.head] = [l, r];
            if l.abs() > AUDIBLE || r.abs() > AUDIBLE {
                self.heard = self.heard.saturating_add(1);
                self.last_loud = self.head;
            }
            self.head = (self.head + 1) & MASK;
        }
        if set.amount <= 0.0 {
            if self.running {
                self.running = false;
                self.wait = 0.0;
                self.grains = [IDLE; MAX_GRAINS];
            }
            return (0.0, 0.0);
        }
        self.running = true;
        if self.wait <= 0.0 {
            self.spawn(set, sr);
            // Poisson arrivals: irregular timing keeps the cloud from buzzing at the grain rate
            self.wait += (-log(1.0 - self.random()) * sr / set.density).max(1.0);
        }
        self.wait -= 1.0;

        let (mut ol, mut or) = (0.0f32, 0.0f32);
        for g in self.grains.iter_mut().filter(|g| g.len > 0) {
            let t = (g.age as f32 + 0.5) / g.len as f32;
            let w = 4.0 * t * (1.0 - t);
            let w = w * w; // close to a Hann window, without the cosine
            let i = g.pos as usize;
            let f = (g.pos - i as f64) as f32;
            let (a, b) = (self.buf[i & MASK], self.buf[(i + 1) & MASK]);
            ol += w * g.left * (a[0] + f * (b[0] - a[0]));
            or += w * g.right * (a[1] + f * (b[1] - a[1]));
            g.pos += g.rate;
            if g.pos < 0.0 {
                g.pos += LEN as f64;
            } else if g.pos >= LEN as f64 {
                g.pos -= LEN as f64;
            }
            g.age += 1;
            if g.age >= g.len {
                g.len = 0;
            }
        }
        // overlapping grains add up roughly in power
        let overlap = set.density * set.size_ms * 1e-3;
        let gain = set.amount * 1.6 / sqrt(overlap.max(1.0));
        (gain * ol as f64, gain * or as f64)
    }

    fn spawn(&mut self, set: &GrainSettings, sr: f64) {
        let Some(slot) = self.grains.iter().position(|g| g.len == 0) else {
            return;
        };
        let mut len = set.size_ms * 1e-3 * sr * (0.7 + 0.6 * self.random());
        let mut rate = pow(2.0, set.jitter_ct * (2.0 * self.random() - 1.0) / 1200.0);
        if self.random() < set.octave {
            rate *= 2.0;
        }
        let reverse = self.random() < set.reverse;
        // the whole grain must fit in the history, whatever its direction
        len = len.min((LEN as f64 - 8.0) / (2.0 * (rate + 1.0)));
        // how far behind the write point it has to start so that it never reads past it
        let near = 2.0
            + if reverse {
                0.0
            } else if self.frozen {
                rate * len
            } else {
                (rate - 1.0).max(0.0) * len
            };
        let far = LEN as f64 - 4.0 - (rate + 1.0) * len;
        let back = (near + self.random() * set.spray_ms * 1e-3 * sr).min(far.max(near));
        let end = if self.frozen { self.anchor } else { self.head };
        let mut pos = end as f64 - back;
        if pos < 0.0 {
            pos += LEN as f64;
        }
        let pan = 0.9 * (2.0 * self.random() - 1.0);
        self.grains[slot] = Grain {
            pos,
            rate: if reverse { -rate } else { rate },
            age: 0,
            len: len.max(2.0) as u32,
            left: (1.0 - pan).min(1.0) as f32,
            right: (1.0 + pan).min(1.0) as f32,
        };
    }
}
