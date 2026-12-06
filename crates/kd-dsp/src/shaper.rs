//! Per-element waveshaper: wavefolder, bit crusher, sample-rate reducer, asymmetric drive.
//!
//! Applied to an element's normalised source (about ±1) before its gain, so `amount` means the
//! same thing whatever the element's level. `amount` is 0..1; 0 is transparent for every kind
//! except `Asym`, which is a gentle saturator at 0.
use libm::{floor, pow, rint, tanh};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum ShapeKind {
    Off = 0,
    /// Triangle wavefolder, pre-gain 1..8.
    Fold = 1,
    /// Bit depth 16 .. 2 bits.
    Crush = 2,
    /// Sample-and-hold every 1 .. 32 samples (sample-rate reduction, aliasing on purpose).
    Decimate = 3,
    /// Biased tanh: even harmonics; gain 1..10, bias 0..0.3.
    Asym = 4,
}

pub const SHAPE_KINDS: [&str; 5] = ["off", "fold", "crush", "decimate", "asym"];

impl ShapeKind {
    pub fn from_index(i: usize) -> ShapeKind {
        match i {
            1 => ShapeKind::Fold,
            2 => ShapeKind::Crush,
            3 => ShapeKind::Decimate,
            4 => ShapeKind::Asym,
            _ => ShapeKind::Off,
        }
    }
}

/// Settings stored in a patch element.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shape {
    pub kind: ShapeKind,
    pub amount: f64,
}

impl Shape {
    pub const OFF: Shape = Shape {
        kind: ShapeKind::Off,
        amount: 0.0,
    };
}

/// Running shaper (the decimator keeps state).
#[derive(Clone, Copy)]
pub struct Shaper {
    kind: ShapeKind,
    a: f64,
    b: f64,
    c: f64,
    hold: f64,
    phase: f64,
}

/// Triangle fold into [-1, 1]: identity inside, mirrored outside.
#[inline]
pub fn fold(x: f64) -> f64 {
    let t = x + 1.0;
    let m = t - 4.0 * floor(t / 4.0);
    1.0 - (m - 2.0).abs()
}

impl Shaper {
    pub const OFF: Shaper = Shaper {
        kind: ShapeKind::Off,
        a: 0.0,
        b: 0.0,
        c: 0.0,
        hold: 0.0,
        phase: 1.0,
    };

    pub fn new(s: Shape) -> Shaper {
        let amt = s.amount.clamp(0.0, 1.0);
        let mut sh = Shaper {
            kind: s.kind,
            ..Shaper::OFF
        };
        match s.kind {
            ShapeKind::Off => {}
            ShapeKind::Fold => sh.a = 1.0 + 7.0 * amt,
            ShapeKind::Crush => sh.a = pow(2.0, 15.0 - 14.0 * amt), // 16 bits .. 2 bits
            ShapeKind::Decimate => sh.a = 1.0 / (1.0 + 31.0 * amt),
            ShapeKind::Asym => {
                let (g, b) = (1.0 + 9.0 * amt, 0.3 * amt);
                sh.a = g;
                sh.b = b;
                // normalise so +1 in gives +1 out
                sh.c = 1.0 / (tanh(g * (1.0 + b)) - tanh(g * b));
            }
        }
        sh
    }

    #[inline]
    pub fn tick(&mut self, x: f64) -> f64 {
        match self.kind {
            ShapeKind::Off => x,
            ShapeKind::Fold => {
                let y = x * self.a;
                if y.abs() <= 1.0 {
                    y
                } else {
                    fold(y)
                }
            }
            ShapeKind::Crush => rint(x * self.a) / self.a,
            ShapeKind::Decimate => {
                self.phase += self.a;
                if self.phase >= 1.0 {
                    self.phase -= 1.0;
                    self.hold = x;
                }
                self.hold
            }
            ShapeKind::Asym => (tanh(self.a * (x + self.b)) - tanh(self.a * self.b)) * self.c,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_amount_is_transparent_except_asym() {
        for k in [ShapeKind::Off, ShapeKind::Fold, ShapeKind::Decimate] {
            let mut s = Shaper::new(Shape {
                kind: k,
                amount: 0.0,
            });
            for i in 0..100 {
                let x = (i as f64 * 0.37).sin() * 0.9;
                assert_eq!(s.tick(x), x, "{k:?}");
            }
        }
        let mut c = Shaper::new(Shape {
            kind: ShapeKind::Crush,
            amount: 0.0,
        });
        assert!((c.tick(0.123456) - 0.123456).abs() < 1.0 / 32768.0);
    }

    #[test]
    fn fold_mirrors_and_stays_bounded() {
        assert_eq!(fold(0.5), 0.5);
        assert!((fold(1.5) - 0.5).abs() < 1e-12);
        assert!((fold(-1.5) + 0.5).abs() < 1e-12);
        assert!((fold(3.0) + 1.0).abs() < 1e-12);
        for i in -400..400 {
            assert!(fold(i as f64 * 0.05).abs() <= 1.0 + 1e-12);
        }
    }

    #[test]
    fn crush_quantises_and_decimate_holds() {
        let mut c = Shaper::new(Shape {
            kind: ShapeKind::Crush,
            amount: 1.0,
        }); // 2 bits: step 0.5
        assert_eq!(c.tick(0.3), 0.5);
        assert_eq!(c.tick(0.2), 0.0);
        let mut d = Shaper::new(Shape {
            kind: ShapeKind::Decimate,
            amount: 3.0 / 31.0,
        }); // hold every 4 samples
        let out: [f64; 8] = core::array::from_fn(|i| d.tick(i as f64));
        assert_eq!(out, [0.0, 0.0, 0.0, 3.0, 3.0, 3.0, 3.0, 7.0]);
    }

    #[test]
    fn asym_maps_unit_to_unit_and_adds_even_harmonics() {
        let mut a = Shaper::new(Shape {
            kind: ShapeKind::Asym,
            amount: 0.7,
        });
        assert!((a.tick(1.0) - 1.0).abs() < 1e-12);
        assert!(a.tick(0.0).abs() < 1e-12);
        let (p, n) = (a.tick(0.5), a.tick(-0.5));
        assert!((p + n).abs() > 0.01, "asymmetric: {p} vs {n}");
    }
}
