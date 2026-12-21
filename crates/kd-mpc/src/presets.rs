//! The lab's preset file (web/public/presets.json), built into the plugin.
use crate::sound::{default_element, Sound, Spec};
use kd_dsp::shaper::SHAPE_KINDS;
use kd_dsp::{BeaterKind, ReverbKind, ReverbSettings, Shape, ShapeKind};
use kd_engine::MAX_ELEMENTS;
use kd_host::{BeaterJson, ElementJson, ReverbJson, BEATERS, REVERBS};
use serde::Deserialize;

const JSON: &str = include_str!("../../../web/public/presets.json");

#[derive(Deserialize)]
struct PresetJson {
    name: String,
    #[serde(default)]
    group: Option<String>,
    #[serde(default = "d_master")]
    master: f64,
    beater: Option<BeaterJson>,
    reverb: Option<ReverbJson>,
    #[serde(default)]
    choke: u8,
    patch: Vec<ElementJson>,
}
fn d_master() -> f64 {
    0.7
}

#[derive(Deserialize)]
struct FileJson {
    presets: Vec<PresetJson>,
}

pub struct Preset {
    pub name: String,
    pub group: usize,
    pub master: f64,
    pub sound: Sound,
    pub reverb: Option<ReverbSettings>,
}

pub struct Presets {
    pub list: Vec<Preset>,
    pub groups: Vec<String>,
}

fn sound_of(spec: &Spec, p: &PresetJson) -> Sound {
    let mut s = Sound::empty(spec);
    for (i, e) in s.el.iter_mut().enumerate().take(MAX_ELEMENTS) {
        let Some(j) = p.patch.get(i) else {
            e.enabled = false;
            continue;
        };
        let m = (0..spec.len())
            .find(|&m| spec.name(m) == j.method)
            .unwrap_or(0);
        *e = default_element(spec, m, j.enabled);
        e.gain = j.gain;
        e.delay_ms = j.delay_ms;
        e.dur_ms = j.dur_ms;
        e.attack_ms = j.attack_ms.clamp(0.0, 5.0);
        for k in 0..spec.params(m).len() {
            if let Some(&v) = j.params.get(k) {
                e.params[k] = v;
            }
        }
        let kind = SHAPE_KINDS
            .iter()
            .position(|k| *k == j.shape.kind)
            .unwrap_or(0);
        e.shape = Shape {
            kind: ShapeKind::from_index(kind),
            amount: j.shape.amount,
        };
        e.pan = j.pan;
        e.width = j.width;
    }
    if let Some(b) = &p.beater {
        let kind = BEATERS.iter().position(|k| *k == b.kind).unwrap_or(0);
        s.beater.kind = BeaterKind::from_index(kind);
        s.beater.hardness = b.hardness;
        s.beater.layer = b.layer;
        s.beater.tone = b.tone;
    }
    s.choke = p.choke;
    s
}

impl Presets {
    pub fn load(spec: &Spec) -> Presets {
        let file: FileJson = serde_json::from_str(JSON).expect("presets.json");
        let raw = file.presets;
        let mut groups: Vec<String> = Vec::new();
        let list = raw
            .iter()
            .map(|p| {
                let g = p.group.clone().unwrap_or_else(|| "Presets".into());
                let group = groups.iter().position(|x| *x == g).unwrap_or_else(|| {
                    groups.push(g);
                    groups.len() - 1
                });
                Preset {
                    name: p.name.clone(),
                    group,
                    master: p.master,
                    sound: sound_of(spec, p),
                    reverb: p.reverb.as_ref().map(|r| ReverbSettings {
                        kind: ReverbKind::from_index(
                            REVERBS.iter().position(|k| *k == r.kind).unwrap_or(0),
                        ),
                        time: r.time,
                        mix: r.mix,
                        damp: r.damp,
                    }),
                }
            })
            .collect();
        Presets { list, groups }
    }
}
