//! The controls a DAW can automate and map (the plugin's host parameters): the effects of the whole sound
//! and of the two element racks (reverb, grains, tune, quirks / physics, sample math), voices, the sequencer
//! and the lab's note controls. Per-element sound settings and the mod table rows are not listed.
//!
//! One table gives every control its id, range and what it changes; [`Overrides`] is what the host has
//! set, applied over the baked bundle by [`crate::player::Player`]. Ids are saved in DAW projects and are
//! mirrored by `web/src/hostparams.ts` (`spec/host_params.txt` keeps the two in step): never rename one.
use crate::REVERBS;
use kd_dsp::samplefx::{MAX_K, OPS, QUIRKS, SOURCES, STAGES};
use kd_engine::layout::{GLOBALS_RACK, PATCH_LEN, RACK_LEN, STRIDE};
use kd_engine::{FX_RACKS, MAX_ELEMENTS};

pub const STEPS: usize = 16;
/// The lab's patterns, A to D.
pub const PATTERNS: usize = 4;

/// How a host shows and steps through a value.
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    /// `skew` below 1 gives more of the travel to low values.
    Float {
        lo: f64,
        hi: f64,
        skew: f64,
    },
    Int {
        lo: i32,
        hi: i32,
    },
    Bool,
    /// The value is the index of the name.
    Choice(&'static [&'static str]),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StepField {
    On,
    Note,
    Vel,
    Prob,
    Ratchet,
    Nudge,
}

/// What a control changes.
#[derive(Clone, Copy, Debug)]
pub enum Target {
    /// A number at this place in the packed patch (`kd_engine::layout`): engine-wide effects and voices.
    Packed(usize),
    Master,
    Swing,
    SeqOn,
    /// 0 = the lab's chain, 1..=4 = only that pattern.
    SeqPattern,
    Step {
        pattern: usize,
        step: usize,
        field: StepField,
    },
    /// Changes the sounds themselves, so the lab's editor has to resolve them again: heard only while
    /// the editor window is open.
    Editor,
}

#[derive(Clone, Debug)]
pub struct Control {
    pub id: String,
    pub name: String,
    pub group: &'static str,
    pub kind: Kind,
    pub default: f64,
    pub target: Target,
}

const OFF_ON_STEAL: &[&str] = &["oldest", "quietest"];
const PATTERN_CHOICES: &[&str] = &["chain", "A", "B", "C", "D"];
const LETTERS: [&str; PATTERNS] = ["A", "B", "C", "D"];

fn float(lo: f64, hi: f64) -> Kind {
    Kind::Float { lo, hi, skew: 1.0 }
}

/// Every control, in a fixed order.
pub fn controls() -> Vec<Control> {
    let mut out = Vec::new();
    let mut add = |id: String, name: String, group, kind, default, target| {
        out.push(Control {
            id,
            name,
            group,
            kind,
            default,
            target,
        })
    };
    let g = MAX_ELEMENTS * STRIDE;
    // the whole sound, then the racks: the four blocks of one effects chain
    for rack in 0..=FX_RACKS {
        let (prefix, label, group) = [
            ("", "", "FX"),
            ("a_", "Rack A ", "Rack A"),
            ("b_", "Rack B ", "Rack B"),
        ][rack];
        let (reverb, grain, tune, math) = if rack == 0 {
            (g + 4, g + 11, g + 19, g + 22)
        } else {
            let at = g + GLOBALS_RACK + MAX_ELEMENTS + (rack - 1) * RACK_LEN;
            (at, at + 4, at + 12, at + 15)
        };
        let mut fx = |id: &str, name: &str, kind, default: f64, at: usize| {
            add(
                format!("{prefix}{id}"),
                format!("{label}{name}"),
                group,
                kind,
                default,
                Target::Packed(at),
            )
        };
        let whole = rack == 0;
        fx(
            "rv_kind",
            "Reverb type",
            Kind::Choice(&REVERBS),
            if whole { 2.0 } else { 0.0 },
            reverb,
        );
        fx(
            "rv_time",
            "Reverb time",
            float(0.1, 12.0),
            if whole { 4.0 } else { 1.2 },
            reverb + 1,
        );
        fx(
            "rv_mix",
            "Reverb mix",
            Kind::Float {
                lo: 0.0,
                hi: 1.0,
                skew: 0.5,
            },
            if whole { 0.04 } else { 0.25 },
            reverb + 2,
        );
        fx(
            "rv_damp",
            "Reverb damping",
            float(0.0, 0.98),
            0.4,
            reverb + 3,
        );
        fx("gr_amount", "Grains", float(0.0, 1.0), 0.0, grain);
        fx("gr_size", "Grain size", float(20.0, 500.0), 90.0, grain + 1);
        fx(
            "gr_density",
            "Grain density",
            float(5.0, 100.0),
            45.0,
            grain + 2,
        );
        fx(
            "gr_spray",
            "Grain spray",
            float(0.0, 1500.0),
            120.0,
            grain + 3,
        );
        fx(
            "gr_jitter",
            "Grain jitter",
            float(0.0, 100.0),
            8.0,
            grain + 4,
        );
        fx(
            "gr_reverse",
            "Grain reverse",
            float(0.0, 1.0),
            0.0,
            grain + 5,
        );
        fx("gr_octave", "Grain octave", float(0.0, 1.0), 0.0, grain + 6);
        fx("gr_freeze", "Grain freeze", Kind::Bool, 0.0, grain + 7);
        fx("tn_amount", "Tune", float(0.0, 1.0), 0.0, tune);
        fx(
            "tn_note",
            "Tune note",
            Kind::Int { lo: 24, hi: 84 },
            45.0,
            tune + 1,
        );
        fx("tn_ring", "Tune ring", float(0.0, 1.0), 0.5, tune + 2);
        fx(
            "q_kind",
            "Quirk / physics",
            Kind::Choice(&QUIRKS),
            0.0,
            math,
        );
        fx("q_amount", "Quirk amount", float(0.0, 1.0), 0.6, math + 1);
        fx("q_speed", "Quirk speed", float(0.0, 1.0), 0.45, math + 2);
        fx("q_mix", "Quirk mix", float(0.0, 1.0), 1.0, math + 3);
        for (s, l) in LETTERS.iter().enumerate().take(STAGES) {
            let at = math + 4 + 4 * s;
            let n = s + 1;
            fx(
                &format!("m{n}_op"),
                &format!("Math {l} what"),
                Kind::Choice(&OPS),
                0.0,
                at,
            );
            fx(
                &format!("m{n}_src"),
                &format!("Math {l} from"),
                Kind::Choice(&SOURCES),
                0.0,
                at + 1,
            );
            fx(
                &format!("m{n}_k"),
                &format!("Math {l} back"),
                Kind::Float {
                    lo: 0.0,
                    hi: f64::from(MAX_K),
                    skew: 0.25,
                },
                1.0,
                at + 2,
            );
            fx(
                &format!("m{n}_amount"),
                &format!("Math {l} amount"),
                float(0.0, 1.0),
                0.5,
                at + 3,
            );
        }
    }
    let mut global = |id: &str, name: &str, kind, default, target| {
        add(id.into(), name.into(), "Global", kind, default, target)
    };
    global("master", "Master", float(0.05, 2.0), 0.7, Target::Master);
    global(
        "duck",
        "Ducking",
        float(0.0, 1.0),
        0.0,
        Target::Packed(g + 10),
    );
    global(
        "steal",
        "Voice stealing",
        Kind::Choice(OFF_ON_STEAL),
        0.0,
        Target::Packed(g + 9),
    );
    global("seq_on", "Sequencer on", Kind::Bool, 1.0, Target::SeqOn);
    global(
        "seq_pattern",
        "Sequencer pattern",
        Kind::Choice(PATTERN_CHOICES),
        0.0,
        Target::SeqPattern,
    );
    global(
        "swing",
        "Sequencer swing",
        float(0.0, 0.5),
        0.0,
        Target::Swing,
    );
    global(
        "knob",
        "Mod knob (window open)",
        float(-1.0, 1.0),
        0.0,
        Target::Editor,
    );
    global(
        "wheel",
        "Beater wheel (window open)",
        float(-1.0, 1.0),
        0.0,
        Target::Editor,
    );
    global(
        "aphex",
        "Aphex mode (window open)",
        Kind::Bool,
        0.0,
        Target::Editor,
    );
    global(
        "aphex_depth",
        "Aphex depth (window open)",
        float(0.0, 1.0),
        0.35,
        Target::Editor,
    );
    global(
        "aphex_beaters",
        "Aphex beaters (window open)",
        Kind::Bool,
        1.0,
        Target::Editor,
    );
    global(
        "pitch",
        "Pitch scale % (window open)",
        float(-400.0, 400.0),
        100.0,
        Target::Editor,
    );
    global(
        "kit_on",
        "Kit on (window open)",
        Kind::Bool,
        1.0,
        Target::Editor,
    );
    for (pattern, letter) in LETTERS.iter().enumerate() {
        let group = ["Pattern A", "Pattern B", "Pattern C", "Pattern D"][pattern];
        for step in 0..STEPS {
            let mut add_step = |id: &str, name: &str, kind, default, field| {
                add(
                    format!("s{letter}{}_{id}", step + 1),
                    format!("{letter}{:02} {name}", step + 1),
                    group,
                    kind,
                    default,
                    Target::Step {
                        pattern,
                        step,
                        field,
                    },
                )
            };
            let four_floor = f64::from(u8::from(pattern == 0 && step % 4 == 0));
            add_step("on", "on", Kind::Bool, four_floor, StepField::On);
            add_step(
                "note",
                "note",
                Kind::Int { lo: -36, hi: 36 },
                0.0,
                StepField::Note,
            );
            add_step("vel", "velocity", float(0.05, 1.0), 0.9, StepField::Vel);
            add_step("prob", "probability", float(0.0, 1.0), 1.0, StepField::Prob);
            add_step(
                "rat",
                "ratchet",
                Kind::Int { lo: 1, hi: 4 },
                1.0,
                StepField::Ratchet,
            );
            add_step("nudge", "nudge", float(-0.5, 0.5), 0.0, StepField::Nudge);
        }
    }
    out
}

/// What the host has set of one step; `None` keeps the bundle's value.
#[derive(Clone, Copy, Debug, Default)]
pub struct StepOverride {
    pub on: Option<bool>,
    pub note: Option<i32>,
    pub vel: Option<f64>,
    pub prob: Option<f64>,
    pub ratchet: Option<usize>,
    pub nudge: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SeqOverrides {
    pub off: bool,
    /// Play only this pattern instead of the chain.
    pub pattern: Option<usize>,
    pub swing: Option<f64>,
    pub steps: [[StepOverride; STEPS]; PATTERNS],
}

/// The host's settings, by control index. Setting one does not allocate.
pub struct Overrides {
    targets: Vec<Target>,
    values: Vec<Option<f64>>,
    pub seq: SeqOverrides,
    pub master: Option<f64>,
    /// The effects or voice settings changed since the last [`take_bus_dirty`](Self::take_bus_dirty).
    bus_dirty: bool,
}

impl Default for Overrides {
    fn default() -> Self {
        let targets: Vec<Target> = controls().into_iter().map(|c| c.target).collect();
        Overrides {
            values: vec![None; targets.len()],
            targets,
            seq: SeqOverrides::default(),
            master: None,
            bus_dirty: false,
        }
    }
}

impl Overrides {
    pub fn set(&mut self, index: usize, v: f64) {
        if self.values.get(index).is_none_or(|old| *old == Some(v)) || !v.is_finite() {
            return;
        }
        self.values[index] = Some(v);
        match self.targets[index] {
            Target::Packed(_) => self.bus_dirty = true,
            Target::Master => {
                self.master = Some(v.clamp(0.0, 2.0));
                self.bus_dirty = true;
            }
            Target::Swing => self.seq.swing = Some(v.clamp(0.0, 0.5)),
            Target::SeqOn => self.seq.off = v < 0.5,
            Target::SeqPattern => {
                self.seq.pattern = (v >= 0.5).then(|| (v.round() as usize).min(PATTERNS) - 1)
            }
            Target::Step {
                pattern,
                step,
                field,
            } => {
                let s = &mut self.seq.steps[pattern][step];
                match field {
                    StepField::On => s.on = Some(v >= 0.5),
                    StepField::Note => s.note = Some(v.round() as i32),
                    StepField::Vel => s.vel = Some(v.clamp(0.0, 1.0)),
                    StepField::Prob => s.prob = Some(v.clamp(0.0, 1.0)),
                    StepField::Ratchet => s.ratchet = Some(v.round().clamp(1.0, 4.0) as usize),
                    StepField::Nudge => s.nudge = Some(v.clamp(-0.5, 0.5)),
                }
            }
            Target::Editor => {}
        }
    }

    pub fn take_bus_dirty(&mut self) -> bool {
        std::mem::take(&mut self.bus_dirty)
    }

    /// Write the engine-wide settings the host has set into a packed patch (`PATCH_LEN` numbers).
    pub fn patch_packed(&self, packed: &mut [f64]) {
        debug_assert_eq!(packed.len(), PATCH_LEN);
        for (t, v) in self.targets.iter().zip(&self.values) {
            if let (Target::Packed(at), Some(v)) = (t, v) {
                packed[*at] = *v;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The list the web editor is checked against (`web/test/plugin.mjs`). After adding a control, rewrite
    /// it with `KD_WRITE_PARAMS=1 cargo test -p kd-host host_params`.
    #[test]
    fn host_params_list_is_current() {
        let ids: String = controls().iter().map(|c| format!("{}\n", c.id)).collect();
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../spec/host_params.txt");
        if std::env::var_os("KD_WRITE_PARAMS").is_some() {
            std::fs::write(path, &ids).unwrap();
        }
        assert_eq!(std::fs::read_to_string(path).unwrap(), ids);
    }

    #[test]
    fn ids_are_unique_and_defaults_in_range() {
        let all = controls();
        let ids: std::collections::HashSet<_> = all.iter().map(|c| &c.id).collect();
        assert_eq!(ids.len(), all.len());
        for c in &all {
            let (lo, hi) = match c.kind {
                Kind::Float { lo, hi, .. } => (lo, hi),
                Kind::Int { lo, hi } => (lo.into(), hi.into()),
                Kind::Bool => (0.0, 1.0),
                Kind::Choice(l) => (0.0, (l.len() - 1) as f64),
            };
            assert!(c.default >= lo && c.default <= hi, "{}", c.id);
        }
    }
}
