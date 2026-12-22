//! A playable sound and the pure note-level transforms of the lab (web/src/notes.ts, mods.ts):
//! pitch, Aphex variation, ghost notes, parameter locks, morph, the mod table and the beater wheel.
//! Everything is fixed-size, so it can run on the audio thread.
use kd_dsp::{BeaterKind, Method, Shape, ShapeKind, MAX_PARAMS};
use kd_engine::layout::{self, GLOBALS_V1, PATCH_LEN, STRIDE};
use kd_engine::{Beater, Element, MAX_ELEMENTS};
use kd_host::ParamSpec;

#[derive(Clone, Copy)]
pub struct Sound {
    pub el: [Element; MAX_ELEMENTS],
    pub beater: Beater,
    pub choke: u8,
}

/// An element that keeps its method and values while switched off (the engine's `OFF` forgets them).
pub fn default_element(spec: &Spec, method: usize, enabled: bool) -> Element {
    let mut e = Element::OFF;
    e.enabled = enabled;
    set_method(spec, &mut e, method);
    e
}

/// Change an element's method and load that method's default parameters (as the lab does).
pub fn set_method(spec: &Spec, e: &mut Element, method: usize) {
    let m = method.min(spec.len() - 1);
    e.method = Method::from_index(m).unwrap_or(Method::Osc);
    e.params = [0.0; MAX_PARAMS];
    for (k, p) in spec.params(m).iter().enumerate() {
        e.params[k] = if p.name == "doublet" {
            0.0
        } else if p.scale == "log" {
            (p.lo * p.hi).sqrt()
        } else {
            (p.lo + p.hi) / 2.0
        };
    }
    e.norm = 0.0;
}

impl Sound {
    pub fn empty(spec: &Spec) -> Sound {
        let mut el = [Element::OFF; MAX_ELEMENTS];
        for (i, e) in el.iter_mut().enumerate() {
            *e = default_element(spec, 0, i == 0);
        }
        Sound {
            el,
            beater: Beater {
                kind: BeaterKind::None,
                hardness: 0.5,
                layer: 0.25,
                tone: 1.0,
            },
            choke: 0,
        }
    }

    /// The lab's packed layout (kd-engine::layout), without the bus globals. Disabled elements keep
    /// their values, so a saved sound reopens as it was left.
    pub fn pack(&self) -> Vec<f64> {
        let mut a = vec![0.0; PATCH_LEN];
        for (i, e) in self.el.iter().enumerate() {
            let r = &mut a[i * STRIDE..(i + 1) * STRIDE];
            r[0] = e.enabled as u8 as f64;
            r[1] = e.method as usize as f64;
            r[2] = e.gain;
            r[3] = e.delay_ms;
            r[4] = e.dur_ms;
            r[5..5 + MAX_PARAMS].copy_from_slice(&e.params);
            r[6 + MAX_PARAMS] = e.attack_ms;
            r[7 + MAX_PARAMS] = e.shape.kind as usize as f64;
            r[8 + MAX_PARAMS] = e.shape.amount;
            r[9 + MAX_PARAMS] = e.pan;
            r[10 + MAX_PARAMS] = e.width;
        }
        let g = MAX_ELEMENTS * STRIDE;
        a[g] = self.beater.kind as usize as f64;
        a[g + 1] = self.beater.hardness;
        a[g + 2] = self.beater.layer;
        a[g + 3] = self.beater.tone;
        a[g + 8] = self.choke as f64;
        a
    }

    pub fn unpack(spec: &Spec, a: &[f64]) -> Option<Sound> {
        // projects saved before the effects globals were appended are shorter
        if a.len() < MAX_ELEMENTS * STRIDE + GLOBALS_V1 || a.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let mut s = Sound::empty(spec);
        for (i, e) in s.el.iter_mut().enumerate() {
            let mut r = [0.0; STRIDE];
            r.copy_from_slice(&a[i * STRIDE..(i + 1) * STRIDE]);
            let on = r[0] != 0.0;
            r[0] = 1.0; // unpack everything, then restore the switch
            *e = layout::unpack_element(&r);
            e.enabled = on;
            e.norm = 0.0;
        }
        (s.beater, s.choke) = layout::unpack_sound_globals(a);
        Some(s)
    }
}

pub struct Spec(Vec<(String, Vec<ParamSpec>)>);

impl Spec {
    pub fn load() -> Spec {
        Spec(kd_host::spec())
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn name(&self, m: usize) -> &str {
        &self.0[m].0
    }
    pub fn params(&self, m: usize) -> &[ParamSpec] {
        &self.0[m.min(self.0.len() - 1)].1
    }
}

pub fn to_unit(p: &ParamSpec, v: f64) -> f64 {
    let x = v.clamp(p.lo, p.hi);
    if p.scale == "log" {
        (x / p.lo).ln() / (p.hi / p.lo).ln()
    } else {
        (x - p.lo) / (p.hi - p.lo)
    }
}

pub fn from_unit(p: &ParamSpec, u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    if p.scale == "log" {
        p.lo * (p.hi / p.lo).powf(u)
    } else {
        p.lo + u * (p.hi - p.lo)
    }
}

/// A modulated parameter value. Whether a tine has a damper (`release_ms` > 0) is kept: a variation or
/// the mod knob may change how fast it damps, but must not turn a ringing drum into a held note.
pub fn modulated(p: &ParamSpec, before: f64, after: f64) -> f64 {
    if p.name != "release_ms" {
        after
    } else if before > 0.0 {
        after.max(20.0)
    } else {
        0.0
    }
}

/// The lab's random stream (web/src/util.ts `rng`, mulberry32).
pub struct Rng(u32);
impl Rng {
    pub fn new(seed: u32) -> Rng {
        Rng(seed)
    }
    pub fn uniform(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b79f5);
        let mut t = self.0;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        ((t ^ (t >> 14)) as f64) / 4294967296.0
    }
    pub fn below(&mut self, n: usize) -> usize {
        ((self.uniform() * n as f64) as usize).min(n.saturating_sub(1))
    }
}

/// Transpose by `st` semitones: parameters marked `pitch` in the spec are scaled.
pub fn transpose(spec: &Spec, s: &mut Sound, st: f64) {
    if st == 0.0 {
        return;
    }
    let r = (st / 12.0).exp2();
    for e in s.el.iter_mut() {
        for (k, p) in spec.params(e.method as usize).iter().enumerate() {
            if p.pitch {
                e.params[k] *= r;
            }
        }
    }
}

#[derive(Clone, Copy)]
pub struct Aphex {
    pub on: bool,
    pub seed: u32,
    pub depth: f64,
    pub beaters: bool,
}

fn note_seed(seed: u32, note: i32) -> u32 {
    (seed as i32).wrapping_mul(0x9e3779b1u32 as i32) as u32
        ^ (note.wrapping_add(1000)).wrapping_mul(0x85ebca6bu32 as i32) as u32
}

/// A repeatable variation per (seed, note): about half of every element's parameters move by up to
/// ±depth of their range, gains and attacks wobble, and (optionally) the beater changes.
pub fn aphex_vary(spec: &Spec, s: &mut Sound, note: i32, a: &Aphex) {
    let mut r = Rng::new(note_seed(a.seed, note));
    let d = a.depth;
    for e in s.el.iter_mut() {
        let ps = spec.params(e.method as usize);
        for (k, sp) in ps.iter().enumerate() {
            let (x, y) = (r.uniform(), r.uniform());
            if x < 0.5 {
                continue;
            }
            let v = from_unit(sp, to_unit(sp, e.params[k]) + (y * 2.0 - 1.0) * d);
            e.params[k] = modulated(sp, e.params[k], v);
        }
        let (g, at) = (r.uniform(), r.uniform());
        e.gain *= ((g * 2.0 - 1.0) * d).exp2();
        e.attack_ms = (e.attack_ms + (at * 2.0 - 1.0) * 5.0 * d).clamp(0.0, 5.0);
    }
    if a.beaters {
        let mut r = Rng::new(note_seed(a.seed, note) ^ 0x5bd1e995);
        let (k, h, l, t) = (r.uniform(), r.uniform(), r.uniform(), r.uniform());
        let b = &mut s.beater;
        if k < d {
            let i = ((k / d.max(1e-9)) * 5.0) as usize % 5;
            b.kind = BeaterKind::from_index(i + 1);
        }
        b.hardness = (b.hardness + (h * 2.0 - 1.0) * d).clamp(0.0, 1.0);
        b.layer = (b.layer * ((l * 2.0 - 1.0) * 2.0 * d).exp2()).clamp(0.0, 4.0);
        b.tone = (b.tone + (t * 2.0 - 1.0) * d * 0.5).clamp(0.0, 1.0);
    }
}

pub const GHOST_VEL: f64 = 0.75;
/// A slight, repeatable variation and a softer strike for Shift- (sustain-pedal) played notes.
pub fn ghost(spec: &Spec, s: &mut Sound, note: i32) {
    let a = Aphex {
        on: true,
        seed: 0x6057,
        depth: 0.06,
        beaters: false,
    };
    aphex_vary(spec, s, note, &a);
    s.beater.hardness = (s.beater.hardness - 0.1).clamp(0.0, 1.0);
}

// ---- parameter locks -------------------------------------------------------------------------
/// Lock keys: `element * 64 + field` (fields below), `BEATER_KEY + 0..3`, `CHOKE_KEY`.
pub const F_ENABLED: u16 = 0;
pub const F_GAIN: u16 = 1;
pub const F_DELAY: u16 = 2;
pub const F_DUR: u16 = 3;
pub const F_ATTACK: u16 = 4;
pub const F_SHAPE: u16 = 5;
pub const F_PAN: u16 = 6;
pub const F_WIDTH: u16 = 7;
pub const F_PARAM: u16 = 16;
pub const BEATER_KEY: u16 = 1000;
pub const CHOKE_KEY: u16 = 1100;
pub const MAX_LOCKS: usize = 24;

pub fn get_field(s: &Sound, key: u16) -> f64 {
    if key == CHOKE_KEY {
        return s.choke as f64;
    }
    if (BEATER_KEY..BEATER_KEY + 3).contains(&key) {
        return [s.beater.hardness, s.beater.layer, s.beater.tone][(key - BEATER_KEY) as usize];
    }
    let (i, f) = ((key / 64) as usize, key % 64);
    let Some(e) = s.el.get(i) else { return 0.0 };
    match f {
        F_ENABLED => e.enabled as u8 as f64,
        F_GAIN => e.gain,
        F_DELAY => e.delay_ms,
        F_DUR => e.dur_ms,
        F_ATTACK => e.attack_ms,
        F_SHAPE => e.shape.amount,
        F_PAN => e.pan,
        F_WIDTH => e.width,
        k if k >= F_PARAM => e.params.get((k - F_PARAM) as usize).copied().unwrap_or(0.0),
        _ => 0.0,
    }
}

pub fn set_field(s: &mut Sound, key: u16, v: f64) {
    if key == CHOKE_KEY {
        s.choke = v.clamp(0.0, 255.0) as u8;
        return;
    }
    if (BEATER_KEY..BEATER_KEY + 3).contains(&key) {
        match key - BEATER_KEY {
            0 => s.beater.hardness = v,
            1 => s.beater.layer = v,
            _ => s.beater.tone = v,
        }
        return;
    }
    let (i, f) = ((key / 64) as usize, key % 64);
    let Some(e) = s.el.get_mut(i) else { return };
    match f {
        F_ENABLED => e.enabled = v >= 0.5,
        F_GAIN => e.gain = v,
        F_DELAY => e.delay_ms = v,
        F_DUR => e.dur_ms = v,
        F_ATTACK => e.attack_ms = v,
        F_SHAPE => e.shape.amount = v,
        F_PAN => e.pan = v,
        F_WIDTH => e.width = v,
        k if k >= F_PARAM => {
            if let Some(p) = e.params.get_mut((k - F_PARAM) as usize) {
                *p = v;
            }
        }
        _ => {}
    }
}

/// Per-step overrides with absolute values.
#[derive(Clone, Copy)]
pub struct Locks {
    pub n: u8,
    pub key: [u16; MAX_LOCKS],
    pub val: [f64; MAX_LOCKS],
}

impl Locks {
    pub const NONE: Locks = Locks {
        n: 0,
        key: [0; MAX_LOCKS],
        val: [0.0; MAX_LOCKS],
    };
    pub fn iter(&self) -> impl Iterator<Item = (u16, f64)> + '_ {
        (0..self.n as usize).map(|i| (self.key[i], self.val[i]))
    }
    /// Lock `key` to `v`; a full table ignores new keys.
    pub fn set(&mut self, key: u16, v: f64) {
        let n = self.n as usize;
        if let Some(i) = (0..n).find(|&i| self.key[i] == key) {
            self.val[i] = v;
        } else if n < MAX_LOCKS {
            self.key[n] = key;
            self.val[n] = v;
            self.n += 1;
        }
    }
    pub fn remove(&mut self, key: u16) {
        let n = self.n as usize;
        if let Some(i) = (0..n).find(|&i| self.key[i] == key) {
            self.key[i] = self.key[n - 1];
            self.val[i] = self.val[n - 1];
            self.n -= 1;
        }
    }
    pub fn apply(&self, s: &mut Sound) {
        for (k, v) in self.iter() {
            set_field(s, k, v);
        }
    }
}

/// A sound between `a` (f = 0) and `b` (f = 1); discrete fields switch half way.
pub fn morph(spec: &Spec, a: &Sound, b: &Sound, f: f64) -> Sound {
    let f = f.clamp(0.0, 1.0);
    if f <= 0.0 {
        return *a;
    }
    if f >= 1.0 {
        return *b;
    }
    let lin = |x: f64, y: f64| x + (y - x) * f;
    let geo = |x: f64, y: f64| {
        if x > 0.0 && y > 0.0 {
            x * (y / x).powf(f)
        } else {
            lin(x, y)
        }
    };
    let first = f < 0.5;
    let mut out = *a;
    for (i, o) in out.el.iter_mut().enumerate() {
        let (ea, eb) = (&a.el[i], &b.el[i]);
        if ea.method != eb.method {
            *o = if first { *ea } else { *eb };
            continue;
        }
        o.enabled = if first { ea.enabled } else { eb.enabled };
        o.gain = geo(ea.gain, eb.gain);
        o.delay_ms = lin(ea.delay_ms, eb.delay_ms);
        o.dur_ms = geo(ea.dur_ms, eb.dur_ms);
        o.attack_ms = lin(ea.attack_ms, eb.attack_ms);
        o.pan = lin(ea.pan, eb.pan);
        o.width = lin(ea.width, eb.width);
        o.shape = Shape {
            kind: if first { ea.shape.kind } else { eb.shape.kind },
            amount: lin(ea.shape.amount, eb.shape.amount),
        };
        for (k, sp) in spec.params(ea.method as usize).iter().enumerate() {
            let (v, w) = (ea.params[k], eb.params[k]);
            o.params[k] = if sp.scale == "log" {
                geo(v, w)
            } else {
                lin(v, w)
            };
        }
    }
    out.beater = Beater {
        kind: if first { a.beater.kind } else { b.beater.kind },
        hardness: lin(a.beater.hardness, b.beater.hardness),
        layer: lin(a.beater.layer, b.beater.layer),
        tone: lin(a.beater.tone, b.beater.tone),
    };
    out.choke = if first { a.choke } else { b.choke };
    out
}

// ---- mod table and beater wheel --------------------------------------------------------------
pub const MODS: usize = 16;
pub const CURVES: [&str; 4] = ["lin", "sq", "sin", "step"];
pub fn curve(c: u8, k: f64) -> f64 {
    match c {
        1 => k.signum() * k * k,
        2 => (std::f64::consts::PI * k).sin(),
        3 => (k * 3.0 + 0.5).floor() / 3.0, // JS Math.round
        _ => k,
    }
}

/// One row of the mod table. `target`: 0 = gain, 1 = attack, 2.. = method parameter `target - 2`.
#[derive(Clone, Copy, Default)]
pub struct Mod {
    pub used: bool,
    pub el: u8,
    pub target: u8,
    pub depth: f64,
    pub curve: u8,
}

pub fn random_mods(spec: &Spec, s: &Sound, n: usize, max_depth: f64, seed: u32) -> [Mod; MODS] {
    let mut r = Rng::new(seed);
    let mut targets = [(0u8, 0u8); MAX_ELEMENTS * (MAX_PARAMS + 2)];
    let mut len = 0;
    for (i, e) in s.el.iter().enumerate() {
        if !e.enabled {
            continue;
        }
        for t in 0..spec.params(e.method as usize).len() + 2 {
            targets[len] = (i as u8, t as u8);
            len += 1;
        }
    }
    let mut out = [Mod::default(); MODS];
    for m in out.iter_mut().take(n) {
        if len == 0 {
            break;
        }
        let k = r.below(len);
        let (el, target) = targets[k];
        targets.copy_within(k + 1..len, k);
        len -= 1;
        *m = Mod {
            used: true,
            el,
            target,
            depth: round3((r.uniform() * 2.0 - 1.0) * max_depth),
            curve: r.below(4) as u8,
        };
    }
    out
}

pub fn apply_mods(spec: &Spec, s: &mut Sound, mods: &[Mod; MODS], knob: f64) {
    if knob == 0.0 {
        return;
    }
    for m in mods.iter().filter(|m| m.used) {
        let Some(e) = s.el.get_mut(m.el as usize) else {
            continue;
        };
        let d = m.depth * curve(m.curve, knob);
        match m.target {
            0 => e.gain *= (2.0 * d).exp2(),
            1 => e.attack_ms = (e.attack_ms + 5.0 * d).clamp(0.0, 5.0),
            t => {
                let k = t as usize - 2;
                if let Some(p) = spec.params(e.method as usize).get(k) {
                    let v = from_unit(p, to_unit(p, e.params[k]) + d);
                    e.params[k] = modulated(p, e.params[k], v);
                }
            }
        }
    }
}

/// The lab rounds table depths to three decimals (`toFixed(3)`).
fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

pub const WHEEL_KINDS: usize = 5;
#[derive(Clone, Copy, Default)]
pub struct Wheel {
    pub n_kinds: u8,
    pub kinds: [u8; WHEEL_KINDS],
    /// hardness, layer, tone
    pub depth: [f64; 3],
    pub curve: [u8; 3],
}

pub fn random_wheel(n_kinds: usize, max_depth: f64, seed: u32) -> Wheel {
    let mut r = Rng::new(seed);
    let mut w = Wheel::default();
    while (w.n_kinds as usize) < n_kinds.min(WHEEL_KINDS) {
        let k = 1 + r.below(5) as u8;
        if !w.kinds[..w.n_kinds as usize].contains(&k) {
            w.kinds[w.n_kinds as usize] = k;
            w.n_kinds += 1;
        }
    }
    for i in 0..3 {
        w.depth[i] = round3((r.uniform() * 2.0 - 1.0) * max_depth);
        w.curve[i] = r.below(4) as u8;
    }
    w
}

pub fn apply_wheel(s: &mut Sound, w: &Wheel, knob: f64) {
    if knob == 0.0 {
        return;
    }
    let b = &mut s.beater;
    let n = w.n_kinds as usize;
    if n > 0 && knob.abs() > 0.05 {
        let i = (((knob + 1.0) / 2.0) * n as f64) as usize;
        b.kind = BeaterKind::from_index(w.kinds[i.min(n - 1)] as usize);
    }
    let d = |i: usize| w.depth[i] * curve(w.curve[i], knob);
    b.hardness = (b.hardness + d(0)).clamp(0.0, 1.0);
    b.layer = (b.layer + d(1) * 2.0).clamp(0.0, 4.0);
    b.tone = (b.tone + d(2)).clamp(0.0, 1.0);
}

pub fn shape_kind(i: usize) -> ShapeKind {
    ShapeKind::from_index(i)
}
