//! The plugin's parameter table. Every control of the lab is one of these; the C++ shim declares
//! them to the MPC and mirrors their values. Ids are saved in projects: never rename one.
use crate::fx::{unit_to_k, GRAIN, STARTS};
use crate::scope::{BARS, DOTS, LEVELS};
use crate::seq::{CHAIN, STEPS};
use crate::sound::{CURVES, MODS};
use crate::state::{KEY_HI, KEY_LO};
use kd_dsp::samplefx::{OPS, QUIRKS, SOURCES, STAGES};
use kd_host::{BEATERS, REVERBS};

/// Pictures in a dice roll, and how long each stays.
pub const DIE_STEPS: i32 = 5;
pub const DIE_STEP_S: f64 = 0.07;
/// Choice lists the screens can open, numbered from 1 in the order of `LISTS` in mpc/gen_skin.py.
pub const LIST_KINDS: i32 = 21;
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
    /// Table cells: a fixed element, step, mod row or kit key, whatever is selected.
    El(u8, ElField),
    StepCell(u8, StepField),
    Locks(u8),
    ModCell(u8, ModField),
    KitUsed(u8),
    /// The step lane the Q-Links turn, and its sixteen steps.
    LaneSel,
    Lane(u8),
    /// Back to the Aphex seed or mod table from before the last change.
    RerollBack,
    ModsBack,
    BeaterPrev,
    BeaterNext,
    ModDie,
    WheelDie,
    MethodPrev,
    MethodNext,
    ShapePrev,
    ShapeNext,
    Chaos,
    Pick,
    Popup,
    /// The method of the element the open mod row points at (read only, for the target names).
    RowMethod,
    /// A read-only picture of the last hit: 0 a result bar, 1 a dry bar, 2 a curve dot.
    Scope(u8, u8),
    /// A column of the sample math written out (read only).
    Formula(u8),
    /// A granular knob, in the order of `fx::GRAIN`.
    Grain(u8),
    Freeze,
    TuneAmount,
    TuneNote,
    TuneRing,
    Quirk,
    QuirkAmount,
    QuirkSpeed,
    QuirkMix,
    /// Sample math stage and field: what, from, back, amount.
    Math(u8, u8),
    /// The "what" and "from" of the stage whose list is open.
    MathOpSel,
    MathSrcSel,
    MathOpen,
    MathTap,
    MathDice,
    MathUndo,
    MathOff,
    MathStart(u8),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ElField {
    On,
    Method,
    Gain,
    Delay,
    Dur,
    Attack,
    Shape,
    ShapeAmt,
    Pan,
    Width,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StepField {
    Note,
    Vel,
    Prob,
    Ratchet,
    Nudge,
    Morph,
    Ghost,
    Chord(u8),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModField {
    Used,
    Element,
    Target,
    Depth,
    Curve,
}

/// The lanes of the STEPS table that the Q-Links can turn, in row order (`Key::LaneSel`).
pub const LANES: [(&str, Option<StepField>); 11] = [
    ("on", None),
    ("note", Some(StepField::Note)),
    ("velocity", Some(StepField::Vel)),
    ("chance", Some(StepField::Prob)),
    ("ratchet", Some(StepField::Ratchet)),
    ("nudge", Some(StepField::Nudge)),
    ("morph", Some(StepField::Morph)),
    ("ghost", Some(StepField::Ghost)),
    ("chord 2", Some(StepField::Chord(0))),
    ("chord 3", Some(StepField::Chord(1))),
    ("chord 4", Some(StepField::Chord(2))),
];

/// (kind, min, max) of a step value, the same for the cell and the selected-step control.
pub fn step_range(f: StepField) -> (Kind, f64, f64) {
    match f {
        StepField::Note => (Kind::Int, -36.0, 36.0),
        StepField::Vel | StepField::Prob => (Kind::Float, 0.0, 1.0),
        StepField::Ratchet => (Kind::Int, 1.0, 4.0),
        StepField::Nudge => (Kind::Float, -0.5, 0.5),
        StepField::Morph | StepField::Ghost => (Kind::Bool, 0.0, 1.0),
        // -37 = no note
        StepField::Chord(_) => (Kind::Int, -37.0, 36.0),
    }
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

/// The table cells, after the older parameters so that their indices do not move.
fn cells(t: &mut Table) {
    use Key as K;
    let choices_of = |t: &Table, key: Key| {
        let d = t.0.iter().find(|d| d.key == key).expect("declared above");
        (d.kind, d.min, d.max, d.choices.clone(), d.log)
    };
    let fields = [
        (ElField::On, K::ElOn, "on"),
        (ElField::Method, K::Method, "method"),
        (ElField::Gain, K::Gain, "gain"),
        (ElField::Delay, K::Delay, "delay"),
        (ElField::Dur, K::Dur, "dur"),
        (ElField::Attack, K::Attack, "attack"),
        (ElField::Shape, K::ShapeKind, "shape"),
        (ElField::ShapeAmt, K::ShapeAmt, "amt"),
        (ElField::Pan, K::Pan, "pan"),
        (ElField::Width, K::Width, "width"),
    ];
    for e in 0..10u8 {
        for (f, like, id) in fields {
            let (kind, min, max, choices, log) = choices_of(t, like);
            let d = t.add(
                K::El(e, f),
                &format!("e{}_{id}", e + 1),
                &format!("E{} {id}", e + 1),
                kind,
                min,
                max,
            );
            d.choices = choices;
            d.log = log;
        }
    }
    let steps = [
        (StepField::Note, "note"),
        (StepField::Vel, "vel"),
        (StepField::Prob, "prob"),
        (StepField::Ratchet, "ratchet"),
        (StepField::Nudge, "nudge"),
        (StepField::Morph, "morph"),
        (StepField::Ghost, "ghost"),
        (StepField::Chord(0), "chord2"),
        (StepField::Chord(1), "chord3"),
        (StepField::Chord(2), "chord4"),
    ];
    for i in 0..STEPS as u8 {
        for (f, id) in steps {
            let (kind, min, max) = step_range(f);
            t.add(
                K::StepCell(i, f),
                &format!("s{}_{id}", i + 1),
                &format!("S{} {id}", i + 1),
                kind,
                min,
                max,
            );
        }
        t.int(
            K::Locks(i),
            &format!("s{}_locks", i + 1),
            &format!("S{} locks", i + 1),
            0,
            crate::sound::MAX_LOCKS as i32,
        );
    }
    t.choice(
        K::LaneSel,
        "lane",
        "Lane",
        LANES.iter().map(|l| l.0.to_string()).collect(),
    );
    for i in 0..STEPS as u8 {
        t.float(
            K::Lane(i),
            &format!("lane{}", i + 1),
            &format!("Step {}", i + 1),
            0.0,
            1.0,
        );
    }
    for r in 0..MODS as u8 {
        let n = r + 1;
        t.bool(
            K::ModCell(r, ModField::Used),
            &format!("m{n}_used"),
            &format!("M{n} on"),
        );
        t.int(
            K::ModCell(r, ModField::Element),
            &format!("m{n}_el"),
            &format!("M{n} elem"),
            1,
            10,
        );
        for (f, like, id) in [
            (ModField::Target, K::ModTarget, "target"),
            (ModField::Depth, K::ModDepth, "depth"),
            (ModField::Curve, K::ModCurve, "curve"),
        ] {
            let (kind, min, max, choices, _) = choices_of(t, like);
            t.add(
                K::ModCell(r, f),
                &format!("m{n}_{id}"),
                &format!("M{n} {id}"),
                kind,
                min,
                max,
            )
            .choices = choices;
        }
    }
    for k in 0..crate::state::KEYS as u8 {
        let note = KEY_LO + k as i32;
        t.bool(
            K::KitUsed(k),
            &format!("kit{}", k + 1),
            &format!("Key {note}"),
        );
    }
}

fn note_name(v: f64) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let n = v.round() as i32;
    format!("{}{}", NAMES[n.rem_euclid(12) as usize], n / 12 - 1)
}

/// Short text for a table cell; `None` leaves the value to the plugin's default display.
/// A value that changes nothing reads "·", so that a table shows what is set.
pub fn format(key: Key, v: f64, lane: usize) -> Option<String> {
    use ElField as E;
    use Key as K;
    use StepField as S;
    let none = || "·".to_string();
    let signed = |n: f64| {
        let n = n.round() as i64;
        if n == 0 {
            "0".to_string()
        } else {
            format!("{n:+}")
        }
    };
    let pct = |v: f64| format!("{}", (v * 100.0).round() as i64);
    let pct_or_none = |v: f64| if v < 0.005 { none() } else { pct(v) };
    Some(match key {
        K::Grain(1..=4) => format!("{v:.0}"),
        K::TuneNote => note_name(v),
        K::Math(_, 2) => match unit_to_k(v) {
            0 => "now".into(),
            k => format!("{k} smp"),
        },
        K::Math(_, 3) | K::QuirkAmount | K::QuirkSpeed | K::QuirkMix => format!("{v:.2}"),
        K::El(_, E::Gain) => format!("{v:.2}"),
        K::El(_, E::Delay | E::Dur) => format!("{v:.0}"),
        K::El(_, E::Attack) => format!("{v:.1}"),
        K::El(_, E::ShapeAmt | E::Width) => pct_or_none(v),
        K::El(_, E::Pan) => match (v * 100.0).round() as i64 {
            0 => "C".into(),
            n if n < 0 => format!("L{}", -n),
            n => format!("R{n}"),
        },
        K::StepCell(_, S::Note) => signed(v),
        K::Chord(_) => {
            if v < -36.5 {
                "off".into()
            } else {
                signed(v)
            }
        }
        K::StepCell(_, S::Chord(_)) => {
            if v < -36.5 {
                none()
            } else {
                signed(v)
            }
        }
        K::StepCell(_, S::Vel) => pct(v),
        K::StepCell(_, S::Prob) => {
            if v > 0.995 {
                none()
            } else {
                pct(v)
            }
        }
        K::StepCell(_, S::Ratchet) => {
            if v < 1.5 {
                none()
            } else {
                format!("×{}", v.round())
            }
        }
        K::StepCell(_, S::Nudge) => {
            if v.abs() < 0.005 {
                none()
            } else {
                signed(v * 100.0)
            }
        }
        K::Locks(_) => {
            if v < 0.5 {
                none()
            } else {
                format!("{}", v.round())
            }
        }
        K::ModCell(_, ModField::Depth) => signed(v * 100.0),
        K::KitKey => signed(v),
        // a Q-Link of the STEPS table: it reads like the cells of the lane it turns
        K::Lane(i) => match LANES[lane.min(LANES.len() - 1)].1 {
            None => if v >= 0.5 { "on" } else { "off" }.into(),
            Some(f) => {
                let (kind, lo, hi) = step_range(f);
                let x = lo + v * (hi - lo);
                let x = if kind == Kind::Float { x } else { x.round() };
                if kind == Kind::Bool {
                    if x >= 0.5 { "on" } else { "off" }.into()
                } else {
                    return format(K::StepCell(i, f), x, lane);
                }
            }
        },
        _ => return None,
    })
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// The read-only parameters behind the pictures on screen (see `scope.rs`).
fn pictures(t: &mut Table) {
    let top = i32::from(LEVELS) - 1;
    for (kind, id, name, count, max) in [
        (0, "wv", "Wave", BARS, top),
        (1, "dw", "Dry Wave", BARS, top),
        (2, "cv", "Curve", DOTS, top + 1),
    ] {
        for i in 0..count {
            let (id, name) = (format!("{id}{}", i + 1), format!("{name} {}", i + 1));
            t.int(Key::Scope(kind, i as u8), &id, &name, 0, max);
        }
    }
    for i in 0..=STAGES {
        let (id, name) = (format!("fm{}", i + 1), format!("Formula {}", i + 1));
        t.int(Key::Formula(i as u8), &id, &name, 0, 1);
    }
}

/// The master-bus effects (granular smear, tuned comb, sample math).
fn effects(t: &mut Table) {
    use Key as K;
    for (i, (id, name, lo, hi)) in GRAIN.iter().enumerate() {
        t.float(K::Grain(i as u8), id, name, *lo, *hi);
    }
    t.bool(K::Freeze, "grfreeze", "Freeze");
    t.float(K::TuneAmount, "tnamt", "Tune Amt", 0.0, 1.0);
    t.int(K::TuneNote, "tnnote", "Tune Note", 24, 84);
    t.float(K::TuneRing, "tnring", "Tune Ring", 0.0, 1.0);
    t.choice(K::Quirk, "quirk", "Quirk", strings(&QUIRKS));
    t.float(K::QuirkAmount, "qamt", "Quirk Amt", 0.0, 1.0);
    t.float(K::QuirkSpeed, "qspeed", "Quirk Speed", 0.0, 1.0);
    t.float(K::QuirkMix, "qmix", "Quirk Mix", 0.0, 1.0);
    for (i, col) in ["A", "B", "C", "D"].iter().enumerate() {
        let (i, n) = (i as u8, i + 1);
        t.choice(
            K::Math(i, 0),
            &format!("x{n}op"),
            &format!("{col} What"),
            strings(&OPS),
        );
        t.choice(
            K::Math(i, 1),
            &format!("x{n}src"),
            &format!("{col} From"),
            strings(&SOURCES),
        );
        t.float(
            K::Math(i, 2),
            &format!("x{n}k"),
            &format!("{col} Back"),
            0.0,
            1.0,
        );
        t.float(
            K::Math(i, 3),
            &format!("x{n}amt"),
            &format!("{col} Amount"),
            0.0,
            1.0,
        );
    }
    t.choice(K::MathOpSel, "mop", "What", strings(&OPS));
    t.choice(K::MathSrcSel, "msrc", "From", strings(&SOURCES));
    // hidden: a double tap on the FX title of the sample math page
    t.int(K::MathOpen, "mathopen", "Math Open", 0, 1);
    t.button(K::MathTap, "mathtap", "Math");
    t.button(K::MathDice, "mdice", "Math Dice");
    t.button(K::MathUndo, "mundo", "Math Undo");
    t.button(K::MathOff, "moff", "Math Off");
    for (i, (name, _)) in STARTS.iter().enumerate() {
        t.button(K::MathStart(i as u8), &format!("mst{}", i + 1), name);
    }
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
    let row_methods = methods.clone();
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
    cells(&mut t);
    t.button(K::RerollBack, "rerollback", "Seed Back");
    t.button(K::ModsBack, "modsback", "Mods Back");
    t.button(K::BeaterPrev, "bprev", "Beater Prev");
    t.button(K::BeaterNext, "bnext", "Beater Next");
    // the dice pictures: 0 at rest, 1.. while a dice rolls (the plugin steps them)
    t.int(K::ModDie, "moddie", "Mod Die", 0, DIE_STEPS);
    t.int(K::WheelDie, "wheeldie", "Wheel Die", 0, DIE_STEPS);
    // one step at a time through the selected element's lists, where a drag jumps too far
    t.button(K::MethodPrev, "mprev", "Method Prev");
    t.button(K::MethodNext, "mnext", "Method Next");
    t.button(K::ShapePrev, "sprev", "Shaper Prev");
    t.button(K::ShapeNext, "snext", "Shaper Next");
    // hidden: a double tap on the VARIATION header
    t.button(K::Chaos, "chaos", "Chaos");
    // the plugin's own choice lists (mpc/gen_skin.py): a tap on a cell picks which one to open
    t.int(K::Pick, "pick", "Pick List", 0, LIST_KINDS * 16 + 15);
    t.int(K::Popup, "popup", "Open List", 0, LIST_KINDS);
    t.choice(K::RowMethod, "rowmethod", "Row Method", row_methods);
    effects(&mut t);
    pictures(&mut t);
    t.0
}
