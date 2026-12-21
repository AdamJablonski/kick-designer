//! The plugin's parameter table. Every control of the lab is one of these; the C++ shim declares
//! them to the MPC and mirrors their values. Ids are saved in projects: never rename one.
use crate::seq::{CHAIN, STEPS};
use crate::sound::{CURVES, MODS};
use crate::state::{KEY_HI, KEY_LO};
use kd_host::{BEATERS, REVERBS};

/// Method parameter slots shown for the selected element (the largest method has 25).
pub const SLOTS: usize = 25;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Float = 0,
    Int = 1,
    Bool = 2,
    Choice = 3,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Master,
    Preset,
    PrevPreset,
    NextPreset,
    RandomPreset,
    Init,
    Target,
    Element,
    Method,
    ElOn,
    Gain,
    Delay,
    Dur,
    Attack,
    ShapeKind,
    ShapeAmt,
    Pan,
    Width,
    Slot(u8),
    BeaterKind,
    Hardness,
    Layer,
    Tone,
    Choke,
    ReverbKind,
    ReverbTime,
    ReverbMix,
    ReverbDamp,
    Steal,
    Duck,
    PitchScale,
    Aphex,
    AphexSeed,
    AphexDepth,
    AphexBeaters,
    Reroll,
    Adopt,
    ModKnob,
    RandMods,
    ModCount,
    ModMax,
    ClearMods,
    ModRow,
    ModUsed,
    ModElement,
    ModTarget,
    ModDepth,
    ModCurve,
    WheelKnob,
    RandWheel,
    WheelKinds,
    ClearWheel,
    KitOn,
    KitKey,
    KitStore,
    KitPreset,
    KitClear,
    KitGroup,
    AutoKit,
    ClearKit,
    SeqOn,
    Pattern,
    Swing,
    Chain(u8),
    StepOn(u8),
    Step,
    Note,
    Vel,
    Prob,
    Ratchet,
    Nudge,
    Morph,
    Ghost,
    Chord(u8),
    PLock,
    ClearLocks,
    ClearPattern,
    CopyPattern,
    RandomPattern,
    Record,
    Capture,
}

pub struct Def {
    pub key: Key,
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub min: f64,
    pub max: f64,
    /// Newline-separated, for `Kind::Choice`.
    pub choices: Vec<String>,
    /// Momentary button: the action runs when it is switched on, then it switches itself off.
    pub button: bool,
    pub log: bool,
}

struct Table(Vec<Def>);

impl Table {
    fn add(&mut self, key: Key, id: &str, name: &str, kind: Kind, min: f64, max: f64) -> &mut Def {
        self.0.push(Def {
            key,
            id: id.into(),
            name: name.into(),
            kind,
            min,
            max,
            choices: Vec::new(),
            button: false,
            log: false,
        });
        self.0.last_mut().expect("just pushed")
    }
    fn float(&mut self, key: Key, id: &str, name: &str, min: f64, max: f64) -> &mut Def {
        self.add(key, id, name, Kind::Float, min, max)
    }
    fn int(&mut self, key: Key, id: &str, name: &str, min: i32, max: i32) {
        self.add(key, id, name, Kind::Int, min as f64, max as f64);
    }
    fn bool(&mut self, key: Key, id: &str, name: &str) {
        self.add(key, id, name, Kind::Bool, 0.0, 1.0);
    }
    fn button(&mut self, key: Key, id: &str, name: &str) {
        self.add(key, id, name, Kind::Bool, 0.0, 1.0).button = true;
    }
    fn choice(&mut self, key: Key, id: &str, name: &str, c: Vec<String>) {
        let max = c.len().saturating_sub(1) as f64;
        self.add(key, id, name, Kind::Choice, 0.0, max).choices = c;
    }
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// `methods`, `presets`, `groups`: the names the choice parameters list.
pub fn table(methods: Vec<String>, presets: Vec<String>, groups: Vec<String>) -> Vec<Def> {
    use Key as K;
    let mut t = Table(Vec::new());
    // parameter 0 is nudged by the MPC on every load, so it is the master volume
    t.float(K::Master, "master", "Master", 0.0, 2.0);
    t.choice(K::Preset, "preset", "Preset", presets);
    t.button(K::PrevPreset, "prev", "Prev");
    t.button(K::NextPreset, "next", "Next");
    t.button(K::RandomPreset, "rndpreset", "Random");
    t.button(K::Init, "init", "Init Patch");
    t.choice(
        K::Target,
        "target",
        "Editing",
        strings(&["Patch", "Kit Key"]),
    );
    t.int(K::Element, "el", "Element", 1, 10);
    t.choice(K::Method, "method", "Method", methods);
    t.bool(K::ElOn, "el_on", "Element On");
    t.float(K::Gain, "gain", "Gain", 0.0, 4.0);
    t.float(K::Delay, "delay", "Delay ms", 0.0, 500.0);
    t.float(K::Dur, "dur", "Length ms", 1.0, 4000.0).log = true;
    t.float(K::Attack, "attack", "Attack ms", 0.0, 5.0);
    t.choice(
        K::ShapeKind,
        "shape",
        "Shaper",
        strings(&kd_dsp::shaper::SHAPE_KINDS),
    );
    t.float(K::ShapeAmt, "shape_amt", "Shape Amt", 0.0, 1.0);
    t.float(K::Pan, "pan", "Pan", -1.0, 1.0);
    t.float(K::Width, "width", "Width", 0.0, 1.0);
    for i in 0..SLOTS {
        t.float(
            K::Slot(i as u8),
            &format!("p{}", i + 1),
            &format!("P{}", i + 1),
            0.0,
            1.0,
        );
    }
    t.choice(K::BeaterKind, "beater", "Beater", strings(&BEATERS));
    t.float(K::Hardness, "hardness", "Hardness", 0.0, 1.0);
    t.float(K::Layer, "layer", "Tick", 0.0, 4.0);
    t.float(K::Tone, "tone", "Tone", 0.0, 1.0);
    t.int(K::Choke, "choke", "Choke", 0, 8);
    t.choice(K::ReverbKind, "reverb", "Reverb", strings(&REVERBS));
    t.float(K::ReverbTime, "rvtime", "Rev Time", 0.1, 12.0).log = true;
    t.float(K::ReverbMix, "rvmix", "Rev Mix", 0.0, 1.0);
    t.float(K::ReverbDamp, "rvdamp", "Rev Damp", 0.0, 0.98);
    t.choice(
        K::Steal,
        "steal",
        "Voice Steal",
        strings(&["oldest", "quietest"]),
    );
    t.float(K::Duck, "duck", "Duck", 0.0, 1.0);
    t.float(K::PitchScale, "pscale", "Pitch Scale", -4.0, 4.0);
    t.bool(K::Aphex, "aphex", "Aphex");
    t.int(K::AphexSeed, "apseed", "Aphex Seed", 1, 999);
    t.float(K::AphexDepth, "apdepth", "Aphex Depth", 0.0, 1.0);
    t.bool(K::AphexBeaters, "apbeat", "Aphex Beat");
    t.button(K::Reroll, "reroll", "Reroll");
    t.button(K::Adopt, "adopt", "Adopt Note");
    t.float(K::ModKnob, "knob", "Mod Knob", -1.0, 1.0);
    t.button(K::RandMods, "rndmods", "Rand Mods");
    t.int(K::ModCount, "modcount", "Mod Count", 1, MODS as i32);
    t.float(K::ModMax, "modmax", "Mod Range", 0.0, 1.0);
    t.button(K::ClearMods, "clrmods", "Clear Mods");
    t.int(K::ModRow, "modrow", "Mod Row", 1, MODS as i32);
    t.bool(K::ModUsed, "modused", "Row On");
    t.int(K::ModElement, "model", "Row Elem", 1, 10);
    let mut targets = strings(&["gain", "attack"]);
    targets.extend((1..=SLOTS).map(|i| format!("P{i}")));
    t.choice(K::ModTarget, "modtarget", "Row Target", targets);
    t.float(K::ModDepth, "moddepth", "Row Depth", -1.0, 1.0);
    t.choice(K::ModCurve, "modcurve", "Row Curve", strings(&CURVES));
    t.float(K::WheelKnob, "wheel", "Beat Wheel", -1.0, 1.0);
    t.button(K::RandWheel, "rndwheel", "Rand Wheel");
    t.int(K::WheelKinds, "wheelkinds", "Wheel Kinds", 1, 5);
    t.button(K::ClearWheel, "clrwheel", "Clear Wheel");
    t.bool(K::KitOn, "kiton", "Kit On");
    t.int(K::KitKey, "kitkey", "Kit Key", KEY_LO, KEY_HI);
    t.button(K::KitStore, "kitstore", "Store Note");
    t.button(K::KitPreset, "kitpreset", "Preset>Key");
    t.button(K::KitClear, "kitclear", "Clear Key");
    t.choice(K::KitGroup, "kitgroup", "Kit Group", groups);
    t.button(K::AutoKit, "autokit", "Auto Kit");
    t.button(K::ClearKit, "clrkit", "Clear Kit");
    t.bool(K::SeqOn, "seqon", "Lab Seq");
    t.choice(
        K::Pattern,
        "pattern",
        "Pattern",
        strings(&["A", "B", "C", "D"]),
    );
    t.float(K::Swing, "swing", "Swing", 0.0, 0.5);
    for i in 0..CHAIN {
        t.choice(
            K::Chain(i as u8),
            &format!("chain{}", i + 1),
            &format!("Chain {}", i + 1),
            strings(&["-", "A", "B", "C", "D"]),
        );
    }
    for i in 0..STEPS {
        t.bool(
            K::StepOn(i as u8),
            &format!("s{}", i + 1),
            &format!("Step {}", i + 1),
        );
    }
    t.int(K::Step, "step", "Edit Step", 1, STEPS as i32);
    t.int(K::Note, "note", "Note", -36, 36);
    t.float(K::Vel, "vel", "Velocity", 0.0, 1.0);
    t.float(K::Prob, "prob", "Chance", 0.0, 1.0);
    t.int(K::Ratchet, "ratchet", "Ratchet", 1, 4);
    t.float(K::Nudge, "nudge", "Nudge", -0.5, 0.5);
    t.bool(K::Morph, "morph", "Morph");
    t.bool(K::Ghost, "ghost", "Ghost");
    for i in 0..3 {
        // -37 = no note
        t.int(
            K::Chord(i),
            &format!("chord{}", i + 2),
            &format!("Chord {}", i + 2),
            -37,
            36,
        );
    }
    t.bool(K::PLock, "plock", "P-Lock");
    t.button(K::ClearLocks, "clrlocks", "Clear Locks");
    t.button(K::ClearPattern, "clrpat", "Clear Pat");
    t.button(K::CopyPattern, "cpypat", "Copy>Next");
    t.button(K::RandomPattern, "rndpat", "Random Pat");
    t.bool(K::Record, "record", "Record");
    t.button(K::Capture, "capture", "Capture");
    t.0
}
