//! An element can act as an LFO: its oscillator runs at `f_end x mult`, is not heard, and moves
//! parameters of a sounding voice through routes (the rows of the lab's mod table). Its pitch drop
//! (`ratio`, `tau_ms`) sweeps the LFO rate, its decay (`t60`) and gain set how far it swings, and
//! `delay_ms` / `dur_ms` set when. Each voice runs its own LFOs, restarted at every hit.
use crate::{Element, MAX_ELEMENTS};
use kd_dsp::{Hit, MAX_PARAMS};
use libm::{pow, rint, sin};

pub const MAX_ROUTES: usize = 32;
/// Samples between parameter updates (0.7 ms at 48 kHz).
pub(crate) const CTRL: usize = 32;
/// Parameters the engine acts on itself (see `TINE_TREM_HZ` in lib.rs).
const TINE_TREM_HZ: usize = 16;
const TINE_TREM: usize = 17;

/// One row: the LFO element `src` moves parameter `param` of element `dst` (-1 = its gain).
#[derive(Clone, Copy)]
pub struct Route {
    pub src: u8,
    pub dst: u8,
    pub param: i8,
    /// 0 linear, 1 squared (signed), 2 sine, 3 four steps (the mod table's curves).
    pub curve: u8,
    /// -1..1 of the parameter's range.
    pub depth: f64,
    pub lo: f64,
    pub hi: f64,
    pub log: bool,
}

impl Route {
    pub const OFF: Route = Route {
        src: 0,
        dst: 0,
        param: -1,
        curve: 0,
        depth: 0.0,
        lo: 0.0,
        hi: 1.0,
        log: false,
    };

    /// How far this row moves its target (in units of the range) at LFO value `k` (-1..1).
    fn offset(&self, k: f64) -> f64 {
        self.depth
            * match self.curve {
                1 => k * k.abs(),
                2 => sin(core::f64::consts::PI * k),
                3 => rint(k * 3.0) / 3.0,
                _ => k,
            }
    }

    /// `base` moved by `d` of the range. A base outside the range (a transposed pitch) stays where
    /// it is at `d = 0`.
    fn moved(&self, base: f64, d: f64) -> f64 {
        if d == 0.0 {
            return base;
        }
        let v = if self.log && self.lo > 0.0 {
            base * pow(self.hi / self.lo, d)
        } else {
            base + d * (self.hi - self.lo)
        };
        v.max(self.lo.min(base)).min(self.hi.max(base))
    }
}

/// The LFO part of a sound.
#[derive(Clone, Copy)]
pub struct LfoSet {
    /// Speed multiplier per element; 0 = a normal, audible element.
    pub mult: [f64; MAX_ELEMENTS],
    pub routes: [Route; MAX_ROUTES],
    pub n: usize,
}

impl LfoSet {
    pub const OFF: LfoSet = LfoSet {
        mult: [0.0; MAX_ELEMENTS],
        routes: [Route::OFF; MAX_ROUTES],
        n: 0,
    };
}

/// The source parameters of an element: an LFO runs at `f_end x mult` and has no noise click.
pub(crate) fn source_params(p: &[f64; MAX_PARAMS], mult: f64) -> [f64; MAX_PARAMS] {
    let mut q = *p;
    if mult > 0.0 {
        q[0] *= mult;
        q[4] = 0.0; // osc: click level
    }
    q
}

#[derive(Clone, Copy)]
pub(crate) struct LfoVoice {
    pub mult: [f64; MAX_ELEMENTS],
    routes: [Route; MAX_ROUTES],
    n: usize,
    /// Latest output of each LFO element, -1..1.
    pub value: [f64; MAX_ELEMENTS],
    /// Parameters and gain as struck, and as last applied.
    base: [[f64; MAX_PARAMS]; MAX_ELEMENTS],
    now: [[f64; MAX_PARAMS]; MAX_ELEMENTS],
    base_gain: [f64; MAX_ELEMENTS],
    pub gain_to: [f64; MAX_ELEMENTS],
    velocity: f64,
    drive_scale: f64,
}

impl LfoVoice {
    pub const IDLE: LfoVoice = LfoVoice {
        mult: [0.0; MAX_ELEMENTS],
        routes: [Route::OFF; MAX_ROUTES],
        n: 0,
        value: [0.0; MAX_ELEMENTS],
        base: [[0.0; MAX_PARAMS]; MAX_ELEMENTS],
        now: [[0.0; MAX_PARAMS]; MAX_ELEMENTS],
        base_gain: [0.0; MAX_ELEMENTS],
        gain_to: [0.0; MAX_ELEMENTS],
        velocity: 0.0,
        drive_scale: 1.0,
    };

    /// Whether any element of this voice is an LFO.
    pub fn active(&self) -> bool {
        self.mult.iter().any(|&m| m > 0.0)
    }

    pub fn start(
        &mut self,
        set: &LfoSet,
        patch: &[Element; MAX_ELEMENTS],
        velocity: f64,
        drive_scale: f64,
    ) {
        for (e, el) in patch.iter().enumerate() {
            self.mult[e] = if el.enabled { set.mult[e] } else { 0.0 };
        }
        self.n = 0;
        if !self.active() {
            return;
        }
        // keep only rows from a running LFO to a running element
        for r in set.routes.iter().take(set.n.min(MAX_ROUTES)) {
            let (s, d) = (r.src as usize, r.dst as usize);
            if s < MAX_ELEMENTS
                && d < MAX_ELEMENTS
                && self.mult[s] > 0.0
                && patch[d].enabled
                && r.param < MAX_PARAMS as i8
            {
                self.routes[self.n] = *r;
                self.n += 1;
            }
        }
        self.value = [0.0; MAX_ELEMENTS];
        for (e, el) in patch.iter().enumerate() {
            self.base[e] = el.params;
            self.now[e] = el.params;
            let gain = el.gain * if self.mult[e] > 0.0 { 1.0 } else { velocity };
            self.base_gain[e] = gain;
            self.gain_to[e] = gain;
        }
        self.velocity = velocity;
        self.drive_scale = drive_scale;
    }

    /// Move every routed parameter to where the LFOs are now.
    pub fn apply(
        &mut self,
        hits: &mut [Option<Hit>; MAX_ELEMENTS],
        trem_hz: &mut [f64; MAX_ELEMENTS],
        trem: &mut [f64; MAX_ELEMENTS],
    ) {
        for (dst, hit) in hits.iter_mut().enumerate() {
            let routes = &self.routes[..self.n];
            if !routes.iter().any(|r| r.dst as usize == dst) {
                continue;
            }
            let mut p = self.base[dst];
            let mut gain = 0.0;
            for r in routes.iter().filter(|r| r.dst as usize == dst) {
                let d = r.offset(self.value[r.src as usize]);
                match usize::try_from(r.param) {
                    Ok(k) => p[k] = r.moved(p[k], d),
                    Err(_) => gain += d,
                }
            }
            self.gain_to[dst] = self.base_gain[dst] * pow(2.0, 2.0 * gain);
            if p == self.now[dst] {
                continue;
            }
            self.now[dst] = p;
            if let Some(h) = hit.as_mut() {
                let mult = self.mult[dst];
                let scale = if mult > 0.0 { 1.0 } else { self.drive_scale };
                h.retune(&source_params(&p, mult), self.velocity, scale);
                // a tine's tremolo is run by the engine, not by its source
                if h.is_tine() {
                    trem_hz[dst] = p[TINE_TREM_HZ];
                    trem[dst] = p[TINE_TREM].clamp(0.0, 1.0);
                }
            }
        }
    }

    /// Smooth gain steps between updates.
    #[inline]
    pub fn glide(&self, gain: &mut [f64; MAX_ELEMENTS]) {
        for (g, to) in gain.iter_mut().zip(self.gain_to) {
            *g += (to - *g) * 0.1;
        }
    }
}
