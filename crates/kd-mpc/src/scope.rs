//! The pictures of the last hit: its waveform before and after the effects, the sample math's
//! in-to-out curve. The MPC draws no audio itself, so each bar and dot is a read-only parameter.

use kd_engine::Probe;

/// Waveform bars.
pub const BARS: usize = 64;
/// Dots of the in-to-out curve.
pub const DOTS: usize = kd_engine::CURVE;
/// Heights a bar or dot can have.
pub const LEVELS: u8 = 32;
/// The finest bar, in frames; bars double in length as a long hit outgrows the screen.
const FINEST: usize = 128;
/// The longest a bar gets (64 bars of it are about 3 s at 44.1 kHz).
const COARSEST: usize = 2048;

pub struct Scope {
    wet: [f32; BARS],
    dry: [f32; BARS],
    len: usize,
    bar: usize,
    fill: usize,
    running: bool,
    heard: bool,
    since_shown: usize,
    /// What the screen shows: result, dry (0..LEVELS-1) and curve (0 = no dot, else 1..=LEVELS).
    pub shown_wet: [u8; BARS],
    pub shown_dry: [u8; BARS],
    pub shown_curve: [u8; DOTS],
}

impl Default for Scope {
    fn default() -> Self {
        Scope {
            wet: [0.0; BARS],
            dry: [0.0; BARS],
            len: FINEST,
            bar: 0,
            fill: 0,
            running: false,
            heard: false,
            since_shown: 0,
            shown_wet: [0; BARS],
            shown_dry: [0; BARS],
            shown_curve: [0; DOTS],
        }
    }
}

impl Scope {
    /// A new hit: start the pictures again.
    pub fn start(&mut self, probe: &mut Probe) {
        *probe = Probe::EMPTY;
        self.wet = [0.0; BARS];
        self.dry = [0.0; BARS];
        self.len = FINEST;
        self.bar = 0;
        self.fill = 0;
        self.since_shown = 0;
        self.running = true;
        self.heard = false;
    }

    /// Leave the picture as it is until the next hit.
    pub fn stop(&mut self) {
        self.running = false;
    }

    /// Take in one rendered piece (at most `FINEST` frames). True when the picture changed.
    pub fn feed(&mut self, l: &[f32], r: &[f32], probe: &mut Probe, sr: f64) -> bool {
        let dry = std::mem::take(&mut probe.dry_peak);
        if !self.running {
            return false;
        }
        let peak = l.iter().chain(r).fold(0.0f32, |m, v| m.max(v.abs()));
        self.wet[self.bar] = self.wet[self.bar].max(peak);
        self.dry[self.bar] = self.dry[self.bar].max(dry);
        self.heard |= peak > 0.01;
        self.fill += l.len();
        self.since_shown += l.len();
        if self.fill >= self.len {
            self.fill = 0;
            self.bar += 1;
            let silent = self.bar >= 8
                && self.heard
                && self.wet[self.bar - 4..self.bar].iter().all(|&v| v < 0.003);
            if silent {
                self.running = false;
            } else if self.bar == BARS {
                if self.len >= COARSEST {
                    self.running = false;
                } else {
                    // twice as long per bar: the picture so far moves into the left half
                    for i in 0..BARS / 2 {
                        self.wet[i] = self.wet[2 * i].max(self.wet[2 * i + 1]);
                        self.dry[i] = self.dry[2 * i].max(self.dry[2 * i + 1]);
                    }
                    self.wet[BARS / 2..].fill(0.0);
                    self.dry[BARS / 2..].fill(0.0);
                    self.bar = BARS / 2;
                    self.len *= 2;
                }
            }
        }
        // about twenty pictures a second, and the finished one
        if self.running && (self.since_shown as f64) < sr / 20.0 {
            return false;
        }
        self.since_shown = 0;
        self.publish(probe)
    }

    fn publish(&mut self, probe: &Probe) -> bool {
        let top = self
            .wet
            .iter()
            .chain(&self.dry)
            .fold(0.05f32, |m, &v| m.max(v));
        let level = |v: f32| ((v / top).clamp(0.0, 1.0) * f32::from(LEVELS - 1)).round() as u8;
        let wet = self.wet.map(level);
        let dry = self.dry.map(level);
        let curve = probe.curve.map(|y| {
            if y.is_nan() {
                0
            } else {
                1 + ((y.clamp(-1.0, 1.0) * 0.5 + 0.5) * f32::from(LEVELS - 1)).round() as u8
            }
        });
        let changed = wet != self.shown_wet || dry != self.shown_dry || curve != self.shown_curve;
        (self.shown_wet, self.shown_dry, self.shown_curve) = (wet, dry, curve);
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_hit_folds_into_the_screen_and_stops_in_silence() {
        let (mut s, mut p) = (Scope::default(), Probe::EMPTY);
        s.start(&mut p);
        let loud = [0.5f32; 128];
        for _ in 0..BARS * 2 {
            s.feed(&loud, &loud, &mut p, 44100.0);
        }
        assert_eq!(s.len, 2 * FINEST * 2);
        let quiet = [0.0f32; 128];
        for _ in 0..200 {
            s.feed(&quiet, &quiet, &mut p, 44100.0);
        }
        assert!(!s.running);
        assert_eq!(s.shown_wet[0], LEVELS - 1);
        assert_eq!(s.shown_wet[BARS - 1], 0);
    }
}
