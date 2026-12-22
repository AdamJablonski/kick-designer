//! The organ's amplifier and rotary speaker, one for the whole instrument: a soft-clipping preamp,
//! then a crossover into a fast-turning horn and a slower drum, each heard by two microphones
//! (Doppler delay plus level change). The rotors take time to speed up and slow down.
use libm::{cos, exp, sin, tanh};

use crate::util::{flush, TAU};

const BUF: usize = 1024;
const CROSSOVER_HZ: f64 = 800.0;
/// Rotor speeds (Hz), slow and fast, and how long each takes to follow (s).
const HORN: (f64, f64, f64) = (0.8, 6.7, 0.8);
const DRUM: (f64, f64, f64) = (0.7, 5.8, 2.0);
/// Angle between the two microphones (radians).
const MIC: f64 = 1.9;

struct Rotor {
    rate: f64,
    phase: f64,
    buf: [f32; BUF],
}

impl Rotor {
    const fn new(rate: f64) -> Self {
        Rotor {
            rate,
            phase: 0.0,
            buf: [0.0; BUF],
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn tick(
        &mut self,
        x: f64,
        pos: usize,
        sr: f64,
        speed: (f64, f64, f64),
        fast: bool,
        swing_s: f64,
        am: f64,
    ) -> (f64, f64) {
        let target = if fast { speed.1 } else { speed.0 };
        self.rate += (target - self.rate) * (1.0 - exp(-1.0 / (speed.2 * sr)));
        self.phase += self.rate / sr;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        self.buf[pos] = flush(x) as f32;
        let mic = |offset: f64| {
            let a = TAU * self.phase + offset;
            let d = ((0.002 + swing_s * sin(a)) * sr).clamp(1.0, (BUF - 2) as f64);
            let i = d as usize;
            let f = d - i as f64;
            let at = |k: usize| self.buf[(pos + BUF - k) % BUF] as f64;
            (at(i) * (1.0 - f) + at(i + 1) * f) * (1.0 + am * cos(a))
        };
        (mic(0.0), mic(MIC))
    }
}

/// Settings come from the organ sound played last.
#[derive(Clone, Copy, Default)]
pub struct RotarySettings {
    /// Rotary speaker mix, 0 (bypass) .. 1.
    pub mix: f64,
    /// Fast rotor speed.
    pub fast: bool,
    /// Preamp drive, 0 (clean) .. 1.
    pub preamp: f64,
}

pub struct Rotary {
    horn: Rotor,
    drum: Rotor,
    low: f64,
    pos: usize,
}

impl Rotary {
    pub const fn new_const() -> Rotary {
        Rotary {
            horn: Rotor::new(HORN.0),
            drum: Rotor::new(DRUM.0),
            low: 0.0,
            pos: 0,
        }
    }

    pub fn reset(&mut self) {
        *self = Rotary::new_const();
    }

    /// One sample: the stereo organ bus in, what the microphones hear out.
    #[inline]
    pub fn tick(&mut self, l: f64, r: f64, sr: f64, s: RotarySettings) -> (f64, f64) {
        // tanh(k x) / k tends to x as k goes to 0, so a low setting is nearly clean
        let k = 4.0 * s.preamp.clamp(0.0, 1.0);
        let (l, r) = if k > 0.0 {
            (tanh(k * l) / k, tanh(k * r) / k)
        } else {
            (l, r)
        };
        let mid = 0.5 * (l + r);
        self.low = flush(self.low + (1.0 - exp(-TAU * CROSSOVER_HZ / sr)) * (mid - self.low));
        self.pos = (self.pos + 1) % BUF;
        let h = self
            .horn
            .tick(mid - self.low, self.pos, sr, HORN, s.fast, 0.00045, 0.35);
        let w = self
            .drum
            .tick(self.low, self.pos, sr, DRUM, s.fast, 0.00012, 0.2);
        let m = s.mix.clamp(0.0, 1.0);
        (
            (1.0 - m) * l + m * (h.0 + w.0),
            (1.0 - m) * r + m * (h.1 + w.1),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out(preamp: f64, x: f64) -> f64 {
        let s = RotarySettings {
            preamp,
            ..RotarySettings::default()
        };
        Rotary::new_const().tick(x, x, 48_000.0, s).0
    }

    #[test]
    fn preamp_starts_clean_and_grows_with_the_setting() {
        assert!((out(0.01, 1.0) - 1.0).abs() < 0.001);
        assert!(out(0.1, 1.0) > 0.9);
        assert!(out(0.5, 1.0) < 0.6);
        assert_eq!(out(0.0, 1.5), 1.5);
    }
}
