//! The instrument: state, parameter access, note logic, sequencer and engine. It is owned by the
//! audio thread; `process` and `set` do not allocate.
use crate::fx;
use crate::norms::Norms;
use crate::params::{self, Def, ElField, Key, Kind, ModField, StepField, LANES};
use crate::presets::Presets;
use crate::scope::Scope;
use crate::seq::{self, Played, Step, MAX_PLAYED, NO_NOTE, STEPS};
use crate::sound::*;
use crate::state::{State, DEFAULT_REVERB, KEY_HI, KEY_LO};
use kd_dsp::samplefx::{OPS, QUIRKS, STAGES};
use kd_dsp::shaper::SHAPE_KINDS;
use kd_dsp::Method;
use kd_dsp::{BeaterKind, MathSettings, ReverbKind, Stage};
use kd_engine::{Engine, Steal, NO_NOTE as NO_KEY};
use kd_host::{new_engine, BEATERS};
use std::sync::atomic::{AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const PENDING: usize = 128;
/// How many Aphex seeds and mod tables "Back" remembers.
const HISTORY: usize = 16;
/// Whether releasing the key damps this sound (an organ, or a tine element with `release_ms` > 0).
fn damped(s: &Sound) -> bool {
    s.el.iter().any(|e| {
        e.enabled && (e.method == Method::Organ || e.method == Method::Tine && e.params[18] > 0.0)
    })
}

/// How close two taps must be to count as a double tap on the hidden chaos spot.
const DOUBLE_TAP_S: f64 = 0.7;

/// MIDI note that plays the patch at its own pitch.
pub const ROOT_KEY: i32 = 60;

/// Keep the last `HISTORY` values without allocating on the audio thread.
fn remember<T>(history: &mut Vec<T>, value: T) {
    if history.len() == HISTORY {
        history.remove(0);
    }
    history.push(value);
}

/// What the UI thread may touch: saving reads the mirror, loading stages a state.
pub struct Shared {
    pub spec: Spec,
    /// The key of each parameter, for the value text.
    pub keys: Vec<Key>,
    pub mirror: Mutex<State>,
    pub staged: Mutex<(bool, State)>,
    /// Lab preset names, in the order of `Instrument::presets`.
    pub preset_names: Vec<String>,
    /// A preset the MPC's browser asked for, or `NO_PRESET`.
    pub wanted_preset: AtomicUsize,
    /// The method of the element each mod row points at, for the target names on screen.
    pub row_method: [AtomicU8; MODS],
    /// Changes when the written-out sample math does.
    pub formula: AtomicU64,
}

impl Shared {
    /// What target `target` of mod row `row` is called.
    pub fn target_name(&self, row: usize, target: usize) -> &str {
        match target {
            0 => "gain",
            1 => "attack",
            t => {
                let method = self
                    .row_method
                    .get(row)
                    .map_or(0, |m| m.load(Ordering::Relaxed));
                self.spec
                    .params(method as usize)
                    .get(t - 2)
                    .map_or("-", |p| p.name.as_str())
            }
        }
    }
}

pub const NO_PRESET: usize = usize::MAX;

#[derive(Clone, Copy)]
struct Pending {
    frame: u64,
    /// `None` = the key of `note` came up.
    sound: Option<Sound>,
    vel: f64,
    /// What a key release matches (`kd_engine::NO_NOTE` = nothing does).
    note: i32,
}

#[derive(Clone, Copy)]
pub struct Transport {
    pub playing: bool,
    pub tempo: f64,
    pub beat: f64,
}

pub struct Instrument {
    pub shared: Arc<Shared>,
    pub defs: Vec<Def>,
    pub presets: Presets,
    pub state: State,
    pub engine: Box<Engine>,
    norms: Norms,
    sr: f64,
    pos: u64,
    pending: Vec<Pending>,
    origin: Option<(f64, u64, f64)>,
    bpm: f64,
    sustain: bool,
    /// Frames left of the rolling animation of the mod and wheel dice.
    rolls: [usize; 2],
    /// The choice list open on screen (0 = none).
    popup: usize,
    /// The hidden sample math is showing, the frames left for its second tap, and the stage whose
    /// list is open.
    math_open: bool,
    math_armed: usize,
    math_stage: usize,
    /// The sample math from before the last dice roll.
    math_before: Option<MathSettings>,
    /// Frames left in which a second tap on the hidden chaos spot rolls.
    armed: usize,
    /// The sounds (and mod tables) from before each chaos roll, for "back".
    before_chaos: Vec<(Sound, [Mod; MODS])>,
    /// Damped notes whose key came up while the pedal was down.
    sustained: Vec<i32>,
    last_note: i32,
    recorded: Vec<Played>,
    rng: Rng,
    seeds: Vec<u32>,
    mod_sets: Vec<[Mod; MODS]>,
    /// Something changed: the mirror and the parameter values need refreshing.
    pub dirty: bool,
    scope: Scope,
}

impl Instrument {
    pub fn new(sr: f64) -> Instrument {
        let spec = Spec::load();
        let presets = Presets::load(&spec);
        let defs = params::table(
            (0..spec.len()).map(|m| spec.name(m).to_string()).collect(),
            presets.list.iter().map(|p| p.name.clone()).collect(),
            presets.groups.clone(),
        );
        let state = State::new(&spec);
        let mirror = Mutex::new(State::new(&spec));
        let staged = Mutex::new((false, State::new(&spec)));
        let mut inst = Instrument {
            shared: Arc::new(Shared {
                spec,
                keys: defs.iter().map(|d| d.key).collect(),
                mirror,
                staged,
                preset_names: presets.list.iter().map(|p| p.name.clone()).collect(),
                wanted_preset: AtomicUsize::new(NO_PRESET),
                row_method: Default::default(),
                formula: AtomicU64::new(0),
            }),
            defs,
            presets,
            state,
            engine: new_engine(sr),
            norms: Norms::new(sr),
            sr,
            pos: 0,
            pending: Vec::with_capacity(PENDING),
            origin: None,
            bpm: 120.0,
            sustain: false,
            rolls: [0; 2],
            armed: 0,
            popup: 0,
            math_open: false,
            math_armed: 0,
            math_stage: 0,
            math_before: None,
            before_chaos: Vec::with_capacity(HISTORY),
            sustained: Vec::with_capacity(PENDING),
            last_note: 0,
            recorded: Vec::with_capacity(MAX_PLAYED),
            rng: Rng::new(0x5eed),
            seeds: Vec::with_capacity(HISTORY),
            mod_sets: Vec::with_capacity(HISTORY),
            dirty: true,
            scope: Scope::default(),
        };
        inst.load_preset(0);
        inst.sync_mirror();
        inst
    }

    pub fn set_sample_rate(&mut self, sr: f64) {
        if sr != self.sr && sr > 0.0 {
            self.sr = sr;
            self.engine.set_sample_rate(sr);
            self.norms = Norms::new(sr);
        }
        self.dirty = true;
    }

    pub fn reset(&mut self) {
        self.apply_staged();
        self.pending.clear();
        self.origin = None;
        self.sustain = false;
        self.sustained.clear();
        self.popup = 0;
        self.math_open = false;
        self.engine.set_rotary_fast(None);
        self.engine.reset();
    }

    /// Swap in what was loaded on the UI thread: a project's state, then a preset.
    pub fn apply_staged(&mut self) {
        if let Ok(mut s) = self.shared.staged.try_lock() {
            if s.0 {
                s.0 = false;
                self.state.copy_from(&s.1);
                self.rolls = [0; 2];
                self.popup = 0;
                self.before_chaos.clear();
                self.scope.stop();
                self.dirty = true;
            }
        }
        let i = self.shared.wanted_preset.swap(NO_PRESET, Ordering::AcqRel);
        if i != NO_PRESET {
            self.load_preset(i);
        }
    }

    pub fn sync_mirror(&self) -> bool {
        let math = &self.state.math;
        let mut hash = u64::from(math.quirk) * 8 + self.state.reverb.kind as u64;
        for s in &math.stages {
            for v in [
                u64::from(s.op),
                u64::from(s.src),
                u64::from(s.k),
                (s.amount * 100.0).round() as u64,
            ] {
                hash = hash.wrapping_mul(0x100_0000_01b3).wrapping_add(v);
            }
        }
        self.shared.formula.store(hash, Ordering::Relaxed);
        for (r, shared) in self.shared.row_method.iter().enumerate() {
            shared.store(self.row_method(r), Ordering::Relaxed);
        }
        match self.shared.mirror.try_lock() {
            Ok(mut m) => {
                m.copy_from(&self.state);
                true
            }
            Err(_) => false,
        }
    }

    fn row_method(&self, row: usize) -> u8 {
        let el = self.state.mods[row].el as usize;
        self.state.base.el.get(el).map_or(0, |e| e.method as u8)
    }

    // ---- sounds ------------------------------------------------------------------------------

    /// The sound a note plays (the lab's `resolveNote`).
    pub fn resolve(&self, note: i32, locks: &Locks, kit: bool) -> Sound {
        let st = &self.state;
        let spec = &self.shared.spec;
        if kit && st.kit_on {
            if let Some(slot) = st.slot(note) {
                let mut s = *slot;
                locks.apply(&mut s);
                return s;
            }
        }
        let mut s = st.base;
        apply_mods(spec, &mut s, &st.mods, st.mod_knob);
        apply_wheel(&mut s, &st.wheel, st.wheel_knob);
        if st.aphex.on {
            aphex_vary(spec, &mut s, note, &st.aphex);
        }
        locks.apply(&mut s);
        transpose(spec, &mut s, note as f64 * st.pitch_scale);
        s
    }

    fn note_sound(&self, note: i32, locks: &Locks, ghosted: bool, to: Option<(i32, f64)>) -> Sound {
        let st = &self.state;
        let in_kit = |n: i32| st.kit_on && st.slot(n).is_some();
        let mut s = match to {
            Some((b, f)) if st.aphex.on && !in_kit(note) && !in_kit(b) => {
                let a = self.resolve(note, &Locks::NONE, true);
                let b = self.resolve(b, &Locks::NONE, true);
                let mut s = morph(&self.shared.spec, &a, &b, f);
                locks.apply(&mut s);
                s
            }
            _ => self.resolve(note, locks, true),
        };
        if ghosted {
            ghost(&self.shared.spec, &mut s, note);
        }
        s
    }

    fn lock_reference(&self) -> Sound {
        let note = self.step_ref().note as i32;
        match self.state.slot(note) {
            Some(s) if self.state.kit_on => *s,
            _ => self.state.base,
        }
    }

    fn step_ref(&self) -> &Step {
        &self.state.seq.patterns[self.state.seq.edit][self.state.view.step]
    }
    fn step_mut(&mut self) -> &mut Step {
        let p = self.state.seq.edit;
        &mut self.state.seq.patterns[p][self.state.view.step]
    }

    fn key_index(&self) -> usize {
        (self.state.view.key - KEY_LO) as usize
    }

    /// The sound the pages show: a step's locked view, a kit slot, or the patch.
    fn view(&self) -> Sound {
        if self.state.view.plock {
            let mut s = self.lock_reference();
            self.step_ref().locks.apply(&mut s);
            return s;
        }
        match self.state.kit[self.key_index()] {
            Some(s) if self.state.view.target_key => s,
            _ => self.state.base,
        }
    }

    fn edit_sound(&mut self) -> &mut Sound {
        let i = self.key_index();
        match &mut self.state.kit[i] {
            Some(s) if self.state.view.target_key => s,
            _ => &mut self.state.base,
        }
    }

    /// Change a lockable value: in P-lock mode it becomes (or removes) a lock of the step.
    fn edit_field(&mut self, field: u16, v: f64) {
        if self.state.view.plock {
            let reference = get_field(&self.lock_reference(), field);
            let st = self.step_mut();
            if (reference - v).abs() < 1e-9 {
                st.locks.remove(field);
            } else {
                st.locks.set(field, v);
            }
        } else {
            set_field(self.edit_sound(), field, v);
        }
    }

    fn el_field(&self, f: u16) -> u16 {
        self.state.view.el as u16 * 64 + f
    }

    // ---- one element, step or mod row --------------------------------------------------------

    fn get_el(&self, s: &Sound, e: usize, f: ElField) -> f64 {
        let el = &s.el[e];
        match f {
            ElField::On => el.enabled as u8 as f64,
            ElField::Method => el.method as usize as f64,
            ElField::Gain => el.gain,
            ElField::Delay => el.delay_ms,
            ElField::Dur => el.dur_ms,
            ElField::Attack => el.attack_ms,
            ElField::Shape => el.shape.kind as usize as f64,
            ElField::ShapeAmt => el.shape.amount,
            ElField::Pan => el.pan,
            ElField::Width => el.width,
        }
    }

    fn set_el(&mut self, e: usize, f: ElField, v: f64) {
        let field = |f: u16| e as u16 * 64 + f;
        match f {
            // method and shaper are structural: not lockable
            ElField::Method => {
                if !self.state.view.plock {
                    let spec_shared = Arc::clone(&self.shared);
                    set_method(&spec_shared.spec, &mut self.edit_sound().el[e], v as usize);
                }
            }
            ElField::Shape => {
                if !self.state.view.plock {
                    self.edit_sound().el[e].shape.kind = shape_kind(v as usize);
                }
            }
            ElField::On => self.edit_field(field(F_ENABLED), v),
            ElField::Gain => self.edit_field(field(F_GAIN), v),
            ElField::Delay => self.edit_field(field(F_DELAY), v),
            ElField::Dur => self.edit_field(field(F_DUR), v),
            ElField::Attack => self.edit_field(field(F_ATTACK), v),
            ElField::ShapeAmt => self.edit_field(field(F_SHAPE), v),
            ElField::Pan => self.edit_field(field(F_PAN), v),
            ElField::Width => self.edit_field(field(F_WIDTH), v),
        }
    }

    fn get_step(&self, i: usize, f: StepField) -> f64 {
        let st = &self.state.seq.patterns[self.state.seq.edit][i];
        match f {
            StepField::Note => st.note as f64,
            StepField::Vel => st.vel,
            StepField::Prob => st.prob,
            StepField::Ratchet => st.ratchet as f64,
            StepField::Nudge => st.nudge,
            StepField::Morph => st.morph as u8 as f64,
            StepField::Ghost => st.ghost as u8 as f64,
            StepField::Chord(k) => match st.chord[k as usize] {
                NO_NOTE => -37.0,
                n => n as f64,
            },
        }
    }

    fn set_step(&mut self, i: usize, f: StepField, v: f64) {
        let p = self.state.seq.edit;
        let st = &mut self.state.seq.patterns[p][i];
        match f {
            StepField::Note => st.note = v as i8,
            StepField::Vel => st.vel = v,
            StepField::Prob => st.prob = v,
            StepField::Ratchet => st.ratchet = v as u8,
            StepField::Nudge => st.nudge = v,
            StepField::Morph => st.morph = v >= 0.5,
            StepField::Ghost => st.ghost = v >= 0.5,
            StepField::Chord(k) => st.chord[k as usize] = if v < -36.5 { NO_NOTE } else { v as i8 },
        }
    }

    /// The selected lane and its field (`None` is the on/off lane).
    fn lane(&self) -> Option<StepField> {
        LANES[self.state.view.lane.min(LANES.len() - 1)].1
    }

    fn get_mod(&self, r: usize, f: ModField) -> f64 {
        let m = &self.state.mods[r];
        match f {
            ModField::Used => m.used as u8 as f64,
            ModField::Element => m.el as f64 + 1.0,
            ModField::Target => m.target as f64,
            ModField::Depth => m.depth,
            ModField::Curve => m.curve as f64,
        }
    }

    fn set_mod(&mut self, r: usize, f: ModField, v: f64) {
        let m = &mut self.state.mods[r];
        match f {
            ModField::Used => m.used = v >= 0.5,
            ModField::Element => m.el = v as u8 - 1,
            ModField::Target => m.target = v as u8,
            // turning a depth up brings the row into play
            ModField::Depth => {
                m.depth = v;
                m.used |= v != 0.0;
            }
            ModField::Curve => m.curve = v as u8,
        }
    }

    // ---- presets and actions -----------------------------------------------------------------

    pub fn load_preset(&mut self, i: usize) {
        let i = i.min(self.presets.list.len().saturating_sub(1));
        let Some(p) = self.presets.list.get(i) else {
            return;
        };
        self.state.view.preset = i;
        self.state.base = p.sound;
        self.state.master = p.master;
        // as in the lab: a preset without a reverb gets the default, not the last preset's
        self.state.reverb = p.reverb.unwrap_or(DEFAULT_REVERB);
        self.state.view.target_key = false;
        self.before_chaos.clear();
        self.fresh_mods();
        self.dirty = true;
    }

    fn put_on_key(&mut self, key: i32, s: Sound) {
        if (KEY_LO..=KEY_HI).contains(&key) {
            self.state.kit[(key - KEY_LO) as usize] = Some(s);
        }
    }

    fn random_pattern(&mut self) {
        let r = &mut self.rng;
        let mut pool = [0i8; 6];
        let n = 3 + r.below(4);
        for v in pool.iter_mut().take(n) {
            *v = r.below(15) as i8 - 2;
        }
        let p = self.state.seq.edit;
        for (i, st) in self.state.seq.patterns[p].iter_mut().enumerate() {
            *st = Step::OFF;
            st.on = r.uniform()
                < if i % 4 == 0 {
                    0.85
                } else if i % 2 == 0 {
                    0.35
                } else {
                    0.22
                };
            st.note = if i % 4 == 0 && r.uniform() < 0.6 {
                0
            } else {
                pool[r.below(n)]
            };
            st.vel = if i % 4 == 0 {
                0.85 + 0.15 * r.uniform()
            } else {
                0.45 + 0.45 * r.uniform()
            };
            st.prob = if i % 4 == 0 || r.uniform() < 0.7 {
                1.0
            } else {
                0.4 + 0.5 * r.uniform()
            };
            st.ratchet = if r.uniform() < 0.08 {
                2 + r.below(3) as u8
            } else {
                1
            };
            st.nudge = if r.uniform() < 0.15 {
                (r.uniform() - 0.5) * 0.3
            } else {
                0.0
            };
        }
    }

    fn capture(&mut self) {
        // the last phrase: the trailing hits with no gap of 2.5 s or more
        let mut from = self.recorded.len().saturating_sub(1);
        while from > 0 && self.recorded[from].t - self.recorded[from - 1].t < 2.5 {
            from -= 1;
        }
        if seq::capture(&self.recorded[from..], self.bpm, &mut self.state.seq) {
            self.recorded.clear();
            self.state.seq_on = true;
            self.state.view.plock = false;
        }
    }

    /// Fill the mod table at random for the sound being played.
    fn new_mods(&mut self) {
        let seed = (self.rng.uniform() * 4e9) as u32;
        self.state.mods = random_mods(
            &self.shared.spec,
            &self.state.base,
            self.state.view.mod_count,
            self.state.view.mod_max,
            seed,
        );
    }

    /// Every new sound comes with its own mod table and the knob at zero, so it sounds as stored
    /// until the knob is turned. The old table stays reachable with "back".
    fn fresh_mods(&mut self) {
        if self.state.mods.iter().any(|m| m.used) {
            self.remember_mods();
        }
        self.new_mods();
        self.state.mod_knob = 0.0;
        // the beater wheel likewise; at zero it adds no beater to the sound
        self.new_wheel();
        self.state.wheel_knob = 0.0;
    }

    fn new_wheel(&mut self) {
        let seed = (self.rng.uniform() * 4e9) as u32;
        self.state.wheel = random_wheel(self.state.view.wheel_kinds, self.state.view.mod_max, seed);
    }

    /// Like the mod knob: an empty table is filled as the wheel is turned.
    fn turn_wheel(&mut self, v: f64) {
        if v != 0.0 && self.state.wheel.n_kinds == 0 {
            self.new_wheel();
        }
        self.state.wheel_knob = v;
    }

    /// The knob only scales the mod table, so turning it with an empty table fills the table first.
    fn turn_mod_knob(&mut self, v: f64) {
        if v != 0.0 && self.state.mods.iter().all(|m| !m.used) {
            self.new_mods();
        }
        self.state.mod_knob = v;
    }

    fn roll(&mut self, die: usize) {
        self.rolls[die] = self.die_frames() * params::DIE_STEPS as usize;
    }

    /// Set a die to `picture`, from where it rolls on to rest.
    fn show_die(&mut self, die: usize, picture: usize) {
        let steps = params::DIE_STEPS as usize;
        self.rolls[die] = match picture {
            0 => 0,
            p => (steps + 1 - p.min(steps)) * self.die_frames(),
        };
    }

    fn die_frames(&self) -> usize {
        ((self.sr * params::DIE_STEP_S) as usize).max(1)
    }

    /// The picture a die shows: 0 at rest.
    fn die(&self, die: usize) -> f64 {
        match self.rolls[die] {
            0 => 0.0,
            left => (params::DIE_STEPS - ((left - 1) / self.die_frames()) as i32).max(1) as f64,
        }
    }

    fn remember_mods(&mut self) {
        remember(&mut self.mod_sets, self.state.mods);
    }

    /// The next or previous method or shaper of the selected element, wrapping around.
    fn step_list(&mut self, field: ElField, up: bool) {
        let n = match field {
            ElField::Method => self.shared.spec.len(),
            _ => SHAPE_KINDS.len(),
        };
        let el = self.state.view.el;
        let now = self.get_el(&self.view(), el, field) as usize;
        let to = (now + if up { 1 } else { n - 1 }) % n;
        self.set_el(el, field, to as f64);
    }

    /// Every element gets a random method, random settings, a place in the stereo field and a time,
    /// with the gains sharing one level so the pile-up stays about as loud as a single sound.
    fn chaos(&mut self) {
        if self.before_chaos.len() == HISTORY {
            self.before_chaos.remove(0);
        }
        let now = (*self.edit_sound(), self.state.mods);
        self.before_chaos.push(now);
        let shared = Arc::clone(&self.shared);
        let spec = &shared.spec;
        let mut sound = now.0;
        let mut weights = [0.0; kd_engine::MAX_ELEMENTS];
        for (i, e) in sound.el.iter_mut().enumerate() {
            // the organ would hold for as long as the key is down, so it stays out
            let mut method = self.rng.below(spec.len() - 1);
            if Method::from_index(method) == Some(Method::Organ) {
                method = spec.len() - 1;
            }
            set_method(spec, e, method);
            e.enabled = true;
            for (k, p) in spec.params(method).iter().enumerate() {
                // a damper would turn the hit into a held note
                e.params[k] = match p.name.as_str() {
                    "release_ms" | "doublet" => 0.0,
                    _ => from_unit(p, self.rng.uniform()),
                };
            }
            weights[i] = 0.15 + 0.85 * self.rng.uniform();
            let late = self.rng.uniform();
            e.delay_ms = if i == 0 { 0.0 } else { 300.0 * late * late };
            e.dur_ms = 60.0 * 25.0_f64.powf(self.rng.uniform());
            e.attack_ms = 5.0 * self.rng.uniform() * self.rng.uniform();
            e.pan = 2.0 * self.rng.uniform() - 1.0;
            e.width = self.rng.uniform();
            e.shape.kind = shape_kind(self.rng.below(SHAPE_KINDS.len()));
            e.shape.amount = self.rng.uniform();
        }
        let total = weights.iter().map(|w| w * w).sum::<f64>().sqrt();
        for (e, w) in sound.el.iter_mut().zip(weights) {
            e.gain = w / total;
        }
        sound.choke = 0;
        *self.edit_sound() = sound;
        self.new_mods();
        self.state.mod_knob = 0.0;
    }

    /// The lab's dice for the sample math: one to three stages and a quirk.
    fn math_dice(&mut self) {
        self.math_before = Some(self.state.math);
        let used = 1 + self.rng.below(3);
        for (i, s) in self.state.math.stages.iter_mut().enumerate() {
            *s = Stage::OFF;
            if i < used {
                *s = Stage {
                    op: 1 + self.rng.below(OPS.len() - 1) as u8,
                    src: self.rng.below(3) as u8,
                    k: (self.rng.uniform() * 1500f64.ln()).exp().round() as u32,
                    amount: 0.2 + 0.7 * self.rng.uniform(),
                };
            }
        }
        self.state.math.quirk = self.rng.below(QUIRKS.len()) as u8;
        self.state.math.amount = 0.2 + 0.7 * self.rng.uniform();
        self.state.math.speed = self.rng.uniform();
        self.state.math.mix = 0.5 + 0.5 * self.rng.uniform();
    }

    fn get_math(&self, stage: usize, field: u8) -> f64 {
        let s = &self.state.math.stages[stage];
        match field {
            0 => s.op as f64,
            1 => s.src as f64,
            2 => fx::k_to_unit(s.k),
            _ => s.amount,
        }
    }

    fn set_math(&mut self, stage: usize, field: u8, v: f64) {
        let s = &mut self.state.math.stages[stage];
        match field {
            0 => s.op = v as u8,
            1 => s.src = v as u8,
            2 => s.k = fx::unit_to_k(v),
            _ => s.amount = v,
        }
    }

    /// Open a list for the cell that was tapped: `at` is the element (method, shaper) or mod row it
    /// belongs to; 15 leaves the selected element as it is.
    fn open_list(&mut self, list: usize, at: usize) {
        match list {
            1 | 2 if at < kd_engine::MAX_ELEMENTS => self.state.view.el = at,
            7 | 8 => self.state.view.mod_row = at.min(MODS - 1),
            19 | 20 => self.math_stage = at.min(STAGES - 1),
            _ => {}
        }
        self.popup = list;
    }

    /// Choosing from the open list closes it.
    fn chosen(&mut self, key: Key) {
        let list = match key {
            Key::Method => 1,
            Key::ShapeKind => 2,
            Key::BeaterKind => 3,
            Key::ReverbKind => 4,
            Key::Target => 5,
            Key::Steal => 6,
            Key::ModTarget => 7,
            Key::ModCurve => 8,
            Key::KitGroup => 9,
            Key::Pattern => 10,
            Key::Chain(i) => 11 + i as usize,
            Key::MathOpSel => 19,
            Key::MathSrcSel => 20,
            Key::Quirk => 21,
            _ => return,
        };
        if self.popup == list {
            self.popup = 0;
        }
    }

    fn step_beater(&mut self, by: usize) {
        if !self.state.view.plock {
            let kind = (self.view().beater.kind as usize + by) % BEATERS.len();
            self.edit_sound().beater.kind = BeaterKind::from_index(kind);
        }
    }

    fn action(&mut self, key: Key) {
        let n = self.presets.list.len();
        match key {
            Key::PrevPreset => self.load_preset((self.state.view.preset + n - 1) % n),
            Key::NextPreset => self.load_preset((self.state.view.preset + 1) % n),
            Key::RandomPreset => {
                let i = self.rng.below(n);
                self.load_preset(i);
            }
            Key::Init => {
                self.state.base = Sound::empty(&self.shared.spec);
                self.state.view.target_key = false;
                self.before_chaos.clear();
                self.fresh_mods();
            }
            Key::Reroll => {
                remember(&mut self.seeds, self.state.aphex.seed);
                self.state.aphex.seed = 1 + self.rng.below(999) as u32;
            }
            Key::RerollBack => {
                if let Some(seed) = self.seeds.pop() {
                    self.state.aphex.seed = seed;
                }
            }
            Key::Chaos => {
                if self.armed > 0 {
                    self.armed = 0;
                    self.chaos();
                } else {
                    self.armed = (self.sr * DOUBLE_TAP_S) as usize;
                }
            }
            Key::MathTap => {
                if self.math_armed > 0 {
                    self.math_armed = 0;
                    self.math_open = !self.math_open;
                } else {
                    self.math_armed = (self.sr * DOUBLE_TAP_S) as usize;
                }
            }
            Key::MathDice => self.math_dice(),
            Key::MathUndo => {
                if let Some(m) = self.math_before.take() {
                    self.state.math = m;
                }
            }
            Key::MathOff => self.state.math = MathSettings::OFF,
            Key::MathStart(i) => self.state.math.stages = fx::start_stages(i as usize),
            Key::ModsBack => {
                if let Some((sound, mods)) = self.before_chaos.pop() {
                    *self.edit_sound() = sound;
                    self.state.mods = mods;
                } else if let Some(mods) = self.mod_sets.pop() {
                    self.state.mods = mods;
                }
            }
            Key::BeaterPrev => self.step_beater(BEATERS.len() - 1),
            Key::BeaterNext => self.step_beater(1),
            Key::MethodPrev => self.step_list(ElField::Method, false),
            Key::MethodNext => self.step_list(ElField::Method, true),
            Key::ShapePrev => self.step_list(ElField::Shape, false),
            Key::ShapeNext => self.step_list(ElField::Shape, true),
            Key::Adopt => {
                aphex_vary(
                    &self.shared.spec,
                    &mut self.state.base,
                    self.last_note,
                    &self.state.aphex,
                );
                self.state.aphex.on = false;
            }
            Key::RandMods => {
                self.remember_mods();
                self.new_mods();
                self.roll(0);
            }
            Key::ClearMods => {
                self.remember_mods();
                self.state.mods = [Mod::default(); MODS];
            }
            Key::RandWheel => {
                self.new_wheel();
                self.roll(1);
                // with no beater there is nothing to hear until the wheel turns: pick one
                if !self.state.view.plock && self.view().beater.kind == BeaterKind::None {
                    let kind = 1 + self.rng.below(BEATERS.len() - 1);
                    let beater = &mut self.edit_sound().beater;
                    beater.kind = BeaterKind::from_index(kind);
                    beater.layer = beater.layer.max(0.5);
                }
            }
            Key::ClearWheel => self.state.wheel = Wheel::default(),
            Key::KitStore => {
                let s = self.resolve(self.state.view.key, &Locks::NONE, false);
                self.put_on_key(self.state.view.key, s);
            }
            Key::KitPreset => {
                if let Some(p) = self.presets.list.get(self.state.view.preset) {
                    let s = p.sound;
                    self.put_on_key(self.state.view.key, s);
                }
            }
            Key::KitClear => {
                let i = self.key_index();
                self.state.kit[i] = None;
            }
            Key::AutoKit => {
                self.state.kit.fill(None);
                let mut key = 0;
                for i in 0..n {
                    if self.presets.list[i].group == self.state.view.group && key < 24 {
                        let s = self.presets.list[i].sound;
                        self.put_on_key(key, s);
                        key += 1;
                    }
                }
                self.state.kit_on = true;
            }
            Key::ClearKit => self.state.kit.fill(None),
            Key::ClearLocks => self.step_mut().locks = Locks::NONE,
            Key::ClearPattern => {
                let p = self.state.seq.edit;
                self.state.seq.patterns[p] = [Step::OFF; STEPS];
            }
            Key::CopyPattern => {
                let p = self.state.seq.edit;
                self.state.seq.patterns[(p + 1) % 4] = self.state.seq.patterns[p];
            }
            Key::RandomPattern => self.random_pattern(),
            Key::Capture => self.capture(),
            _ => {}
        }
    }

    // ---- parameters --------------------------------------------------------------------------

    /// Plain value of parameter `i`.
    pub fn get(&self, i: usize) -> f64 {
        let Some(def) = self.defs.get(i) else {
            return 0.0;
        };
        if def.button {
            return 0.0;
        }
        let b = |v: bool| v as u8 as f64;
        let st = &self.state;
        let spec = &self.shared.spec;
        match def.key {
            Key::Scope(kind, i) => {
                let shown: &[u8] = match kind {
                    0 => &self.scope.shown_wet,
                    1 => &self.scope.shown_dry,
                    _ => &self.scope.shown_curve,
                };
                f64::from(shown.get(i as usize).copied().unwrap_or(0))
            }
            Key::Formula(_) => 0.0,
            Key::Master => st.master,
            Key::Preset => self.state.view.preset as f64,
            Key::Popup => self.popup as f64,
            Key::RowMethod => self.row_method(self.state.view.mod_row) as f64,
            Key::ModDie => self.die(0),
            Key::Grain(i) => fx::grain_get(&st.grain, i as usize),
            Key::Freeze => b(st.grain.freeze),
            Key::TuneAmount => st.tune.amount,
            Key::TuneNote => st.tune.note,
            Key::TuneRing => st.tune.ring,
            Key::Quirk => st.math.quirk as f64,
            Key::QuirkAmount => st.math.amount,
            Key::QuirkSpeed => st.math.speed,
            Key::QuirkMix => st.math.mix,
            Key::Math(i, field) => self.get_math(i as usize, field),
            Key::MathOpSel => self.get_math(self.math_stage, 0),
            Key::MathSrcSel => self.get_math(self.math_stage, 1),
            Key::MathOpen => b(self.math_open),
            Key::WheelDie => self.die(1),
            Key::Target => b(self.state.view.target_key),
            Key::Element => self.state.view.el as f64 + 1.0,
            Key::Method => self.get_el(&self.view(), st.view.el, ElField::Method),
            Key::ElOn => self.get_el(&self.view(), st.view.el, ElField::On),
            Key::Gain => self.get_el(&self.view(), st.view.el, ElField::Gain),
            Key::Delay => self.get_el(&self.view(), st.view.el, ElField::Delay),
            Key::Dur => self.get_el(&self.view(), st.view.el, ElField::Dur),
            Key::Attack => self.get_el(&self.view(), st.view.el, ElField::Attack),
            Key::ShapeKind => self.get_el(&self.view(), st.view.el, ElField::Shape),
            Key::ShapeAmt => self.get_el(&self.view(), st.view.el, ElField::ShapeAmt),
            Key::Pan => self.get_el(&self.view(), st.view.el, ElField::Pan),
            Key::Width => self.get_el(&self.view(), st.view.el, ElField::Width),
            Key::El(e, f) => self.get_el(&self.view(), e as usize, f),
            Key::StepCell(i, f) => self.get_step(i as usize, f),
            Key::Locks(i) => st.seq.patterns[st.seq.edit][i as usize].locks.n as f64,
            Key::ModCell(r, f) => self.get_mod(r as usize, f),
            Key::KitUsed(k) => b(st.kit[k as usize].is_some()),
            Key::LaneSel => st.view.lane as f64,
            Key::Lane(i) => match self.lane() {
                None => b(st.seq.patterns[st.seq.edit][i as usize].on),
                Some(f) => {
                    let (_, lo, hi) = params::step_range(f);
                    (self.get_step(i as usize, f) - lo) / (hi - lo)
                }
            },
            Key::Slot(k) => {
                let e = self.view().el[self.state.view.el];
                spec.params(e.method as usize)
                    .get(k as usize)
                    .map_or(0.0, |p| to_unit(p, e.params[k as usize]))
            }
            Key::BeaterKind => self.view().beater.kind as usize as f64,
            Key::Hardness => self.view().beater.hardness,
            Key::Layer => self.view().beater.layer,
            Key::Tone => self.view().beater.tone,
            Key::Choke => self.view().choke as f64,
            Key::ReverbKind => st.reverb.kind as usize as f64,
            Key::ReverbTime => st.reverb.time,
            Key::ReverbMix => st.reverb.mix,
            Key::ReverbDamp => st.reverb.damp,
            Key::Steal => b(st.quietest),
            Key::Duck => st.duck,
            Key::PitchScale => st.pitch_scale,
            Key::Aphex => b(st.aphex.on),
            Key::AphexSeed => st.aphex.seed as f64,
            Key::AphexDepth => st.aphex.depth,
            Key::AphexBeaters => b(st.aphex.beaters),
            Key::ModKnob => st.mod_knob,
            Key::ModCount => self.state.view.mod_count as f64,
            Key::ModMax => self.state.view.mod_max,
            Key::ModRow => self.state.view.mod_row as f64 + 1.0,
            Key::ModUsed => b(st.mods[self.state.view.mod_row].used),
            Key::ModElement => st.mods[self.state.view.mod_row].el as f64 + 1.0,
            Key::ModTarget => st.mods[self.state.view.mod_row].target as f64,
            Key::ModDepth => st.mods[self.state.view.mod_row].depth,
            Key::ModCurve => st.mods[self.state.view.mod_row].curve as f64,
            Key::WheelKnob => st.wheel_knob,
            Key::WheelKinds => self.state.view.wheel_kinds as f64,
            Key::KitOn => b(st.kit_on),
            Key::KitKey => self.state.view.key as f64,
            Key::KitGroup => self.state.view.group as f64,
            Key::SeqOn => b(st.seq_on),
            Key::Pattern => st.seq.edit as f64,
            Key::Swing => st.seq.swing,
            Key::Chain(k) => st.seq.chain[k as usize] as f64,
            Key::StepOn(k) => b(st.seq.patterns[st.seq.edit][k as usize].on),
            Key::Step => self.state.view.step as f64 + 1.0,
            Key::Note => self.step_ref().note as f64,
            Key::Vel => self.step_ref().vel,
            Key::Prob => self.step_ref().prob,
            Key::Ratchet => self.step_ref().ratchet as f64,
            Key::Nudge => self.step_ref().nudge,
            Key::Morph => b(self.step_ref().morph),
            Key::Ghost => b(self.step_ref().ghost),
            Key::Chord(k) => match self.step_ref().chord[k as usize] {
                NO_NOTE => -37.0,
                n => n as f64,
            },
            Key::PLock => b(self.state.view.plock),
            Key::Record => b(self.state.view.record),
            _ => 0.0,
        }
    }

    /// A control moved.
    pub fn set(&mut self, i: usize, v: f64) {
        let Some(def) = self.defs.get(i) else { return };
        let (key, button) = (def.key, def.button);
        let v = v.clamp(def.min, def.max);
        let v = if def.kind == Kind::Float {
            v
        } else {
            v.round()
        };
        self.dirty = true;
        if button {
            if v >= 0.5 {
                self.action(key);
            }
            return;
        }
        let on = v >= 0.5;
        let n = v as usize;
        self.chosen(key);
        match key {
            Key::Master => self.state.master = v,
            Key::Preset => self.load_preset(n),
            Key::Popup => self.popup = n,
            Key::MathOpen => self.math_open = on,
            Key::Grain(i) => fx::grain_set(&mut self.state.grain, i as usize, v),
            Key::Freeze => self.state.grain.freeze = on,
            Key::TuneAmount => self.state.tune.amount = v,
            Key::TuneNote => self.state.tune.note = v,
            Key::TuneRing => self.state.tune.ring = v,
            Key::Quirk => {
                self.state.math.quirk = n as u8;
                if self.state.math.mix <= 0.0 {
                    self.state.math.mix = 1.0;
                }
            }
            Key::QuirkAmount => self.state.math.amount = v,
            Key::QuirkSpeed => self.state.math.speed = v,
            Key::QuirkMix => self.state.math.mix = v,
            Key::Math(i, field) => self.set_math(i as usize, field, v),
            Key::MathOpSel => self.set_math(self.math_stage, 0, v),
            Key::MathSrcSel => self.set_math(self.math_stage, 1, v),
            Key::Pick if n >= 16 => self.open_list(n / 16, n % 16),
            // a project saved mid roll finishes the roll when it is opened
            Key::ModDie => self.show_die(0, n),
            Key::WheelDie => self.show_die(1, n),
            Key::Target => self.state.view.target_key = on,
            Key::Element => self.state.view.el = n - 1,
            Key::Method => self.set_el(self.state.view.el, ElField::Method, v),
            Key::ElOn => self.set_el(self.state.view.el, ElField::On, v),
            Key::Gain => self.set_el(self.state.view.el, ElField::Gain, v),
            Key::Delay => self.set_el(self.state.view.el, ElField::Delay, v),
            Key::Dur => self.set_el(self.state.view.el, ElField::Dur, v),
            Key::Attack => self.set_el(self.state.view.el, ElField::Attack, v),
            Key::ShapeKind => self.set_el(self.state.view.el, ElField::Shape, v),
            Key::ShapeAmt => self.set_el(self.state.view.el, ElField::ShapeAmt, v),
            Key::Pan => self.set_el(self.state.view.el, ElField::Pan, v),
            Key::Width => self.set_el(self.state.view.el, ElField::Width, v),
            // editing a cell of a table points the Q-Links at its row
            Key::El(e, f) => {
                self.state.view.el = e as usize;
                self.set_el(e as usize, f, v);
            }
            Key::StepCell(i, f) => {
                if let Some(lane) = LANES.iter().position(|l| l.1 == Some(f)) {
                    self.state.view.lane = lane;
                }
                self.set_step(i as usize, f, v);
            }
            Key::ModCell(r, f) => self.set_mod(r as usize, f, v),
            Key::LaneSel => self.state.view.lane = n,
            Key::Lane(i) => match self.lane() {
                None => {
                    let p = self.state.seq.edit;
                    self.state.seq.patterns[p][i as usize].on = v >= 0.5;
                }
                Some(f) => {
                    let (kind, lo, hi) = params::step_range(f);
                    let value = lo + v * (hi - lo);
                    let value = if kind == Kind::Float {
                        value
                    } else {
                        value.round()
                    };
                    self.set_step(i as usize, f, value);
                }
            },
            // shown only: how many locks a step has, and which keys hold a sound
            Key::Locks(_) | Key::KitUsed(_) => {}
            Key::Slot(k) => {
                let method = self.view().el[self.state.view.el].method as usize;
                if let Some(value) = self
                    .shared
                    .spec
                    .params(method)
                    .get(k as usize)
                    .map(|p| from_unit(p, v))
                {
                    self.edit_field(self.el_field(F_PARAM + k as u16), value);
                }
            }
            Key::BeaterKind => {
                if !self.state.view.plock {
                    self.edit_sound().beater.kind =
                        BeaterKind::from_index(n.min(BEATERS.len() - 1));
                }
            }
            Key::Hardness => self.edit_field(BEATER_KEY, v),
            Key::Layer => self.edit_field(BEATER_KEY + 1, v),
            Key::Tone => self.edit_field(BEATER_KEY + 2, v),
            Key::Choke => self.edit_field(CHOKE_KEY, v),
            Key::ReverbKind => self.state.reverb.kind = ReverbKind::from_index(n),
            Key::ReverbTime => self.state.reverb.time = v,
            Key::ReverbMix => {
                self.state.reverb.mix = v;
                // many presets have the reverb off: turning its mix up must still be heard
                if v > 0.0 && self.state.reverb.kind == ReverbKind::Off {
                    self.state.reverb.kind = ReverbKind::Hall;
                }
            }
            Key::ReverbDamp => self.state.reverb.damp = v,
            Key::Steal => self.state.quietest = on,
            Key::Duck => self.state.duck = v,
            Key::PitchScale => self.state.pitch_scale = v,
            Key::Aphex => self.state.aphex.on = on,
            Key::AphexSeed => self.state.aphex.seed = n as u32,
            Key::AphexDepth => self.state.aphex.depth = v,
            Key::AphexBeaters => self.state.aphex.beaters = on,
            Key::ModKnob => self.turn_mod_knob(v),
            Key::ModCount => self.state.view.mod_count = n,
            Key::ModMax => self.state.view.mod_max = v,
            Key::ModRow => self.state.view.mod_row = n - 1,
            Key::ModUsed => self.state.mods[self.state.view.mod_row].used = on,
            Key::ModElement => self.state.mods[self.state.view.mod_row].el = n as u8 - 1,
            // the popup has a cell for every slot; a slot the method does not have does nothing
            Key::ModTarget => {
                let row = self.state.view.mod_row;
                let slots = self.shared.spec.params(self.row_method(row) as usize).len();
                if n < slots + 2 {
                    self.state.mods[row].target = n as u8;
                }
            }
            Key::ModDepth => self.state.mods[self.state.view.mod_row].depth = v,
            Key::ModCurve => self.state.mods[self.state.view.mod_row].curve = n as u8,
            Key::WheelKnob => self.turn_wheel(v),
            Key::WheelKinds => self.state.view.wheel_kinds = n,
            Key::KitOn => self.state.kit_on = on,
            Key::KitKey => self.state.view.key = v as i32,
            Key::KitGroup => self.state.view.group = n,
            Key::SeqOn => self.state.seq_on = on,
            Key::Pattern => self.state.seq.edit = n,
            Key::Swing => self.state.seq.swing = v,
            Key::Chain(k) => self.state.seq.chain[k as usize] = n as u8,
            Key::StepOn(k) => {
                self.state.view.lane = 0;
                let p = self.state.seq.edit;
                self.state.seq.patterns[p][k as usize].on = on;
            }
            Key::Step => self.state.view.step = n - 1,
            Key::Note => self.step_mut().note = v as i8,
            Key::Vel => self.step_mut().vel = v,
            Key::Prob => self.step_mut().prob = v,
            Key::Ratchet => self.step_mut().ratchet = n as u8,
            Key::Nudge => self.step_mut().nudge = v,
            Key::Morph => self.step_mut().morph = on,
            Key::Ghost => self.step_mut().ghost = on,
            Key::Chord(k) => {
                self.step_mut().chord[k as usize] = if v < -36.5 { NO_NOTE } else { v as i8 }
            }
            Key::PLock => self.state.view.plock = on,
            Key::Record => {
                if on && !self.state.view.record {
                    self.recorded.clear();
                }
                self.state.view.record = on;
            }
            _ => {}
        }
    }

    /// Current screen name of parameter `i` (method parameter slots follow the element's method).
    pub fn name(&self, i: usize) -> &str {
        let Some(def) = self.defs.get(i) else {
            return "";
        };
        match def.key {
            Key::Slot(k) => {
                let m = self.view().el[self.state.view.el].method as usize;
                self.shared
                    .spec
                    .params(m)
                    .get(k as usize)
                    .map_or("-", |p| p.name.as_str())
            }
            _ => &def.name,
        }
    }

    // ---- playing -----------------------------------------------------------------------------

    fn push(&mut self, frame: u64, sound: Option<Sound>, vel: f64, note: i32) {
        if self.pending.len() == self.pending.capacity() {
            return;
        }
        let at = self.pending.partition_point(|p| p.frame <= frame);
        self.pending.insert(
            at,
            Pending {
                frame,
                sound,
                vel,
                note,
            },
        );
    }

    /// A MIDI message `offset` frames into the next block.
    pub fn midi(&mut self, status: u8, d1: u8, d2: u8, offset: usize) {
        match status & 0xf0 {
            0x90 if d2 > 0 => {
                let note = d1 as i32 - ROOT_KEY;
                let vel = d2 as f64 / 127.0;
                self.last_note = note;
                let frame = self.pos + offset as u64;
                let mut s = self.note_sound(note, &Locks::NONE, false, None);
                // the pedal holds damped sounds; for one-shots it makes ghost notes
                let ghosted = self.sustain && !damped(&s);
                if ghosted {
                    s = self.note_sound(note, &Locks::NONE, true, None);
                }
                self.sustained.retain(|&n| n != note);
                let v = if ghosted { vel * GHOST_VEL } else { vel };
                self.push(frame, Some(s), v, note);
                if self.state.view.record && (-36..=36).contains(&note) {
                    if self.recorded.len() == self.recorded.capacity() {
                        self.recorded.remove(0);
                    }
                    self.recorded.push(Played {
                        t: frame as f64 / self.sr,
                        note: note as i8,
                        vel,
                        ghost: ghosted,
                    });
                }
            }
            // key up (or a note on at velocity 0): damps the sounds that have a damper
            0x80 | 0x90 => {
                let note = d1 as i32 - ROOT_KEY;
                if !self.sustain {
                    self.push(self.pos + offset as u64, None, 0.0, note);
                } else if self.sustained.len() < self.sustained.capacity()
                    && !self.sustained.contains(&note)
                {
                    self.sustained.push(note);
                }
            }
            // the sustain pedal holds damped sounds, and means ghost notes (the lab's Shift) for the rest
            0xb0 if d1 == 64 => {
                self.sustain = d2 >= 64;
                if !self.sustain {
                    while let Some(n) = self.sustained.pop() {
                        self.push(self.pos + offset as u64, None, 0.0, n);
                    }
                }
            }
            0xb0 => {
                // the mod wheel also switches the organ's rotary speaker, as in the lab
                if d1 == 1 {
                    self.engine.set_rotary_fast(Some(d2 >= 64));
                }
                let u = d2 as f64 / 127.0;
                match d1 {
                    // on an organ the wheel is first of all the rotary switch: no new table for it
                    1 if self
                        .state
                        .base
                        .el
                        .iter()
                        .any(|e| e.enabled && e.method == Method::Organ) =>
                    {
                        self.state.mod_knob = u * 2.0 - 1.0
                    }
                    1 => self.turn_mod_knob(u * 2.0 - 1.0),
                    2 => self.turn_wheel(u * 2.0 - 1.0),
                    7 => self.state.master = u,
                    _ => return,
                }
                self.dirty = true;
            }
            _ => {}
        }
    }

    /// Schedule the lab sequencer's hits whose beat falls in [b0, b1).
    fn schedule(&mut self, b0: f64, b1: f64, of: u64, ob: f64, per_frame: f64, end: u64) {
        let first = (b0 / 4.0).floor() as i64;
        let last = (b1 / 4.0).floor() as i64;
        for bar in first.max(0)..=last {
            let (chain, n) = self.state.seq.chain_of();
            let pattern = chain[bar as usize % n];
            for i in 0..STEPS {
                let st = self.state.seq.patterns[pattern][i];
                if !st.on {
                    continue;
                }
                let swing = if i % 2 == 1 {
                    self.state.seq.swing
                } else {
                    0.0
                };
                let t0 = (i as f64 + swing + st.nudge.clamp(-0.5, 0.5)).max(0.0);
                let ratchet = st.ratchet.clamp(1, 4) as usize;
                // the same roll for the same step of the same bar, whatever the block size
                let mut roll = Rng::new((bar as u32).wrapping_mul(131).wrapping_add(i as u32));
                if roll.uniform() >= st.prob {
                    continue;
                }
                let (note, glide) = self.state.seq.step_note(bar as usize, i);
                let mut notes = [note; 4];
                let mut k = 1;
                if !st.morph {
                    for &c in st.chord.iter().filter(|&&c| c != NO_NOTE) {
                        notes[k] = c as i32;
                        k += 1;
                    }
                }
                let together = k > 1 && ratchet == 1;
                for j in 0..if together { k } else { ratchet } {
                    let step_t = t0
                        + if together {
                            0.0
                        } else {
                            j as f64 / ratchet as f64
                        };
                    let beat = bar as f64 * 4.0 + step_t / 4.0;
                    if beat < b0 || beat >= b1 {
                        continue;
                    }
                    let mut vel = if together {
                        st.vel / (k as f64).sqrt()
                    } else if j == 0 {
                        st.vel
                    } else {
                        st.vel * 0.75
                    };
                    if st.ghost {
                        vel *= GHOST_VEL;
                    }
                    let s = self.note_sound(notes[j % k], &st.locks, st.ghost, glide);
                    let frame = of + ((beat - ob) / per_frame).round().max(0.0) as u64;
                    self.push(frame.clamp(self.pos, end - 1), Some(s), vel, NO_KEY);
                }
            }
        }
    }

    fn start(&mut self, mut s: Sound, vel: f64, note: i32) {
        self.norms.fill(&mut s);
        self.engine.patch = s.el;
        self.engine.beater = s.beater;
        self.engine.choke = s.choke;
        self.scope.start(&mut self.engine.probe);
        self.engine.trigger_note(vel, note);
    }

    /// Ask for the normalisation gains the next notes will need, before they are played.
    pub fn prewarm(&mut self) {
        for note in -12..=12 {
            let mut s = self.note_sound(note, &Locks::NONE, false, None);
            self.norms.fill(&mut s);
        }
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], transport: Option<Transport>) {
        let n = l.len().min(r.len());
        self.armed = self.armed.saturating_sub(n);
        self.math_armed = self.math_armed.saturating_sub(n);
        for die in 0..self.rolls.len() {
            if self.rolls[die] > 0 {
                let shown = self.die(die);
                self.rolls[die] = self.rolls[die].saturating_sub(n);
                self.dirty |= self.die(die) != shown;
            }
        }
        self.norms.collect();
        let st = &self.state;
        self.engine.master = st.master;
        self.engine.reverb = st.reverb;
        self.engine.duck = st.duck;
        self.engine.grain = st.grain;
        self.engine.tune = st.tune;
        self.engine.math = st.math;
        self.engine.steal = if st.quietest {
            Steal::Quietest
        } else {
            Steal::Oldest
        };
        if let Some(t) = transport {
            if t.tempo > 0.0 {
                self.bpm = t.tempo;
            }
        }
        match transport.filter(|t| t.playing && t.tempo > 0.0 && self.state.seq_on) {
            Some(t) => {
                let per_frame = t.tempo / 60.0 / self.sr;
                let end = self.pos + n as u64;
                let keep = self.origin.filter(|&(ob, of, ot)| {
                    ot == t.tempo
                        && (ob + (self.pos - of) as f64 * per_frame - t.beat).abs()
                            <= 2.0 * per_frame
                });
                let (ob, of, _) = *self
                    .origin
                    .insert(keep.unwrap_or((t.beat, self.pos, t.tempo)));
                let b0 = ob + (self.pos - of) as f64 * per_frame;
                let b1 = ob + (end - of) as f64 * per_frame;
                if n > 0 {
                    self.schedule(b0, b1, of, ob, per_frame, end);
                }
            }
            None => self.origin = None,
        }
        let mut done = 0;
        while done < n {
            while self.pending.first().is_some_and(|p| p.frame <= self.pos) {
                let p = self.pending.remove(0);
                match p.sound {
                    Some(sound) => self.start(sound, p.vel, p.note),
                    None => self.engine.release(p.note),
                }
            }
            let mut m = n - done;
            if let Some(p) = self.pending.first() {
                m = m.min((p.frame - self.pos) as usize);
            }
            // short pieces, so the waveform's bars are fine enough
            m = m.min(128);
            self.engine
                .process_stereo(&mut l[done..done + m], &mut r[done..done + m]);
            self.dirty |= self.scope.feed(
                &l[done..done + m],
                &r[done..done + m],
                &mut self.engine.probe,
                self.sr,
            );
            done += m;
            self.pos += m as u64;
        }
        // Settings far outside a sound's range (a pitch past Nyquist) can blow a filter up.
        // Never hand that to the MPC: drop the block and start the voices and reverb again.
        if !l[..n].iter().chain(&r[..n]).all(|v| v.is_finite()) {
            l[..n].fill(0.0);
            r[..n].fill(0.0);
            self.engine.reset();
        }
    }
}
