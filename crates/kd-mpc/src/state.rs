//! Everything that is saved with an MPC project: the patch, kit, sequencer, mod table and settings,
//! plus its JSON form. Sounds are stored in the lab's packed layout.
use crate::fx;
use crate::seq::{Seq, Step, CHAIN, CHORD, PATTERNS, STEPS};
use crate::sound::{Aphex, Locks, Mod, Sound, Spec, Wheel, MODS};
use kd_dsp::{GrainSettings, MathSettings, ReverbKind, ReverbSettings, TuneSettings};
use kd_engine::MAX_ELEMENTS;
use serde::{Deserialize, Serialize};

/// Kit keys, in semitones from the root key.
pub const KEY_LO: i32 = -24;
pub const KEY_HI: i32 = 36;
pub const KEYS: usize = (KEY_HI - KEY_LO + 1) as usize;

/// The lab's reverb for a sound that does not name one.
pub const DEFAULT_REVERB: ReverbSettings = ReverbSettings {
    kind: ReverbKind::Hall,
    time: 4.0,
    mix: 0.04,
    damp: 0.4,
};

/// What the pages are looking at (saved too, so a project reopens as it was left).
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct View {
    /// Editing the selected kit key instead of the patch.
    pub target_key: bool,
    pub el: usize,
    pub step: usize,
    pub plock: bool,
    pub mod_row: usize,
    pub mod_count: usize,
    pub mod_max: f64,
    pub wheel_kinds: usize,
    pub key: i32,
    pub group: usize,
    pub preset: usize,
    pub record: bool,
    /// The step lane the Q-Links turn.
    pub lane: usize,
}

impl Default for View {
    fn default() -> View {
        View {
            target_key: false,
            el: 0,
            step: 0,
            plock: false,
            mod_row: 0,
            mod_count: 6,
            mod_max: 0.5,
            wheel_kinds: 3,
            key: 0,
            group: 0,
            preset: 0,
            record: false,
            lane: 2,
        }
    }
}

impl View {
    fn checked(mut self) -> View {
        self.el = self.el.min(MAX_ELEMENTS - 1);
        self.step = self.step.min(STEPS - 1);
        self.mod_row = self.mod_row.min(MODS - 1);
        self.mod_count = self.mod_count.clamp(1, MODS);
        self.wheel_kinds = self.wheel_kinds.clamp(1, 5);
        self.key = self.key.clamp(KEY_LO, KEY_HI);
        self.lane = self.lane.min(crate::params::LANES.len() - 1);
        self
    }
}

pub struct State {
    pub view: View,
    pub base: Sound,
    pub reverb: ReverbSettings,
    pub grain: GrainSettings,
    pub tune: TuneSettings,
    pub math: MathSettings,
    pub quietest: bool,
    pub duck: f64,
    pub master: f64,
    pub pitch_scale: f64,
    pub aphex: Aphex,
    pub kit_on: bool,
    pub kit: Box<[Option<Sound>]>,
    pub seq_on: bool,
    pub seq: Seq,
    pub mods: [Mod; MODS],
    pub wheel: Wheel,
    pub mod_knob: f64,
    pub wheel_knob: f64,
}

impl State {
    pub fn new(spec: &Spec) -> State {
        State {
            view: View::default(),
            base: Sound::empty(spec),
            reverb: DEFAULT_REVERB,
            grain: GrainSettings::OFF,
            tune: TuneSettings::OFF,
            math: MathSettings::OFF,
            quietest: false,
            duck: 0.0,
            master: 0.7,
            pitch_scale: 1.0,
            aphex: Aphex {
                on: false,
                seed: 1,
                depth: 0.35,
                beaters: true,
            },
            kit_on: true,
            kit: vec![None; KEYS].into_boxed_slice(),
            seq_on: false,
            seq: Seq::new(),
            mods: [Mod::default(); MODS],
            wheel: Wheel::default(),
            mod_knob: 0.0,
            wheel_knob: 0.0,
        }
    }

    pub fn slot(&self, note: i32) -> Option<&Sound> {
        if !(KEY_LO..=KEY_HI).contains(&note) {
            return None;
        }
        self.kit[(note - KEY_LO) as usize].as_ref()
    }

    /// Copy `other` into `self` without allocating.
    pub fn copy_from(&mut self, o: &State) {
        self.view = o.view;
        self.base = o.base;
        self.reverb = o.reverb;
        self.grain = o.grain;
        self.tune = o.tune;
        self.math = o.math;
        self.quietest = o.quietest;
        self.duck = o.duck;
        self.master = o.master;
        self.pitch_scale = o.pitch_scale;
        self.aphex = o.aphex;
        self.kit_on = o.kit_on;
        self.kit.copy_from_slice(&o.kit);
        self.seq_on = o.seq_on;
        self.seq = o.seq;
        self.mods = o.mods;
        self.wheel = o.wheel;
        self.mod_knob = o.mod_knob;
        self.wheel_knob = o.wheel_knob;
    }

    pub fn to_json(&self) -> String {
        let saved = Saved {
            version: 1,
            view: self.view,
            base: self.base.pack(),
            reverb: (
                self.reverb.kind as usize,
                self.reverb.time,
                self.reverb.mix,
                self.reverb.damp,
            ),
            fx: fx::save(&self.grain, &self.tune, &self.math),
            quietest: self.quietest,
            duck: self.duck,
            master: self.master,
            pitch_scale: self.pitch_scale,
            aphex: (
                self.aphex.on,
                self.aphex.seed,
                self.aphex.depth,
                self.aphex.beaters,
            ),
            kit_on: self.kit_on,
            kit: (KEY_LO..=KEY_HI)
                .filter_map(|n| self.slot(n).map(|s| (n, s.pack())))
                .collect(),
            seq_on: self.seq_on,
            swing: self.seq.swing,
            chain: self.seq.chain.to_vec(),
            edit: self.seq.edit,
            patterns: self
                .seq
                .patterns
                .iter()
                .map(|p| p.iter().map(SavedStep::from).collect())
                .collect(),
            mods: self
                .mods
                .iter()
                .map(|m| (m.used, m.el, m.target, m.depth, m.curve))
                .collect(),
            wheel_kinds: self.wheel.kinds[..self.wheel.n_kinds as usize].to_vec(),
            wheel_depth: self.wheel.depth,
            wheel_curve: self.wheel.curve,
            mod_knob: self.mod_knob,
            wheel_knob: self.wheel_knob,
        };
        serde_json::to_string(&saved).unwrap_or_default()
    }

    /// Parse a saved state; anything missing or malformed keeps its default.
    pub fn from_json(spec: &Spec, json: &str) -> Option<State> {
        let j: Saved = serde_json::from_str(json).ok()?;
        let mut s = State::new(spec);
        s.view = j.view.checked();
        s.base = Sound::unpack(spec, &j.base)?;
        s.reverb = ReverbSettings {
            kind: ReverbKind::from_index(j.reverb.0),
            time: j.reverb.1,
            mix: j.reverb.2,
            damp: j.reverb.3,
        };
        (s.grain, s.tune, s.math) = fx::load(&j.fx);
        s.quietest = j.quietest;
        s.duck = j.duck;
        s.master = j.master;
        s.pitch_scale = j.pitch_scale;
        (s.aphex.on, s.aphex.seed, s.aphex.depth, s.aphex.beaters) = j.aphex;
        s.kit_on = j.kit_on;
        for (n, a) in &j.kit {
            if (KEY_LO..=KEY_HI).contains(n) {
                s.kit[(n - KEY_LO) as usize] = Sound::unpack(spec, a);
            }
        }
        s.seq_on = j.seq_on;
        s.seq.swing = j.swing.clamp(0.0, 0.5);
        s.seq.edit = j.edit.min(PATTERNS - 1);
        for (d, &c) in s.seq.chain.iter_mut().zip(j.chain.iter().take(CHAIN)) {
            *d = c;
        }
        for (p, sp) in s.seq.patterns.iter_mut().zip(&j.patterns) {
            for (d, st) in p.iter_mut().zip(sp.iter().take(STEPS)) {
                *d = st.into();
            }
        }
        for (m, &(used, el, target, depth, curve)) in s.mods.iter_mut().zip(&j.mods) {
            *m = Mod {
                used,
                el: el.min(MAX_ELEMENTS as u8 - 1),
                target,
                depth,
                curve,
            };
        }
        for &k in j.wheel_kinds.iter().take(s.wheel.kinds.len()) {
            s.wheel.kinds[s.wheel.n_kinds as usize] = k.min(5);
            s.wheel.n_kinds += 1;
        }
        s.wheel.depth = j.wheel_depth;
        s.wheel.curve = j.wheel_curve;
        s.mod_knob = j.mod_knob;
        s.wheel_knob = j.wheel_knob;
        Some(s)
    }
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Saved {
    version: u32,
    view: View,
    base: Vec<f64>,
    reverb: (usize, f64, f64, f64),
    fx: Vec<f64>,
    quietest: bool,
    duck: f64,
    master: f64,
    pitch_scale: f64,
    aphex: (bool, u32, f64, bool),
    kit_on: bool,
    kit: Vec<(i32, Vec<f64>)>,
    seq_on: bool,
    swing: f64,
    chain: Vec<u8>,
    edit: usize,
    patterns: Vec<Vec<SavedStep>>,
    mods: Vec<(bool, u8, u8, f64, u8)>,
    wheel_kinds: Vec<u8>,
    wheel_depth: [f64; 3],
    wheel_curve: [u8; 3],
    mod_knob: f64,
    wheel_knob: f64,
}

#[derive(Serialize, Deserialize)]
struct SavedStep {
    on: bool,
    note: i8,
    vel: f64,
    prob: f64,
    ratchet: u8,
    nudge: f64,
    morph: bool,
    ghost: bool,
    chord: [i8; CHORD],
    locks: Vec<(u16, f64)>,
}

impl From<&Step> for SavedStep {
    fn from(s: &Step) -> SavedStep {
        SavedStep {
            on: s.on,
            note: s.note,
            vel: s.vel,
            prob: s.prob,
            ratchet: s.ratchet,
            nudge: s.nudge,
            morph: s.morph,
            ghost: s.ghost,
            chord: s.chord,
            locks: s.locks.iter().collect(),
        }
    }
}

impl From<&SavedStep> for Step {
    fn from(s: &SavedStep) -> Step {
        let mut locks = Locks::NONE;
        for &(k, v) in &s.locks {
            locks.set(k, v);
        }
        Step {
            on: s.on,
            note: s.note,
            vel: s.vel,
            prob: s.prob,
            ratchet: s.ratchet.clamp(1, 4),
            nudge: s.nudge,
            morph: s.morph,
            ghost: s.ghost,
            chord: s.chord,
            locks,
        }
    }
}
