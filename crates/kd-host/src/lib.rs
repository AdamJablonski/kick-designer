//! Native host for the engine: reads the lab's patch files (the same JSON the browser lab saves
//! with "Save JSON"), applies them to an [`Engine`], renders offline and writes WAV.
//!
//! Method parameter names, ranges and which parameters follow pitch come from
//! `spec/methods.json`, the same file the lab loads, so the three sides cannot drift apart.
use kd_dsp::{BeaterKind, Hit, Method, ReverbKind, ReverbSettings, Shape, ShapeKind, MAX_PARAMS};
use kd_engine::{Beater, Element, Engine, Steal, MAX_ELEMENTS};
use serde::Deserialize;
use std::io::Write;

pub const SPEC_JSON: &str = include_str!("../../../spec/methods.json");

/// One parameter of a method, as listed in `spec/methods.json`.
#[derive(Deserialize, Clone, Debug)]
pub struct ParamSpec {
    pub name: String,
    pub lo: f64,
    pub hi: f64,
    pub scale: String,
    /// Scales with the note when transposing.
    #[serde(default)]
    pub pitch: bool,
}

#[derive(Deserialize)]
struct SpecFile {
    methods: serde_json::Map<String, serde_json::Value>,
}

/// Method specs in engine order (`Method::from_index`).
pub fn spec() -> Vec<(String, Vec<ParamSpec>)> {
    let f: SpecFile = serde_json::from_str(SPEC_JSON).expect("spec/methods.json");
    f.methods
        .into_iter()
        .map(|(k, v)| (k, serde_json::from_value(v).expect("param spec")))
        .collect()
}

fn d_true() -> bool {
    true
}
fn d_one() -> f64 {
    1.0
}
fn d_dur() -> f64 {
    400.0
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct ShapeJson {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub amount: f64,
}

#[derive(Deserialize, Clone, Debug)]
pub struct ElementJson {
    #[serde(default = "d_true")]
    pub enabled: bool,
    pub method: String,
    #[serde(default = "d_one")]
    pub gain: f64,
    #[serde(default)]
    pub delay_ms: f64,
    #[serde(default = "d_dur")]
    pub dur_ms: f64,
    #[serde(default)]
    pub attack_ms: f64,
    pub params: Vec<f64>,
    #[serde(default)]
    pub shape: ShapeJson,
    #[serde(default)]
    pub pan: f64,
}

#[derive(Deserialize, Clone, Debug)]
pub struct BeaterJson {
    #[serde(default)]
    pub kind: String,
    #[serde(default = "half")]
    pub hardness: f64,
    #[serde(default = "quarter")]
    pub layer: f64,
    #[serde(default = "d_one")]
    pub tone: f64,
}
fn half() -> f64 {
    0.5
}
fn quarter() -> f64 {
    0.25
}

#[derive(Deserialize, Clone, Debug)]
pub struct ReverbJson {
    #[serde(default)]
    pub kind: String,
    #[serde(default = "four")]
    pub time: f64,
    #[serde(default = "mix")]
    pub mix: f64,
    #[serde(default = "damp")]
    pub damp: f64,
}
fn four() -> f64 {
    4.0
}
fn mix() -> f64 {
    0.04
}
fn damp() -> f64 {
    0.4
}

/// Voice-level settings saved next to the elements.
#[derive(Deserialize, Clone, Debug, Default)]
pub struct VoiceJson {
    #[serde(default)]
    pub choke: u8,
    #[serde(default)]
    pub steal: String,
    #[serde(default)]
    pub duck: f64,
}

/// A lab patch file. Unknown fields (sequencer, Aphex, kit...) are ignored here.
#[derive(Deserialize, Clone, Debug)]
pub struct PatchFile {
    #[serde(default = "master")]
    pub master: f64,
    pub beater: Option<BeaterJson>,
    pub reverb: Option<ReverbJson>,
    #[serde(default)]
    pub voice: VoiceJson,
    pub patch: Vec<ElementJson>,
}
fn master() -> f64 {
    0.7
}

pub const BEATERS: [&str; 6] = [
    "none",
    "felt",
    "metal ball",
    "plastic",
    "wood stick",
    "brush",
];
pub const REVERBS: [&str; 4] = ["off", "room", "hall", "plate"];

impl PatchFile {
    pub fn parse(json: &str) -> Result<PatchFile, String> {
        serde_json::from_str(json).map_err(|e| e.to_string())
    }

    /// Engine elements for a note `semitones` above the patch (pitch params scaled), with the
    /// peak-normalisation gains computed here (off the audio thread).
    pub fn elements(&self, semitones: f64, sr: f64) -> Result<[Element; MAX_ELEMENTS], String> {
        let spec = spec();
        let ratio = (2.0f64).powf(semitones / 12.0);
        let mut out = [Element::OFF; MAX_ELEMENTS];
        for (i, e) in self.patch.iter().take(MAX_ELEMENTS).enumerate() {
            if !e.enabled {
                continue;
            }
            let mi = spec
                .iter()
                .position(|(n, _)| *n == e.method)
                .ok_or_else(|| format!("unknown method {}", e.method))?;
            let method = Method::from_index(mi).ok_or("method not in engine")?;
            let ps = &spec[mi].1;
            let mut params = [0.0; MAX_PARAMS];
            for (k, p) in ps.iter().enumerate() {
                let v = e.params.get(k).copied().unwrap_or((p.lo * p.hi).sqrt());
                params[k] = if p.pitch { v * ratio } else { v };
            }
            let kind = kd_dsp::shaper::SHAPE_KINDS
                .iter()
                .position(|k| *k == e.shape.kind)
                .unwrap_or(0);
            out[i] = Element {
                enabled: true,
                method,
                gain: e.gain,
                delay_ms: e.delay_ms,
                dur_ms: e.dur_ms,
                attack_ms: e.attack_ms.clamp(0.0, 5.0),
                params,
                norm: Hit::norm(method, &params, sr),
                shape: Shape {
                    kind: ShapeKind::from_index(kind),
                    amount: e.shape.amount,
                },
                pan: e.pan,
            };
        }
        Ok(out)
    }

    /// Load the patch (at `semitones`) and its globals into the engine.
    pub fn apply(&self, engine: &mut Engine, semitones: f64) -> Result<(), String> {
        engine.patch = self.elements(semitones, engine.sample_rate())?;
        engine.master = self.master;
        let b = self.beater.clone().unwrap_or(BeaterJson {
            kind: "none".into(),
            hardness: 0.5,
            layer: 0.25,
            tone: 1.0,
        });
        engine.beater = Beater {
            kind: BeaterKind::from_index(BEATERS.iter().position(|k| *k == b.kind).unwrap_or(0)),
            hardness: b.hardness.clamp(0.0, 1.0),
            layer: b.layer.clamp(0.0, 4.0),
            tone: b.tone.clamp(0.0, 1.0),
        };
        let r = self.reverb.clone().unwrap_or(ReverbJson {
            kind: "hall".into(),
            time: 4.0,
            mix: 0.04,
            damp: 0.4,
        });
        engine.reverb = ReverbSettings {
            kind: ReverbKind::from_index(REVERBS.iter().position(|k| *k == r.kind).unwrap_or(0)),
            time: r.time.clamp(0.1, 12.0),
            mix: r.mix.clamp(0.0, 1.0),
            damp: r.damp.clamp(0.0, 0.98),
        };
        engine.choke = self.voice.choke;
        engine.steal = if self.voice.steal == "quietest" {
            Steal::Quietest
        } else {
            Steal::Oldest
        };
        engine.duck = self.voice.duck.clamp(0.0, 1.0);
        Ok(())
    }
}

/// A fresh engine on the heap (it is large: 16 voices of state plus reverb buffers).
pub fn new_engine(sr: f64) -> Box<Engine> {
    let mut e = Box::new(Engine::new_const());
    e.set_sample_rate(sr);
    e
}

/// Render the notes of a chord (semitones) together for `seconds`, stereo.
pub fn render_chord(
    file: &PatchFile,
    notes: &[f64],
    velocity: f64,
    seconds: f64,
    sr: f64,
) -> Result<(Vec<f32>, Vec<f32>), String> {
    let mut e = new_engine(sr);
    for &st in notes {
        file.apply(&mut e, st)?;
        e.trigger(velocity);
    }
    let n = (seconds * sr) as usize;
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    for (a, b) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
        e.process_stereo(a, b);
    }
    Ok((l, r))
}

/// 24-bit PCM WAV, mono (`right` = None) or stereo.
pub fn write_wav(
    w: &mut impl Write,
    left: &[f32],
    right: Option<&[f32]>,
    sr: u32,
) -> std::io::Result<()> {
    let ch: u16 = if right.is_some() { 2 } else { 1 };
    let data = left.len() as u32 * 3 * ch as u32;
    w.write_all(b"RIFF")?;
    w.write_all(&(36 + data).to_le_bytes())?;
    w.write_all(b"WAVEfmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&1u16.to_le_bytes())?;
    w.write_all(&ch.to_le_bytes())?;
    w.write_all(&sr.to_le_bytes())?;
    w.write_all(&(sr * 3 * ch as u32).to_le_bytes())?;
    w.write_all(&(3 * ch).to_le_bytes())?;
    w.write_all(&24u16.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&data.to_le_bytes())?;
    let s24 = |v: f32| ((v.clamp(-1.0, 1.0) as f64 * 8388607.0).round() as i32).to_le_bytes();
    let mut buf = Vec::with_capacity(data as usize);
    for i in 0..left.len() {
        buf.extend_from_slice(&s24(left[i])[..3]);
        if let Some(r) = right {
            buf.extend_from_slice(&s24(r[i])[..3]);
        }
    }
    w.write_all(&buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KICK: &str = r#"{"master":0.7,"reverb":{"kind":"off"},"patch":[
        {"method":"osc","params":[50,4,15,0.4,0,3000,6,2],"dur_ms":300},
        {"method":"fm4","params":[60,3,10,0.4,2,1.41,2,3.5,4,2,3,40,80,30,0.3,0,5,2],"gain":0.3,"pan":0.5,
         "shape":{"kind":"fold","amount":0.4}}]}"#;

    #[test]
    fn spec_matches_the_engine() {
        let s = spec();
        for (i, (name, ps)) in s.iter().enumerate() {
            let m = Method::from_index(i).expect("method index");
            assert_eq!(m.name(), name);
            assert_eq!(m.n_params(), ps.len(), "{name}");
        }
        assert!(s.iter().any(|(_, ps)| ps.iter().any(|p| p.pitch)));
    }

    #[test]
    fn patch_file_renders_and_transposes() {
        let f = PatchFile::parse(KICK).unwrap();
        let (l, r) = render_chord(&f, &[0.0], 0.9, 0.3, 24000.0).unwrap();
        assert!(l.iter().any(|v| v.abs() > 0.1) && l.iter().all(|v| v.is_finite()));
        assert_ne!(l, r, "the panned fm4 element makes the channels differ");
        let up = f.elements(12.0, 24000.0).unwrap();
        let base = f.elements(0.0, 24000.0).unwrap();
        assert_eq!(
            up[0].params[0],
            2.0 * base[0].params[0],
            "f_end doubles an octave up"
        );
        assert_eq!(
            up[0].params[1], base[0].params[1],
            "ratio is not a pitch param"
        );
        assert_eq!(up[1].shape.kind, ShapeKind::Fold);
    }

    #[test]
    fn wav_header_is_consistent() {
        let mut v = Vec::new();
        write_wav(&mut v, &[0.0, 0.5], Some(&[0.0, -0.5]), 48000).unwrap();
        assert_eq!(v.len(), 44 + 2 * 2 * 3);
        assert_eq!(&v[0..4], b"RIFF");
        assert_eq!(u16::from_le_bytes([v[22], v[23]]), 2);
    }
}
