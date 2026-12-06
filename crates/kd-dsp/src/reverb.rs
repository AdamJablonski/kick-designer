//! Feedback-delay-network reverb: pre-delay, four Schroeder all-pass diffusers, eight delay lines
//! mixed by an orthonormal Hadamard matrix, one-pole damping in the loop. Mono, allocation-free
//! (fixed buffers sized for sample rates up to 96 kHz).
//!
//! `time` is the broadband RT60 when `damp = 0`; damping shortens the high-frequency tail, which is
//! what makes the default hall sound like a hall. The wet level is normalised so that a given mix
//! sounds equally loud for any decay time.
use libm::{pow, rint, sqrt};

pub const LINES: usize = 8;
const LMAX: usize = 8192;
const PDMAX: usize = 4800;
const AP: usize = 4;
const APMAX: usize = 2048;
const AP_G: f64 = 0.6;
/// 1/sqrt(8): orthonormal Hadamard scaling.
const H: f64 = 0.353_553_390_593_273_8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum ReverbKind {
    Off = 0,
    Room = 1,
    Hall = 2,
    Plate = 3,
}

pub const REVERBS: [ReverbKind; 4] = [
    ReverbKind::Off,
    ReverbKind::Room,
    ReverbKind::Hall,
    ReverbKind::Plate,
];

impl ReverbKind {
    pub fn from_index(i: usize) -> ReverbKind {
        REVERBS.get(i).copied().unwrap_or(ReverbKind::Off)
    }
    pub fn name(self) -> &'static str {
        ["off", "room", "hall", "plate"][self as usize]
    }
    /// Typical decay time in seconds (the lab's default for each type; hall is 4 s).
    pub fn default_time(self) -> f64 {
        match self {
            ReverbKind::Room => 0.8,
            ReverbKind::Hall => 4.0,
            ReverbKind::Plate => 2.0,
            ReverbKind::Off => 0.0,
        }
    }
    fn lines_ms(self) -> [f64; LINES] {
        match self {
            ReverbKind::Hall => [41.0, 47.0, 53.0, 59.0, 67.0, 71.0, 79.0, 83.0],
            ReverbKind::Room => [7.0, 9.0, 11.0, 13.0, 15.0, 17.0, 19.0, 23.0],
            _ => [12.0, 15.0, 18.0, 21.0, 25.0, 29.0, 33.0, 37.0],
        }
    }
    fn ap_ms(self) -> [f64; AP] {
        match self {
            ReverbKind::Hall => [4.7, 7.3, 11.1, 16.9],
            ReverbKind::Room => [2.3, 3.7, 5.9, 8.1],
            _ => [3.1, 5.3, 8.9, 13.1],
        }
    }
    /// Wet-level constant so each type's impulse response has about unit energy at its default
    /// time (`wet_scale = wet_norm / sqrt(time)`); calibrated in `tests/reverb.rs`.
    fn wet_norm(self) -> f64 {
        match self {
            ReverbKind::Hall => 1.027,
            ReverbKind::Room => 0.483,
            _ => 0.627,
        }
    }
    fn predelay_ms(self) -> f64 {
        match self {
            ReverbKind::Hall => 20.0,
            ReverbKind::Room => 4.0,
            _ => 0.0,
        }
    }
}

fn next_prime(mut n: usize) -> usize {
    n = n.max(3);
    loop {
        if n % 2 == 1
            && (3..)
                .step_by(2)
                .take_while(|d| d * d <= n)
                .all(|d| !n.is_multiple_of(d))
        {
            return n;
        }
        n += 1;
    }
}

#[derive(Clone, Copy)]
pub struct ReverbSettings {
    pub kind: ReverbKind,
    /// Decay time (RT60, seconds).
    pub time: f64,
    /// Wet level relative to a normalised wet signal (0.04 is "slight").
    pub mix: f64,
    /// 0 = bright tail .. 1 = very dark tail.
    pub damp: f64,
}

impl ReverbSettings {
    pub const OFF: ReverbSettings = ReverbSettings {
        kind: ReverbKind::Off,
        time: 4.0,
        mix: 0.0,
        damp: 0.4,
    };
}

pub struct Reverb {
    kind: ReverbKind,
    sr: f64,
    time: f64,
    damp: f64,
    len: [usize; LINES],
    pos: [usize; LINES],
    lp: [f64; LINES],
    g: [f64; LINES],
    d: f64,
    line: [[f32; LMAX]; LINES],
    ap_len: [usize; AP],
    ap_pos: [usize; AP],
    ap: [[f32; APMAX]; AP],
    pd_len: usize,
    pd_pos: usize,
    pd: [f32; PDMAX],
    wet_scale: f64,
}

#[inline]
fn flush(x: f64) -> f32 {
    if x.abs() < 1e-15 {
        0.0
    } else {
        x as f32
    }
}

impl Reverb {
    pub const fn new_const() -> Reverb {
        Reverb {
            kind: ReverbKind::Off,
            sr: 0.0,
            time: 0.0,
            damp: -1.0,
            len: [2; LINES],
            pos: [0; LINES],
            lp: [0.0; LINES],
            g: [0.0; LINES],
            d: 0.0,
            line: [[0.0; LMAX]; LINES],
            ap_len: [2; AP],
            ap_pos: [0; AP],
            ap: [[0.0; APMAX]; AP],
            pd_len: 0,
            pd_pos: 0,
            pd: [0.0; PDMAX],
            wet_scale: 0.0,
        }
    }

    /// Silence the tail (state only; settings are kept).
    pub fn reset(&mut self) {
        for l in self.line.iter_mut() {
            l.fill(0.0);
        }
        for a in self.ap.iter_mut() {
            a.fill(0.0);
        }
        self.pd.fill(0.0);
        self.lp = [0.0; LINES];
        self.pos = [0; LINES];
        self.ap_pos = [0; AP];
        self.pd_pos = 0;
    }

    /// Apply settings. Changing type or sample rate rebuilds (and clears) the delay lines;
    /// changing time or damping only updates gains, so it is click-free.
    pub fn configure(&mut self, s: ReverbSettings, sr: f64) {
        if s.kind != self.kind || sr != self.sr {
            self.kind = s.kind;
            self.sr = sr;
            self.reset();
            if s.kind != ReverbKind::Off {
                let ms = s.kind.lines_ms();
                for (len, m) in self.len.iter_mut().zip(ms) {
                    *len = next_prime(rint(m * 1e-3 * sr) as usize).min(LMAX - 1);
                }
                let am = s.kind.ap_ms();
                for (len, m) in self.ap_len.iter_mut().zip(am) {
                    *len = next_prime(rint(m * 1e-3 * sr) as usize).min(APMAX - 1);
                }
                self.pd_len = (rint(s.kind.predelay_ms() * 1e-3 * sr) as usize).min(PDMAX - 1);
            }
            self.time = -1.0;
            self.damp = -1.0;
        }
        if s.kind == ReverbKind::Off {
            return;
        }
        if s.time != self.time || s.damp != self.damp {
            self.time = s.time;
            self.damp = s.damp;
            let t = s.time.max(0.05);
            for i in 0..LINES {
                self.g[i] = pow(10.0, -3.0 * self.len[i] as f64 / (t * sr));
            }
            self.d = s.damp.clamp(0.0, 0.98);
            self.wet_scale = s.kind.wet_norm() / sqrt(t);
        }
    }

    /// One sample of normalised wet signal for input `x`.
    #[inline]
    pub fn tick(&mut self, x: f64) -> f64 {
        self.tick_mid_side(x).0
    }

    /// Stereo wet output `(left, right)`. `(left + right) / 2` equals [`Reverb::tick`]'s mono
    /// output; the side signal is a second, orthogonal combination of the delay lines.
    pub fn tick_stereo(&mut self, x: f64) -> (f64, f64) {
        let (m, s) = self.tick_mid_side(x);
        (m + s, m - s)
    }

    fn tick_mid_side(&mut self, x: f64) -> (f64, f64) {
        if self.kind == ReverbKind::Off {
            return (0.0, 0.0);
        }
        // pre-delay
        let mut v = x;
        if self.pd_len > 0 {
            let old = self.pd[self.pd_pos] as f64;
            self.pd[self.pd_pos] = flush(x);
            self.pd_pos += 1;
            if self.pd_pos >= self.pd_len {
                self.pd_pos = 0;
            }
            v = old;
        }
        // diffusion
        for i in 0..AP {
            let z = self.ap[i][self.ap_pos[i]] as f64;
            let y = -AP_G * v + z;
            self.ap[i][self.ap_pos[i]] = flush(v + AP_G * y);
            self.ap_pos[i] += 1;
            if self.ap_pos[i] >= self.ap_len[i] {
                self.ap_pos[i] = 0;
            }
            v = y;
        }
        // read, damp, decay
        let mut r = [0.0f64; LINES];
        for (i, ri) in r.iter_mut().enumerate() {
            let raw = self.line[i][self.pos[i]] as f64;
            self.lp[i] = (1.0 - self.d) * raw + self.d * self.lp[i];
            *ri = self.lp[i] * self.g[i];
        }
        let out: f64 = r
            .iter()
            .enumerate()
            .map(|(i, x)| if i % 2 == 0 { *x } else { -*x })
            .sum();
        // side: sign pattern + + - - + + - -, orthogonal to the mid pattern + - + - ...
        let side: f64 = r
            .iter()
            .enumerate()
            .map(|(i, x)| if (i / 2) % 2 == 0 { *x } else { -*x })
            .sum();
        // 8-point Walsh-Hadamard (orthonormal)
        let mut step = 1;
        while step < LINES {
            for j in (0..LINES).step_by(step * 2) {
                for k in j..j + step {
                    let (a, b) = (r[k], r[k + step]);
                    r[k] = a + b;
                    r[k + step] = a - b;
                }
            }
            step *= 2;
        }
        const SIGN: [f64; LINES] = [1.0, 1.0, -1.0, 1.0, -1.0, -1.0, 1.0, -1.0];
        for i in 0..LINES {
            let p = self.pos[i];
            self.line[i][p] = flush(r[i] * H + v * SIGN[i] * H);
            self.pos[i] += 1;
            if self.pos[i] >= self.len[i] {
                self.pos[i] = 0;
            }
        }
        (out * self.wet_scale, side * self.wet_scale)
    }
}
