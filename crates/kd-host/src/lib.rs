//! Native host for the engine: reads the lab's patch files (the same JSON the browser lab saves
//! with "Save JSON"), applies them to an [`Engine`], renders offline and writes WAV.
//!
//! Method parameter names, ranges and which parameters follow pitch come from
//! `spec/methods.json`, the same file the lab loads, so the three sides cannot drift apart.
use kd_dsp::samplefx::{MAX_K, OPS, QUIRKS, SOURCES};
use kd_dsp::{
    BeaterKind, GrainSettings, Hit, MathSettings, Method, ReverbKind, ReverbSettings, Shape,
    ShapeKind, Stage, TuneSettings, MAX_PARAMS,
};
use kd_engine::{Beater, Element, Engine, FxSettings, LfoSet, Steal, FX_RACKS, MAX_ELEMENTS};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::io::Write;

pub mod baked;
pub mod control;
pub mod expose;
pub mod osc;
pub mod player;
pub mod seq;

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
    /// Effect rack this element is sent to: "a", "b", or absent.
    #[serde(default)]
    pub fx: Option<String>,
    pub params: Vec<f64>,
    #[serde(default)]
    pub shape: ShapeJson,
    #[serde(default)]
    pub pan: f64,
    /// Haas stereo width 0..1 (mono below 200 Hz).
    #[serde(default)]
    pub width: f64,
    /// The lab uses this element as an LFO. Patch files carry no LFO playback here (the lab's baked
    /// bundle does), so it is left silent.
    #[serde(default)]
    pub lfo: bool,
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

/// The lab's granular settings (`granular` in a patch file). Freeze is live only, never saved.
#[derive(Deserialize, Clone, Debug)]
#[serde(default)]
pub struct GrainJson {
    pub amount: f64,
    pub size_ms: f64,
    pub density: f64,
    pub spray_ms: f64,
    pub jitter_ct: f64,
    pub reverse: f64,
    pub octave: f64,
}

impl Default for GrainJson {
    fn default() -> Self {
        let d = GrainSettings::OFF;
        GrainJson {
            amount: d.amount,
            size_ms: d.size_ms,
            density: d.density,
            spray_ms: d.spray_ms,
            jitter_ct: d.jitter_ct,
            reverse: d.reverse,
            octave: d.octave,
        }
    }
}

/// The lab's tuned comb (`tune` in a patch file).
#[derive(Deserialize, Clone, Debug)]
#[serde(default)]
pub struct TuneJson {
    pub amount: f64,
    pub note: f64,
    pub ring: f64,
}

impl Default for TuneJson {
    fn default() -> Self {
        let d = TuneSettings::OFF;
        TuneJson {
            amount: d.amount,
            note: d.note,
            ring: d.ring,
        }
    }
}

/// The lab's sample math (`math` in a patch file): names, as the lab shows them.
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct MathJson {
    pub stages: Vec<StageJson>,
    pub quirk: Option<QuirkJson>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct StageJson {
    pub op: String,
    #[serde(default)]
    pub src: String,
    #[serde(default)]
    pub k: u32,
    #[serde(default = "half")]
    pub amount: f64,
}

#[derive(Deserialize, Clone, Debug)]
pub struct QuirkJson {
    pub kind: String,
    #[serde(default = "half")]
    pub amount: f64,
    #[serde(default = "half")]
    pub speed: f64,
    #[serde(default = "d_one")]
    pub mix: f64,
}

impl MathJson {
    /// Unknown names mean "off".
    pub fn settings(&self) -> MathSettings {
        let index =
            |names: &[&str], name: &str| names.iter().position(|n| *n == name).unwrap_or(0) as u8;
        let mut m = MathSettings::OFF;
        for (s, j) in m.stages.iter_mut().zip(&self.stages) {
            *s = Stage {
                op: index(&OPS, &j.op),
                src: index(&SOURCES, &j.src),
                k: j.k.min(MAX_K),
                amount: j.amount.clamp(0.0, 1.0),
            };
        }
        if let Some(q) = &self.quirk {
            m.quirk = index(&QUIRKS, &q.kind);
            m.amount = q.amount.clamp(0.0, 1.0);
            m.speed = q.speed.clamp(0.0, 1.0);
            m.mix = q.mix.clamp(0.0, 1.0);
        }
        m
    }
}

impl ReverbJson {
    pub fn settings(&self) -> ReverbSettings {
        ReverbSettings {
            kind: ReverbKind::from_index(REVERBS.iter().position(|k| *k == self.kind).unwrap_or(0)),
            time: self.time.clamp(0.1, 12.0),
            mix: self.mix.clamp(0.0, 1.0),
            damp: self.damp.clamp(0.0, 0.98),
        }
    }
}

impl GrainJson {
    pub fn settings(&self) -> GrainSettings {
        GrainSettings {
            amount: self.amount,
            size_ms: self.size_ms,
            density: self.density,
            spray_ms: self.spray_ms,
            jitter_ct: self.jitter_ct,
            reverse: self.reverse,
            octave: self.octave,
            freeze: false,
        }
        .clamped()
    }
}

impl TuneJson {
    pub fn settings(&self) -> TuneSettings {
        TuneSettings {
            amount: self.amount,
            note: self.note,
            ring: self.ring,
        }
        .clamped()
    }
}

/// One element effect rack as the lab saves it (`racks`: A, then B).
#[derive(Deserialize, Clone, Debug, Default)]
pub struct RackJson {
    pub reverb: Option<ReverbJson>,
    #[serde(default)]
    pub granular: GrainJson,
    #[serde(default)]
    pub tune: TuneJson,
    #[serde(default)]
    pub math: MathJson,
}

impl RackJson {
    pub fn settings(&self) -> FxSettings {
        FxSettings {
            reverb: self
                .reverb
                .as_ref()
                .map_or(ReverbSettings::OFF, ReverbJson::settings),
            grain: self.granular.settings(),
            tune: self.tune.settings(),
            math: self.math.settings(),
        }
    }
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

/// A playable sound as the lab stores it in a kit slot: elements, beater, choke group.
#[derive(Deserialize, Clone, Debug)]
pub struct SoundJson {
    pub patch: Vec<ElementJson>,
    pub beater: Option<BeaterJson>,
    #[serde(default)]
    pub choke: u8,
}

/// One kit key: a sound played exactly as stored (no transposition).
#[derive(Deserialize, Clone, Debug)]
pub struct KitSlotJson {
    #[serde(default)]
    pub name: String,
    pub sound: SoundJson,
}

/// A lab patch file. Unknown fields (sequencer, Aphex, mod table...) are ignored here.
#[derive(Deserialize, Clone, Debug)]
pub struct PatchFile {
    #[serde(default = "master")]
    pub master: f64,
    pub beater: Option<BeaterJson>,
    pub reverb: Option<ReverbJson>,
    #[serde(default)]
    pub granular: GrainJson,
    #[serde(default)]
    pub tune: TuneJson,
    #[serde(default)]
    pub math: MathJson,
    #[serde(default)]
    pub racks: Vec<RackJson>,
    #[serde(default)]
    pub voice: VoiceJson,
    pub patch: Vec<ElementJson>,
    /// Kit: note (semitones, as a string key) -> slot.
    #[serde(default)]
    pub kit: BTreeMap<String, KitSlotJson>,
    #[serde(default = "d_true")]
    pub kit_on: bool,
    /// 1 = 12 notes per octave (version-1 files stored percent).
    #[serde(default = "d_one")]
    pub pitch_scale: f64,
    /// The lab's sequencer (patterns A-D, chain, tempo); `kd-play --seq` and `kd-render --loop` play it.
    #[serde(default)]
    pub seq: Option<seq::SeqJson>,
}

/// A sound resolved for one note, with normalisation gains computed: ready to load into the
/// engine on the audio thread (plain data, `Copy`, no allocation).
#[derive(Clone, Copy)]
pub struct Prepared {
    pub elements: [Element; MAX_ELEMENTS],
    pub lfo: LfoSet,
    pub beater: Beater,
    pub choke: u8,
}

impl Prepared {
    /// Whether releasing the key damps this sound (an organ, or a tine element with `release_ms` > 0). The sustain
    /// pedal holds such a sound; for every other (one-shot) sound it means ghost notes.
    pub fn damped(&self) -> bool {
        self.elements.iter().any(|e| {
            e.enabled
                && (e.method == Method::Organ || e.method == Method::Tine && e.params[18] > 0.0)
        })
    }

    pub fn load(&self, e: &mut Engine) {
        e.patch = self.elements;
        e.beater = self.beater;
        e.lfo = self.lfo;
        e.choke = self.choke;
    }
}

/// Engine-wide settings from a file (the lab's `Bus` plus master).
#[derive(Clone, Copy)]
pub struct BusSettings {
    pub master: f64,
    pub reverb: ReverbSettings,
    pub steal: Steal,
    pub duck: f64,
    pub grain: GrainSettings,
    pub tune: TuneSettings,
    pub math: MathSettings,
    pub racks: [FxSettings; FX_RACKS],
}

impl BusSettings {
    pub fn load(&self, e: &mut Engine) {
        e.master = self.master;
        e.reverb = self.reverb;
        e.steal = self.steal;
        e.duck = self.duck;
        e.grain = self.grain;
        e.tune = self.tune;
        e.math = self.math;
        e.racks = self.racks;
    }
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
        elements_of(&self.patch, semitones, sr)
    }

    /// The bus settings (master, reverb, voice stealing, ducking).
    pub fn bus(&self) -> BusSettings {
        let r = self.reverb.clone().unwrap_or(ReverbJson {
            kind: "hall".into(),
            time: 4.0,
            mix: 0.04,
            damp: 0.4,
        });
        BusSettings {
            master: self.master,
            reverb: r.settings(),
            steal: if self.voice.steal == "quietest" {
                Steal::Quietest
            } else {
                Steal::Oldest
            },
            duck: self.voice.duck.clamp(0.0, 1.0),
            grain: self.granular.settings(),
            tune: self.tune.settings(),
            math: self.math.settings(),
            racks: std::array::from_fn(|i| {
                self.racks
                    .get(i)
                    .map_or(FxSettings::OFF, RackJson::settings)
            }),
        }
    }

    /// Pitch scaling as a factor (1 = 12 notes per octave).
    pub fn scale(&self) -> f64 {
        if self.pitch_scale.abs() > 4.0 {
            self.pitch_scale / 100.0
        } else {
            self.pitch_scale
        }
    }

    /// The sound a note plays, as in the lab (`resolveNote`): its kit slot as stored when the kit
    /// is on, otherwise the patch; step locks apply first (a lock means the same as editing the
    /// sound). Returns the sound and the semitones to transpose it by (0 for a kit slot).
    pub fn resolve(&self, note: i32, locks: &seq::Locks) -> (SoundJson, f64) {
        let slot = if self.kit_on {
            self.kit.get(&note.to_string())
        } else {
            None
        };
        let (mut sound, semis) = match slot {
            Some(k) => (k.sound.clone(), 0.0),
            None => (
                SoundJson {
                    patch: self.patch.clone(),
                    beater: self.beater.clone(),
                    choke: self.voice.choke,
                },
                note as f64 * self.scale(),
            ),
        };
        seq::apply_locks(&mut sound, locks);
        (sound, semis)
    }

    /// What a note plays, ready to load into the engine. (Aphex variation and the mod knob are
    /// lab-only and not applied.)
    pub fn prepare(&self, note: i32, sr: f64) -> Result<Prepared, String> {
        self.prepare_locked(note, &seq::Locks::new(), sr)
    }

    /// [`prepare`](Self::prepare) with a step's parameter locks.
    pub fn prepare_locked(
        &self,
        note: i32,
        locks: &seq::Locks,
        sr: f64,
    ) -> Result<Prepared, String> {
        let (sound, semis) = self.resolve(note, locks);
        Ok(Prepared {
            elements: elements_of(&sound.patch, semis, sr)?,
            lfo: LfoSet::OFF,
            beater: beater_of(sound.beater.as_ref()),
            choke: sound.choke,
        })
    }

    /// Load the patch (at `semitones`, ignoring the kit) and its bus settings into the engine.
    pub fn apply(&self, engine: &mut Engine, semitones: f64) -> Result<(), String> {
        self.bus().load(engine);
        Prepared {
            elements: self.elements(semitones, engine.sample_rate())?,
            lfo: LfoSet::OFF,
            beater: beater_of(self.beater.as_ref()),
            choke: self.voice.choke,
        }
        .load(engine);
        Ok(())
    }
}

fn beater_of(b: Option<&BeaterJson>) -> Beater {
    let b = b.cloned().unwrap_or(BeaterJson {
        kind: "none".into(),
        hardness: 0.5,
        layer: 0.25,
        tone: 1.0,
    });
    Beater {
        kind: BeaterKind::from_index(BEATERS.iter().position(|k| *k == b.kind).unwrap_or(0)),
        hardness: b.hardness.clamp(0.0, 1.0),
        layer: b.layer.clamp(0.0, 4.0),
        tone: b.tone.clamp(0.0, 1.0),
    }
}

/// Engine elements for a list of element settings, `semitones` above as saved.
pub fn elements_of(
    patch: &[ElementJson],
    semitones: f64,
    sr: f64,
) -> Result<[Element; MAX_ELEMENTS], String> {
    let spec = spec();
    let ratio = (2.0f64).powf(semitones / 12.0);
    let mut out = [Element::OFF; MAX_ELEMENTS];
    for (i, e) in patch.iter().take(MAX_ELEMENTS).enumerate() {
        if !e.enabled || e.lfo {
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
            width: e.width.clamp(0.0, 1.0),
            fx: match e.fx.as_deref() {
                Some("a") => 1,
                Some("b") => 2,
                _ => 0,
            },
        };
    }
    Ok(out)
}

/// The control side of a live host: the loaded file and a cache of prepared notes (computing a
/// sound's normalisation gains takes a few ms, so each note is prepared once, off the audio thread).
pub struct Rig {
    pub file: PatchFile,
    sr: f64,
    cache: HashMap<(i32, String), Prepared>,
}

impl Rig {
    pub fn new(file: PatchFile, sr: f64) -> Rig {
        Rig {
            file,
            sr,
            cache: HashMap::new(),
        }
    }
    /// Replace the file (e.g. after it was saved again from the lab); clears the cache.
    pub fn set_file(&mut self, file: PatchFile) {
        self.file = file;
        self.cache.clear();
    }
    pub fn sound(&mut self, note: i32) -> Result<Prepared, String> {
        self.sound_locked(note, &seq::Locks::new())
    }
    /// A note with a step's locks (cached per note and locks).
    pub fn sound_locked(&mut self, note: i32, locks: &seq::Locks) -> Result<Prepared, String> {
        let key = (note, format!("{locks:?}"));
        if let Some(p) = self.cache.get(&key) {
            return Ok(*p);
        }
        let p = self.file.prepare_locked(note, locks, self.sr)?;
        self.cache.insert(key, p);
        Ok(p)
    }
    /// Prepare a range of notes ahead of playing (avoids a few ms of latency on first use).
    pub fn warm(&mut self, notes: impl Iterator<Item = i32>) {
        for n in notes {
            let _ = self.sound(n);
        }
    }
}

/// A fresh engine on the heap. It is several MB (voices, reverb and effect histories) and may pass
/// through the stack on the way, so it is built on a thread with room for that.
pub fn new_engine(sr: f64) -> Box<Engine> {
    let mut e = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| Box::new(Engine::new_const()))
        .expect("engine thread")
        .join()
        .expect("engine");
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
    render_hits(file, notes, velocity, seconds, sr, 1, 0.0)
}

/// Like [`render_chord`], struck `hits` times `every` seconds apart in one engine, so that each
/// strike draws its own noise and variation as it would when played.
pub fn render_hits(
    file: &PatchFile,
    notes: &[f64],
    velocity: f64,
    seconds: f64,
    sr: f64,
    hits: usize,
    every: f64,
) -> Result<(Vec<f32>, Vec<f32>), String> {
    let mut e = new_engine(sr);
    let n = (seconds * sr) as usize;
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    let gap = (every * sr) as usize;
    for hit in 0..hits.max(1) {
        for &st in notes {
            file.apply(&mut e, st)?;
            e.trigger(velocity);
        }
        let from = (hit * gap).min(n);
        let to = if hit + 1 < hits {
            ((hit + 1) * gap).min(n)
        } else {
            n
        };
        for (a, b) in l[from..to].chunks_mut(512).zip(r[from..to].chunks_mut(512)) {
            e.process_stereo(a, b);
        }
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
    fn kit_and_pitch_scale_resolve_like_the_lab() {
        // the lab saves kit keys as strings; pitch_scale 0.5 = quarter tones
        let json = KICK.replacen(
            "{\"master\":0.7,",
            r#"{"master":0.7,"pitch_scale":0.5,"voice":{"choke":2},
              "kit":{"3":{"name":"hat","sound":{"choke":1,"beater":{"kind":"metal ball"},
                "patch":[{"method":"reson","params":[200,2,0.5,0.3,0.2,8000,0.4,0.5,0.6,0.1,0.2]}]}}},"#,
            1,
        );
        let f = PatchFile::parse(&json).unwrap();
        let mut rig = Rig::new(f.clone(), 24000.0);
        let hat = rig.sound(3).unwrap();
        assert_eq!(hat.choke, 1);
        assert_eq!(hat.elements[0].method, Method::Reson);
        assert!(!hat.elements[1].enabled);
        let up = rig.sound(24).unwrap(); // 24 semitones x 0.5 = one octave
        assert_eq!(up.choke, 2);
        assert_eq!(
            up.elements[0].params[0],
            2.0 * f.elements(0.0, 24000.0).unwrap()[0].params[0]
        );
        let mut off = f.clone();
        off.kit_on = false;
        assert_eq!(
            off.prepare(3, 24000.0).unwrap().elements[0].method,
            Method::Osc
        );
        let mut e = new_engine(24000.0);
        f.bus().load(&mut e);
        hat.load(&mut e);
        e.trigger(0.9);
        let (mut l, mut r) = (vec![0.0f32; 2400], vec![0.0f32; 2400]);
        e.process_stereo(&mut l, &mut r);
        assert!(l.iter().any(|v| v.abs() > 0.01) && l.iter().all(|v| v.is_finite()));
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
