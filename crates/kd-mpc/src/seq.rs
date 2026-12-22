//! The lab's sequencer model (web/src/seq.ts) in fixed-size form, and rhythm capture
//! (web/src/capture.ts, with the tempo taken from the MPC).
use crate::sound::Locks;

pub const STEPS: usize = 16;
pub const PATTERNS: usize = 4;
pub const CHAIN: usize = 8;
pub const CHORD: usize = 3;
/// "No note" in a chord slot.
pub const NO_NOTE: i8 = i8::MIN;

#[derive(Clone, Copy)]
pub struct Step {
    pub on: bool,
    pub note: i8,
    pub vel: f64,
    pub prob: f64,
    pub ratchet: u8,
    pub nudge: f64,
    pub morph: bool,
    pub ghost: bool,
    pub chord: [i8; CHORD],
    pub locks: Locks,
}

impl Step {
    pub const OFF: Step = Step {
        on: false,
        note: 0,
        vel: 0.9,
        prob: 1.0,
        ratchet: 1,
        nudge: 0.0,
        morph: false,
        ghost: false,
        chord: [NO_NOTE; CHORD],
        locks: Locks::NONE,
    };
}

pub type Pattern = [Step; STEPS];

#[derive(Clone, Copy)]
pub struct Seq {
    pub patterns: [Pattern; PATTERNS],
    pub swing: f64,
    /// 0 = empty slot, 1..=4 = patterns A..D.
    pub chain: [u8; CHAIN],
    pub edit: usize,
}

impl Seq {
    pub fn new() -> Seq {
        let mut a = [Step::OFF; STEPS];
        for (i, s) in a.iter_mut().enumerate() {
            s.on = i % 4 == 0;
        }
        let mut chain = [0; CHAIN];
        chain[0] = 1;
        Seq {
            patterns: [
                a,
                [Step::OFF; STEPS],
                [Step::OFF; STEPS],
                [Step::OFF; STEPS],
            ],
            swing: 0.0,
            chain,
            edit: 0,
        }
    }

    /// The patterns to play; an empty chain plays the edited pattern.
    pub fn chain_of(&self) -> ([usize; CHAIN], usize) {
        let mut out = [0; CHAIN];
        let mut n = 0;
        for &c in &self.chain {
            if (1..=PATTERNS as u8).contains(&c) {
                out[n] = c as usize - 1;
                n += 1;
            }
        }
        if n == 0 {
            out[0] = self.edit.min(PATTERNS - 1);
            n = 1;
        }
        (out, n)
    }

    /// What a step plays: its note, or for a morph step the glide `(from, to, fraction)` between the
    /// neighbouring note steps of the chain.
    pub fn step_note(&self, bar: usize, i: usize) -> (i32, Option<(i32, f64)>) {
        let (chain, n) = self.chain_of();
        let pattern = chain[bar % n];
        let st = &self.patterns[pattern][i];
        if !st.morph {
            return (st.note as i32, None);
        }
        let total = n * STEPS;
        let here = (bar % n) * STEPS + i;
        let find = |dir: isize| {
            (1..total).find_map(|d| {
                let k = (here as isize + dir * d as isize).rem_euclid(total as isize) as usize;
                let s = &self.patterns[chain[k / STEPS]][k % STEPS];
                (s.on && !s.morph).then_some((s.note as i32, d))
            })
        };
        match (find(-1), find(1)) {
            (None, None) => (st.note as i32, None),
            (Some((a, _)), None) | (None, Some((a, _))) => (a, None),
            (Some((a, da)), Some((b, db))) => {
                if a == b {
                    (a, None)
                } else {
                    (a, Some((b, da as f64 / (da + db) as f64)))
                }
            }
        }
    }
}

impl Default for Seq {
    fn default() -> Self {
        Seq::new()
    }
}

#[derive(Clone, Copy, Default)]
pub struct Played {
    /// Seconds.
    pub t: f64,
    pub note: i8,
    pub vel: f64,
    pub ghost: bool,
}

pub const MAX_PLAYED: usize = 256;

fn grid(t: f64, t0: f64, q: f64) -> (i64, f64) {
    let x = (t - t0) / q;
    let k = x.round();
    (k as i64, x - k)
}

/// Quantise a phrase (sorted by time) at `bpm` into the patterns and chain. Returns false with fewer
/// than 2 hits. No allocation.
pub fn capture(ev: &[Played], bpm: f64, seq: &mut Seq) -> bool {
    if ev.len() < 2 || ev.len() > MAX_PLAYED {
        return false;
    }
    let q = 15.0 / bpm;
    let mut t0 = ev[0].t;
    for _ in 0..3 {
        let sum: f64 = ev.iter().map(|p| grid(p.t, t0, q).1).sum();
        t0 += sum / ev.len() as f64 * q;
    }
    let k0 = grid(ev[0].t, t0, q).0;
    let step_of = |p: &Played| (grid(p.t, t0, q).0 - k0).max(0) as usize;

    // bar line: the shift that puts the most accented steps on downbeats and quarters
    let mut vel = [0.0f64; MAX_PLAYED];
    for (i, p) in ev.iter().enumerate() {
        // the loudest hit on this hit's step, counted once (by its first hit)
        let s = step_of(p);
        if ev[..i].iter().any(|o| step_of(o) == s) {
            continue;
        }
        vel[i] = ev
            .iter()
            .filter(|o| step_of(o) == s)
            .fold(0.0, |a, o| a.max(o.vel));
    }
    let loudest = vel[..ev.len()].iter().fold(0.0f64, |a, &v| a.max(v));
    let first_strong = (0..ev.len())
        .filter(|&i| vel[i] >= 0.9 * loudest && vel[i] > 0.0)
        .map(|i| step_of(&ev[i]))
        .min()
        .unwrap_or(0);
    let (mut shift, mut best) = (0, f64::NEG_INFINITY);
    for s in 0..STEPS {
        let mut sc = if s == 0 { 0.6 } else { 0.0 };
        if (first_strong + s).is_multiple_of(STEPS) {
            sc += 1.0;
        }
        for i in 0..ev.len() {
            let pos = (step_of(&ev[i]) + s) % STEPS;
            sc += vel[i]
                * if pos == 0 {
                    2.0
                } else if pos.is_multiple_of(4) {
                    1.0
                } else if pos.is_multiple_of(2) {
                    0.2
                } else {
                    0.0
                };
        }
        if sc > best + 1e-9 {
            best = sc;
            shift = s;
        }
    }

    let mut raw = [[Step::OFF; STEPS]; PATTERNS];
    let mut bars = 0;
    for p in ev {
        let s = step_of(p) + shift;
        if s >= PATTERNS * STEPS {
            continue;
        }
        bars = bars.max(s / STEPS + 1);
        let st = &mut raw[s / STEPS][s % STEPS];
        let nudge = grid(p.t, t0, q).1.clamp(-0.5, 0.5);
        if !st.on {
            *st = Step::OFF;
            st.on = true;
            st.note = p.note;
            st.vel = p.vel.clamp(0.05, 1.0);
            st.ghost = p.ghost;
            st.nudge = nudge;
        } else {
            st.ratchet = (st.ratchet + 1).min(4);
            if p.vel > st.vel {
                (st.note, st.vel, st.ghost, st.nudge) = (p.note, p.vel.min(1.0), p.ghost, nudge);
            }
        }
    }

    // repeated bars share a pattern
    let same = |a: &Pattern, b: &Pattern| {
        a.iter().zip(b).all(|(x, y)| {
            x.on == y.on
                && (!x.on || (x.note == y.note && x.ratchet == y.ratchet && x.ghost == y.ghost))
        })
    };
    let mut n = 0;
    let mut chain = [0u8; CHAIN];
    let mut out = [[Step::OFF; STEPS]; PATTERNS];
    for (b, p) in raw.iter().take(bars).enumerate() {
        let j = (0..n).find(|&j| same(&out[j], p)).unwrap_or_else(|| {
            out[n] = *p;
            n += 1;
            n - 1
        });
        chain[b] = j as u8 + 1;
    }
    seq.patterns = out;
    seq.chain = chain;
    seq.edit = 0;
    true
}
