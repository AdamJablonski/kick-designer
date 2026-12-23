//! Polyphonic element engine: up to 10 elements per voice, 16 voices, no allocation.
//!
//! An *element* is one synthesis method with its own gain, onset delay and duration. A hit
//! on the instrument starts all enabled elements on one voice; elements are summed. This is
//! the first slice of the architecture in `docs/architecture.svg` (parameter maps, routing
//! and the shaper stage come next).
#![cfg_attr(not(test), no_std)]

use kd_dsp::util::TAU;
const PI: f64 = TAU * 0.5;
use kd_dsp::{
    BeaterKind, BodyRing, Contact, GrainSettings, Hit, MathSettings, Method, ReverbKind,
    ReverbSettings, Rotary, RotarySettings, Shape, Shaper, ToneFilter, TuneSettings, MAX_PARAMS,
};
use libm::{cos, exp, log10, pow, sin, tanh};

mod chain;
pub mod layout;
pub mod lfo;
pub use lfo::{LfoSet, Route, MAX_ROUTES};
use lfo::{LfoVoice, CTRL};

use chain::Chain;
pub use chain::{FxSettings, FX_RACKS};

pub const MAX_ELEMENTS: usize = 10;
pub const VOICES: usize = 16;
pub const FADE_MS: f64 = 20.0;
/// A choked voice fades by 60 dB over this time.
pub const CHOKE_MS: f64 = 5.0;
/// Internal block for the mono path (stack scratch for the right channel).
const CHUNK: usize = 256;

/// Which voice to take when all 16 are busy.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Steal {
    /// The voice started longest ago.
    Oldest,
    /// The voice with the lowest recent peak level (least audible cut).
    Quietest,
}

#[derive(Clone, Copy)]
pub struct Element {
    pub enabled: bool,
    pub method: Method,
    pub gain: f64,
    pub delay_ms: f64,
    pub dur_ms: f64,
    /// Raised-cosine fade-in at the element's start, 0–5 ms (0 = hard onset).
    pub attack_ms: f64,
    pub params: [f64; MAX_PARAMS],
    /// Precomputed peak-normalisation gain from `Hit::norm` (computed off the audio thread);
    /// `0.0` = unknown, in which case `trigger` probes synchronously (fine offline, not in real time).
    pub norm: f64,
    /// Waveshaper on the element's source, before its gain.
    pub shape: Shape,
    /// Stereo position -1 (left) .. 1 (right). Balance law: centre = full level on both sides,
    /// so the mono output is unchanged by the stereo engine.
    pub pan: f64,
    /// Stereo width 0..1: Haas delay (up to `HAAS_MS`) on the side away from the pan, for content above
    /// `WIDTH_SPLIT_HZ` only; below it the element stays mono. 0 = off.
    pub width: f64,
    /// Effect rack this element is sent to: 0 = none (it goes to the whole sound), 1 = A, 2 = B.
    pub fx: u8,
}

impl Element {
    pub const OFF: Element = Element {
        enabled: false,
        method: Method::Osc,
        gain: 1.0,
        delay_ms: 0.0,
        dur_ms: 400.0,
        attack_ms: 0.0,
        params: [0.0; MAX_PARAMS],
        norm: 0.0,
        shape: Shape::OFF,
        pan: 0.0,
        width: 0.0,
        fx: 0,
    };
}

/// Balance-law gains `(left, right)` for a pan position.
#[inline]
pub fn pan_gains(pan: f64) -> (f64, f64) {
    let p = pan.clamp(-1.0, 1.0);
    ((1.0 - p).min(1.0), (1.0 + p).min(1.0))
}

/// The thing that strikes the instrument; applies to every element (see `kd_dsp::beater`).
#[derive(Clone, Copy)]
pub struct Beater {
    pub kind: BeaterKind,
    /// 0 (softer/longer contact) .. 1 (harder/shorter), 0.5 = the beater's nominal hardness.
    pub hardness: f64,
    /// Level of the audible contact transient (the tick/thud/swish of the beater itself).
    pub layer: f64,
    /// Wet amount of the beater's tone filter (0 = off).
    pub tone: f64,
}

impl Beater {
    pub const NONE: Beater = Beater {
        kind: BeaterKind::None,
        hardness: 0.5,
        layer: 0.25,
        tone: 1.0,
    };
}

const NO_HIT: Option<Hit> = None;

/// Longest Haas delay (at width 1) and the crossover below which an element stays mono.
pub const HAAS_MS: f64 = 15.0;
pub const WIDTH_SPLIT_HZ: f64 = 200.0;
/// Delay line length per voice element: HAAS_MS at up to 96 kHz.
const HAAS_BUF: usize = 1536;

struct Voice {
    active: bool,
    started: u64,
    age: usize,
    delay: [usize; MAX_ELEMENTS],
    len: [usize; MAX_ELEMENTS],
    attack: [usize; MAX_ELEMENTS],
    gain: [f64; MAX_ELEMENTS],
    hits: [Option<Hit>; MAX_ELEMENTS],
    shape: [Shaper; MAX_ELEMENTS],
    pl: [f64; MAX_ELEMENTS],
    pr: [f64; MAX_ELEMENTS],
    /// Width: delay in samples (0 = off), low-pass state / coefficient, and the delay line of the high part.
    wd: [usize; MAX_ELEMENTS],
    wlp: [f64; MAX_ELEMENTS],
    wa: [f64; MAX_ELEMENTS],
    /// Which channel lags (the one away from the pan).
    wright: [bool; MAX_ELEMENTS],
    wbuf: [[f32; HAAS_BUF]; MAX_ELEMENTS],
    contact: Contact,
    tone: ToneFilter,
    tone_r: ToneFilter,
    /// Rack (0 = none) of each element, which racks this voice feeds, and their tone filters.
    route: [u8; MAX_ELEMENTS],
    sends: [bool; FX_RACKS],
    rack_tone: [[ToneFilter; 2]; FX_RACKS],
    ring: BodyRing,
    layer: f64,
    /// Choke group (0 = none); a new hit in the same group fades this voice out.
    choke: u8,
    releasing: bool,
    rel: f64,
    /// Peak level of the last rendered block (for `Steal::Quietest`).
    level: f64,
    /// Note this voice plays (`NO_NOTE` = none), so its key release can damp it.
    note: i32,
    /// Per-sample fall on key release (1.0 = the sound rings on whatever the key does).
    damp_mul: f64,
    /// Per-sample fall while `releasing` (a choke or a released key).
    rel_mul: f64,
    /// Stereo tremolo per element: rate (Hz) and depth (0 = off).
    trem_hz: [f64; MAX_ELEMENTS],
    trem: [f64; MAX_ELEMENTS],
    /// Elements acting as LFOs, and what they move while this voice sounds.
    lfo: LfoVoice,
    /// Which elements go through the organ bus (rotary speaker), and whether any does.
    organ: [bool; MAX_ELEMENTS],
    has_organ: bool,
}

// A `const` is required to repeat a non-Copy value in `[IDLE; VOICES]` inside a `const fn`.
#[allow(clippy::large_const_arrays)]
const IDLE: Voice = Voice {
    active: false,
    started: 0,
    age: 0,
    delay: [0; MAX_ELEMENTS],
    len: [0; MAX_ELEMENTS],
    attack: [0; MAX_ELEMENTS],
    gain: [0.0; MAX_ELEMENTS],
    hits: [NO_HIT; MAX_ELEMENTS],
    shape: [Shaper::OFF; MAX_ELEMENTS],
    pl: [1.0; MAX_ELEMENTS],
    pr: [1.0; MAX_ELEMENTS],
    wd: [0; MAX_ELEMENTS],
    wlp: [0.0; MAX_ELEMENTS],
    wa: [0.0; MAX_ELEMENTS],
    wright: [true; MAX_ELEMENTS],
    wbuf: [[0.0; HAAS_BUF]; MAX_ELEMENTS],
    contact: Contact::IDLE,
    tone: ToneFilter::OFF,
    tone_r: ToneFilter::OFF,
    route: [0; MAX_ELEMENTS],
    sends: [false; FX_RACKS],
    rack_tone: [const { [ToneFilter::OFF, ToneFilter::OFF] }; FX_RACKS],
    ring: BodyRing::OFF,
    layer: 0.0,
    choke: 0,
    releasing: false,
    rel: 1.0,
    level: 0.0,
    note: NO_NOTE,
    damp_mul: 1.0,
    rel_mul: 1.0,
    trem_hz: [0.0; MAX_ELEMENTS],
    trem: [0.0; MAX_ELEMENTS],
    lfo: LfoVoice::IDLE,
    organ: [false; MAX_ELEMENTS],
    has_organ: false,
};

/// An element's level `a` samples after its start: raised-cosine fade-in over `attack` samples,
/// half-Hann fade-out over the last `fade` samples.
#[inline]
fn envelope(a: usize, len: usize, attack: usize, fade: usize) -> f64 {
    let mut y = 1.0;
    if a < attack {
        y *= 0.5 * (1.0 - cos(PI * a as f64 / attack as f64));
    }
    let left = len - a;
    if left < fade {
        y *= 0.5 * (1.0 + cos(TAU * 0.5 * (1.0 - left as f64 / fade as f64)));
    }
    y
}

/// How loud the beater's own ring is relative to its tick at the same `layer`.
/// A ringing beater never keeps a voice alive longer than this many samples (about 10 s at 48 kHz).
const MAX_VOICE_AGE: usize = 480_000;
/// The note of a voice started by [`Engine::trigger`]: no key release reaches it.
pub const NO_NOTE: i32 = i32::MIN;
/// Where a tine element keeps the parameters the engine (not the source) acts on.
const TINE_TREM_HZ: usize = 16;
const TINE_TREM: usize = 17;
const TINE_RELEASE_MS: usize = 18;
/// The same for an organ element. A hit with no held key (sequencer, export) sounds for `gate_ms`.
const ORGAN_GATE_MS: usize = 16;
const ORGAN_RELEASE_MS: usize = 17;
const ORGAN_ROTARY: usize = 18;
const ORGAN_FAST: usize = 19;
const ORGAN_PREAMP: usize = 20;
/// How long the organ bus keeps running after its last voice, to empty the rotary's delay lines.
const ORGAN_TAIL_S: f64 = 0.05;
const RING_GAIN: f64 = 2.0;

const COMP_THRESH_DB: f64 = -3.0;
const COMP_KNEE_DB: f64 = 6.0;
const COMP_RATIO: f64 = 8.0;
const COMP_ATTACK_MS: f64 = 0.5;
const COMP_RELEASE_MS: f64 = 150.0;

/// Points of the in-to-out curve in a [`Probe`].
pub const CURVE: usize = 32;

/// The loudest dry sample since it was last taken, and what came out of the effects for each input
/// level (NaN where there was none).
#[derive(Clone, Copy)]
pub struct Probe {
    pub dry_peak: f32,
    pub curve: [f32; CURVE],
}

impl Probe {
    pub const EMPTY: Probe = Probe {
        dry_peak: 0.0,
        curve: [f32::NAN; CURVE],
    };
}

pub struct Engine {
    /// What a display may read about the last block; writing it changes no sound.
    pub probe: Probe,
    sr: f64,
    pub master: f64,
    pub patch: [Element; MAX_ELEMENTS],
    pub beater: Beater,
    /// Elements used as LFOs instead of being heard, and the parameters they drive.
    pub lfo: LfoSet,
    /// Master-bus reverb (off by default in the engine; the lab defaults to a 4 s hall).
    pub reverb: ReverbSettings,
    /// Running state of the whole-sound effects.
    chain: Chain,
    /// Settings of the element effect racks, see [`Element::fx`].
    pub racks: [FxSettings; FX_RACKS],
    rack_chains: [Chain; FX_RACKS],
    /// Master-bus granular smear (amount 0 = off), before the reverb.
    pub grain: GrainSettings,
    /// Sample math and quirk, after the grains and before the reverb (everything off = untouched).
    pub math: MathSettings,
    /// Subtle tuned comb after the sample math (amount 0 = off).
    pub tune: TuneSettings,
    voices: [Voice; VOICES],
    clock: u64,
    seed: u64,
    peak: f64,
    /// Master compressor gain (linear, 1 = no reduction).
    cg: f64,
    /// Gentle master compressor on/off (the tanh safety stage always stays on).
    pub comp: bool,
    /// Choke group given to the next triggered voice (0 = none). Part of the patch, so each kit
    /// slot can have its own (e.g. closed hat chokes open hat).
    pub choke: u8,
    pub steal: Steal,
    /// Reverb ducking 0..1: the wet signal is pulled down while the dry signal is loud.
    pub duck: f64,
    duck_env: f64,
    /// Samples rendered so far: the tremolo of every voice runs off this one clock.
    time: u64,
    rotary: Rotary,
    /// Rack (0 = none) of the organ element played last: the rotary speaker's output goes there.
    org_route: u8,
    /// Rotary and preamp settings of the organ sound played last.
    rot: RotarySettings,
    /// A live rotor speed switch (mod wheel); `None` follows the sound.
    rot_fast: Option<bool>,
    /// The organ bus of the chunk being rendered, and the samples it still has to run.
    org_l: [f32; CHUNK],
    org_r: [f32; CHUNK],
    org_tail: usize,
}

impl Engine {
    /// `const` so a host (e.g. the WASM module) can place it in static memory.
    pub const fn new_const() -> Engine {
        Engine {
            sr: 48000.0,
            master: 0.7,
            patch: [Element::OFF; MAX_ELEMENTS],
            beater: Beater::NONE,
            lfo: LfoSet::OFF,
            reverb: ReverbSettings::OFF,
            chain: Chain::new_const(),
            racks: [FxSettings::OFF; FX_RACKS],
            rack_chains: [Chain::new_const(), Chain::new_const()],
            grain: GrainSettings::OFF,
            math: MathSettings::OFF,
            tune: TuneSettings::OFF,
            voices: [IDLE; VOICES],
            clock: 0,
            seed: 1,
            peak: 0.0,
            cg: 1.0,
            comp: true,
            choke: 0,
            steal: Steal::Oldest,
            duck: 0.0,
            duck_env: 0.0,
            probe: Probe::EMPTY,
            time: 0,
            rotary: Rotary::new_const(),
            org_route: 0,
            rot: RotarySettings {
                mix: 0.0,
                fast: false,
                preamp: 0.0,
            },
            rot_fast: None,
            org_l: [0.0; CHUNK],
            org_r: [0.0; CHUNK],
            org_tail: 0,
        }
    }

    pub fn set_sample_rate(&mut self, sr: f64) {
        self.sr = sr;
    }

    pub fn sample_rate(&self) -> f64 {
        self.sr
    }

    /// Highest level reached before the limiter (master gain applied) since the last call, then
    /// reset. Above 1.0 the limiter is saturating: audible clipping.
    pub fn take_peak(&mut self) -> f64 {
        core::mem::take(&mut self.peak)
    }

    /// Silence the reverb tail (e.g. before an offline render).
    pub fn reset_reverb(&mut self) {
        self.chain.rv.reset();
    }

    /// Restart the noise / contact random stream, so an offline render is repeatable.
    pub fn reset_seed(&mut self) {
        self.seed = 1;
    }

    /// Silence everything and clear all running state (voices, reverb, compressor, ducking,
    /// random stream) but keep the settings: the next render starts exactly as from a fresh
    /// engine. For offline renders; not for use while playing.
    pub fn reset(&mut self) {
        for v in self.voices.iter_mut() {
            v.active = false;
        }
        self.chain.reset();
        for c in self.rack_chains.iter_mut() {
            c.reset();
        }
        self.cg = 1.0;
        self.duck_env = 0.0;
        self.peak = 0.0;
        self.clock = 0;
        self.seed = 1;
        self.time = 0;
        self.rotary.reset();
        self.org_route = 0;
        self.org_tail = 0;
    }

    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    /// A free voice, else a voice already fading out (choked), else one chosen by `steal`.
    fn pick_voice(&self) -> usize {
        if let Some(i) = self.voices.iter().position(|v| !v.active) {
            return i;
        }
        let key = |v: &Voice| -> (u8, f64) {
            let rank = if v.releasing { 0 } else { 1 };
            match self.steal {
                Steal::Oldest => (rank, v.started as f64),
                Steal::Quietest => (rank, v.level),
            }
        };
        let mut best = 0;
        for i in 1..VOICES {
            let (a, b) = (key(&self.voices[i]), key(&self.voices[best]));
            if a.0 < b.0 || (a.0 == b.0 && a.1 < b.1) {
                best = i;
            }
        }
        best
    }

    /// Start the patch on a free voice (or steal one, see [`Steal`]). `velocity` scales every element.
    pub fn trigger(&mut self, velocity: f64) {
        self.trigger_note(velocity, NO_NOTE);
    }

    /// The key for `note` came up: damp its voices that have a damper (a tine with `release_ms` > 0).
    /// Every other sound is a one-shot and rings on.
    pub fn release(&mut self, note: i32) {
        for v in self.voices.iter_mut() {
            if v.active && !v.releasing && v.note == note && note != NO_NOTE && v.damp_mul < 1.0 {
                v.releasing = true;
                v.rel_mul = v.damp_mul;
            }
        }
    }

    /// Switch the rotary speaker's speed while playing (`None` = as the organ sound says).
    pub fn set_rotary_fast(&mut self, fast: Option<bool>) {
        self.rot_fast = fast;
    }

    /// [`Engine::trigger`] for a held key: `note` is what [`Engine::release`] matches.
    pub fn trigger_note(&mut self, velocity: f64, note: i32) {
        let choke_mul = exp(-6.907755 / (CHOKE_MS * 1e-3 * self.sr)); // -60 dB over CHOKE_MS
        if self.choke > 0 {
            for v in self.voices.iter_mut() {
                if v.active && v.choke == self.choke {
                    v.releasing = true;
                    v.rel_mul = choke_mul;
                }
            }
        }
        // one contact per organ key: striking it again lets go of the voice already holding it
        if note != NO_NOTE {
            for v in self.voices.iter_mut() {
                if v.active && !v.releasing && v.has_organ && v.note == note {
                    v.releasing = true;
                    v.rel_mul = v.damp_mul;
                }
            }
        }
        let idx = self.pick_voice();
        self.clock += 1;
        let sr = self.sr;
        let (patch, voice) = (&self.patch, &mut self.voices[idx]);
        let b = self.beater;
        self.seed = self
            .seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        voice.contact = Contact::new(b.kind, b.hardness, velocity, sr, self.seed >> 11);
        voice.tone = ToneFilter::new(b.kind, b.hardness, velocity, b.tone, sr);
        voice.tone_r = voice.tone.clone();
        for pair in voice.rack_tone.iter_mut() {
            *pair = [voice.tone.clone(), voice.tone.clone()];
        }
        voice.sends = [false; FX_RACKS];
        voice.ring = BodyRing::new(b.kind, b.hardness, velocity, sr);
        voice.choke = self.choke;
        voice.releasing = false;
        voice.rel = 1.0;
        voice.level = 0.0;
        voice.note = note;
        voice.damp_mul = 1.0;
        voice.rel_mul = 1.0;
        voice.has_organ = false;
        voice.layer = if b.kind == BeaterKind::None {
            0.0
        } else {
            b.layer * velocity
        };
        voice.active = true;
        voice.started = self.clock;
        voice.age = 0;
        // beater coupling into every source: harder / faster strikes overdrive it more
        let couple = if b.kind == BeaterKind::None {
            0.0
        } else {
            (b.layer * 2.0).clamp(0.0, 1.0)
        };
        let drive_scale = pow(2.0, couple * (1.5 * (b.hardness - 0.5) + (velocity - 0.8)));
        voice.lfo.start(&self.lfo, patch, velocity, drive_scale);
        for (e, el) in patch.iter().enumerate() {
            if el.enabled {
                self.seed = self
                    .seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let mult = voice.lfo.mult[e];
                let params = lfo::source_params(&el.params, mult);
                voice.hits[e] = Some(Hit::with_norm(
                    el.method,
                    &params,
                    sr,
                    self.seed >> 11,
                    (el.norm > 0.0).then_some(el.norm),
                ));
                if let Some(h) = voice.hits[e].as_mut().filter(|_| mult <= 0.0) {
                    h.scale_drive(drive_scale);
                    h.set_velocity(velocity);
                }
                voice.trem[e] = 0.0;
                voice.organ[e] = el.method == Method::Organ;
                if voice.organ[e] {
                    voice.has_organ = true;
                    let mul = exp(-6.907755 / (el.params[ORGAN_RELEASE_MS].max(5.0) * 1e-3 * sr));
                    voice.damp_mul = if voice.damp_mul < 1.0 {
                        voice.damp_mul.max(mul)
                    } else {
                        mul
                    };
                    self.rot = RotarySettings {
                        mix: el.params[ORGAN_ROTARY],
                        fast: el.params[ORGAN_FAST] >= 0.5,
                        preamp: el.params[ORGAN_PREAMP],
                    };
                }
                if el.method == Method::Tine {
                    voice.trem_hz[e] = el.params[TINE_TREM_HZ];
                    voice.trem[e] = el.params[TINE_TREM].clamp(0.0, 1.0);
                    let ms = el.params[TINE_RELEASE_MS];
                    if ms > 0.0 {
                        // the slowest damper of the voice wins
                        let mul = exp(-6.907755 / (ms * 1e-3 * sr));
                        voice.damp_mul = if voice.damp_mul < 1.0 {
                            voice.damp_mul.max(mul)
                        } else {
                            mul
                        };
                    }
                }
                voice.delay[e] = (el.delay_ms * 1e-3 * sr) as usize;
                voice.len[e] = (el.dur_ms * 1e-3 * sr) as usize;
                // no key to let go of an organ (sequencer, export): it sounds for its gate time
                if el.method == Method::Organ && note == NO_NOTE {
                    let gate = (el.params[ORGAN_GATE_MS] * 1e-3 * sr) as usize;
                    voice.len[e] = voice.len[e].min(gate);
                }
                voice.attack[e] = (el.attack_ms.clamp(0.0, 5.0) * 1e-3 * sr) as usize;
                voice.gain[e] = el.gain * if mult > 0.0 { 1.0 } else { velocity };
                voice.lfo.gain_to[e] = voice.gain[e];
                voice.route[e] = if el.fx as usize <= FX_RACKS { el.fx } else { 0 };
                if voice.organ[e] {
                    self.org_route = voice.route[e];
                }
                if let Some(k) = (voice.route[e] as usize).checked_sub(1) {
                    voice.sends[k] = true;
                    self.rack_chains[k].fed = true;
                }
                voice.shape[e] = Shaper::new(el.shape);
                (voice.pl[e], voice.pr[e]) = pan_gains(el.pan);
                let w = el.width.clamp(0.0, 1.0);
                voice.wd[e] = if w > 0.0 {
                    ((w * HAAS_MS * 1e-3 * sr + 0.5) as usize).clamp(1, HAAS_BUF - 1)
                } else {
                    0
                };
                voice.wa[e] = 1.0 - exp(-TAU * WIDTH_SPLIT_HZ / sr);
                voice.wlp[e] = 0.0;
                voice.wright[e] = el.pan <= 0.0;
                voice.wbuf[e] = [0.0; HAAS_BUF];
            } else {
                voice.hits[e] = None;
            }
        }
    }

    /// Render `out.len()` mono samples (overwrites `out`). Identical to the stereo engine's
    /// mid signal through a mono reverb, so a centred patch sounds the same in mono and stereo.
    pub fn process(&mut self, out: &mut [f32]) {
        let mut right = [0.0f32; CHUNK];
        for l in out.chunks_mut(CHUNK) {
            let r = &mut right[..l.len()];
            self.render(l, r, false);
        }
    }

    /// Render a stereo block (overwrites both; equal lengths).
    pub fn process_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        assert_eq!(left.len(), right.len());
        self.render(left, right, true);
    }

    fn render(&mut self, l: &mut [f32], r: &mut [f32], stereo: bool) {
        // block by block, so the rack buses and the organ bus stay small
        for (l, r) in l.chunks_mut(CHUNK).zip(r.chunks_mut(CHUNK)) {
            self.render_chunk(l, r, stereo);
        }
    }

    fn render_chunk(&mut self, l: &mut [f32], r: &mut [f32], stereo: bool) {
        let sr = self.sr;
        let mut buses = [[[0.0f32; CHUNK]; 2]; FX_RACKS];
        self.render_voices(l, r, &mut buses);
        // the organ's one rotary speaker comes out on the whole sound or on its rack
        match self.org_route.checked_sub(1) {
            None => self.render_organ(l, r),
            Some(k) => {
                let [bl, br] = &mut buses[k as usize];
                self.render_organ(&mut bl[..l.len()], &mut br[..r.len()]);
            }
        }
        self.time += l.len() as u64;
        // the element racks, each on its own elements, then back into the whole sound
        for ((set, chain), bus) in self
            .racks
            .iter()
            .zip(self.rack_chains.iter_mut())
            .zip(buses.iter_mut())
        {
            if !chain.fed {
                continue;
            }
            let [bl, br] = bus;
            let (bl, br) = (&mut bl[..l.len()], &mut br[..r.len()]);
            if set.active() {
                chain.process(set, bl, br, sr);
            }
            for (o, x) in l.iter_mut().zip(bl.iter()) {
                *o += *x;
            }
            for (o, x) in r.iter_mut().zip(br.iter()) {
                *o += *x;
            }
        }
        // granular smear, sample math, tuned comb, then reverb, on the summed voices, before master gain and the limiter; its tail keeps ringing
        // after the voices have ended
        self.chain.rv.configure(self.reverb, sr);
        let reverb_on = self.reverb.kind != ReverbKind::Off;
        let mix = self.reverb.mix;
        let (datk, drel) = (exp(-1.0 / (2e-3 * sr)), exp(-1.0 / (150e-3 * sr)));
        for (sl, sr_) in l.iter_mut().zip(r.iter_mut()) {
            // ducking follows the dry hit, not the grains
            let dry = 0.5 * (*sl as f64 + *sr_ as f64);
            self.probe.dry_peak = self.probe.dry_peak.max(dry.abs() as f32);
            let (dl, dr) = self
                .chain
                .insert(&self.grain, &self.math, &self.tune, (*sl, *sr_), sr);
            let mid = 0.5 * (dl + dr);
            let bin = ((dry.clamp(-1.0, 1.0) * 0.5 + 0.5) * (CURVE - 1) as f64 + 0.5) as usize;
            if dry != 0.0 {
                self.probe.curve[bin.min(CURVE - 1)] = mid as f32;
            }
            let duck = if self.duck > 0.0 {
                let a = dry.abs();
                let c = if a > self.duck_env { datk } else { drel };
                self.duck_env = c * self.duck_env + (1.0 - c) * a;
                1.0 - self.duck.clamp(0.0, 1.0) * (2.0 * self.duck_env).min(1.0)
            } else {
                1.0
            };
            if stereo {
                let (wl, wr) = if reverb_on {
                    self.chain.rv.tick_stereo(mid)
                } else {
                    (0.0, 0.0)
                };
                *sl = (dl + mix * wl * duck) as f32;
                *sr_ = (dr + mix * wr * duck) as f32;
            } else {
                let w = if reverb_on {
                    self.chain.rv.tick(mid)
                } else {
                    0.0
                };
                *sl = (mid + mix * w * duck) as f32;
            }
        }
        self.master_stage(l, if stereo { Some(r) } else { None });
    }

    fn render_voices(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        buses: &mut [[[f32; CHUNK]; 2]; FX_RACKS],
    ) {
        let fade = (FADE_MS * 1e-3 * self.sr) as usize;
        l.fill(0.0);
        r.fill(0.0);
        let n = l.len();
        self.org_l[..n].fill(0.0);
        self.org_r[..n].fill(0.0);
        for v in self.voices.iter_mut().filter(|v| v.active) {
            if v.has_organ {
                self.org_tail = (ORGAN_TAIL_S * self.sr) as usize;
            }
            let mut any = false;
            let mut level = 0.0f64;
            for (i, (ol, or)) in l.iter_mut().zip(r.iter_mut()).enumerate() {
                let age = v.age + i;
                let (force, layer) = v.contact.tick();
                let (mut al, mut ar) = (0.0, 0.0);
                if v.lfo.active() {
                    for e in 0..MAX_ELEMENTS {
                        if v.lfo.mult[e] <= 0.0 {
                            continue;
                        }
                        let mut y = 0.0;
                        if let Some(h) = v.hits[e].as_mut() {
                            if age >= v.delay[e] && age - v.delay[e] < v.len[e] {
                                let a = age - v.delay[e];
                                y = v.shape[e].tick(h.tick()) * v.gain[e];
                                y *= envelope(a, v.len[e], v.attack[e], fade);
                            }
                        }
                        v.lfo.value[e] = y.clamp(-1.0, 1.0);
                    }
                    if age % CTRL == 0 {
                        v.lfo.apply(&mut v.hits, &mut v.trem_hz, &mut v.trem);
                    }
                    v.lfo.glide(&mut v.gain);
                }
                // what the elements send to the racks
                let mut sent = [[0.0f64; 2]; FX_RACKS];
                let (mut ol_, mut or_) = (0.0, 0.0);
                for e in 0..MAX_ELEMENTS {
                    if v.lfo.mult[e] > 0.0 {
                        continue; // an LFO is not heard, and does not keep the voice alive
                    }
                    if let Some(h) = v.hits[e].as_mut() {
                        if age < v.delay[e] {
                            any = true;
                            continue;
                        }
                        let a = age - v.delay[e];
                        if a >= v.len[e] {
                            continue;
                        }
                        any = true;
                        let mut y = v.shape[e].tick(h.tick_with(force)) * v.gain[e];
                        y *= envelope(a, v.len[e], v.attack[e], fade);
                        // suitcase tremolo: the sound swings between the two sides
                        let (mut pl, mut pr) = (v.pl[e], v.pr[e]);
                        if v.trem[e] > 0.0 {
                            let t = (self.time + i as u64) as f64 / self.sr;
                            let s = v.trem[e] * sin(TAU * v.trem_hz[e] * t);
                            pl *= 1.0 + s;
                            pr *= 1.0 - s;
                        }
                        let (cl, cr) = if v.wd[e] > 0 {
                            // Haas widening above the crossover; the low part is shared by both sides
                            v.wlp[e] += v.wa[e] * (y - v.wlp[e]);
                            let (low, high) = (v.wlp[e], y - v.wlp[e]);
                            let pos = age % HAAS_BUF;
                            v.wbuf[e][pos] = high as f32;
                            let late = v.wbuf[e][(pos + HAAS_BUF - v.wd[e]) % HAAS_BUF] as f64;
                            let (yl, yr) = if v.wright[e] {
                                (low + high, low + late)
                            } else {
                                (low + late, low + high)
                            };
                            (yl * pl, yr * pr)
                        } else {
                            (y * pl, y * pr)
                        };
                        match v.route[e] {
                            _ if v.organ[e] => {
                                ol_ += cl;
                                or_ += cr;
                            }
                            0 => {
                                al += cl;
                                ar += cr;
                            }
                            n => {
                                sent[n as usize - 1][0] += cl;
                                sent[n as usize - 1][1] += cr;
                            }
                        }
                    }
                }
                let lay = v.layer * (layer + v.ring.tick(force) * RING_GAIN);
                let (mut yl, mut yr) = (v.tone.tick(al) + lay, v.tone_r.tick(ar) + lay);
                if v.releasing {
                    v.rel *= v.rel_mul;
                    yl *= v.rel;
                    yr *= v.rel;
                    ol_ *= v.rel;
                    or_ *= v.rel;
                }
                if v.has_organ {
                    self.org_l[i] += ol_ as f32;
                    self.org_r[i] += or_ as f32;
                    level = level.max(ol_.abs()).max(or_.abs());
                }
                level = level.max(yl.abs()).max(yr.abs());
                for (k, bus) in buses.iter_mut().enumerate() {
                    if !v.sends[k] {
                        continue;
                    }
                    let mut xl = v.rack_tone[k][0].tick(sent[k][0]);
                    let mut xr = v.rack_tone[k][1].tick(sent[k][1]);
                    if v.releasing {
                        xl *= v.rel;
                        xr *= v.rel;
                    }
                    level = level.max(xl.abs()).max(xr.abs());
                    bus[0][i] += xl as f32;
                    bus[1][i] += xr as f32;
                }
                *ol += yl as f32;
                *or += yr as f32;
            }
            // the beater's own ring outlives the elements: a voice ends only once it has died away
            // (otherwise the cut would depend on the block size)
            any |= v.ring.alive() && v.age < MAX_VOICE_AGE;
            v.age += l.len();
            v.level = level;
            if !any || (v.releasing && v.rel < 1e-4) {
                v.active = false;
                v.releasing = false;
                for h in v.hits.iter_mut() {
                    *h = None;
                }
            }
        }
    }

    /// Add the organ bus to the chunk, through its preamp and rotary speaker.
    fn render_organ(&mut self, l: &mut [f32], r: &mut [f32]) {
        if self.org_tail == 0 {
            return;
        }
        let mut s = self.rot;
        s.fast = self.rot_fast.unwrap_or(s.fast);
        for (i, (ol, or)) in l.iter_mut().zip(r.iter_mut()).enumerate() {
            let (yl, yr) = self
                .rotary
                .tick(self.org_l[i] as f64, self.org_r[i] as f64, self.sr, s);
            *ol += yl as f32;
            *or += yr as f32;
        }
        self.org_tail = self.org_tail.saturating_sub(l.len());
    }

    /// Master gain, the gentle limiting compressor (stereo-linked) and the tanh safety stage.
    fn master_stage(&mut self, l: &mut [f32], mut r: Option<&mut [f32]>) {
        let m = self.master;
        let mut peak = self.peak;
        // very gentle feed-forward limiting compressor: untouched below ~-3 dBFS, then a soft
        // knee into a high ratio with a fast attack and a slow release, so stacked voices are
        // tamed smoothly instead of being squashed by the tanh stage alone
        let on = self.comp;
        let atk = exp(-1.0 / (COMP_ATTACK_MS * 1e-3 * self.sr));
        let rel = exp(-1.0 / (COMP_RELEASE_MS * 1e-3 * self.sr));
        let mut g = self.cg;
        let lo = COMP_THRESH_DB - 0.5 * COMP_KNEE_DB;
        let lo_lin = exp(lo * core::f64::consts::LN_10 / 20.0);
        for i in 0..l.len() {
            let vl = m * l[i] as f64;
            let vr = r.as_deref().map_or(vl, |r| m * r[i] as f64);
            let lvl = vl.abs().max(vr.abs());
            peak = peak.max(lvl);
            if on {
                let target = if lvl <= lo_lin {
                    1.0
                } else {
                    let x = 20.0 * log10(lvl);
                    let over = x - COMP_THRESH_DB;
                    let y = if 2.0 * over > COMP_KNEE_DB {
                        COMP_THRESH_DB + over / COMP_RATIO
                    } else {
                        let k = over + 0.5 * COMP_KNEE_DB;
                        x + (1.0 / COMP_RATIO - 1.0) * k * k / (2.0 * COMP_KNEE_DB)
                    };
                    exp((y - x) * core::f64::consts::LN_10 / 20.0)
                };
                let c = if target < g { atk } else { rel };
                g = c * g + (1.0 - c) * target;
            }
            let gain = if on { g } else { 1.0 };
            l[i] = tanh(vl * gain) as f32; // master gain + soft safety clip
            if let Some(r) = r.as_deref_mut() {
                r[i] = tanh(vr * gain) as f32;
            }
        }
        self.cg = g;
        self.peak = peak;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kd_dsp::Reverb;

    fn kick(e: &mut Engine) {
        e.patch[0] = Element {
            enabled: true,
            method: Method::Osc,
            gain: 1.0,
            delay_ms: 0.0,
            dur_ms: 400.0,
            attack_ms: 0.0,
            // f_end, ratio, tau_ms, t60, click, click_hp, click_ms, drive
            params: {
                let mut p = [0.0; MAX_PARAMS];
                p[..8].copy_from_slice(&[50.0, 4.0, 15.0, 0.4, 0.2, 3000.0, 6.0, 2.0]);
                p
            },
            norm: 0.0,
            shape: Shape::OFF,
            pan: 0.0,
            width: 0.0,
            fx: 0,
        };
    }

    fn render(e: &mut Engine, n: usize) -> std::vec::Vec<f32> {
        let mut out = std::vec![0.0f32; n];
        for chunk in out.chunks_mut(128) {
            e.process(chunk);
        }
        out
    }

    fn organ() -> Engine {
        let mut e = Engine::new_const();
        let mut params = [0.0; MAX_PARAMS];
        params[..21].copy_from_slice(&[
            220.0, 8.0, 0.0, 8.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 3.0, 0.3, 0.0, 3.0, 1.0,
            300.0, 20.0, 1.0, 0.0, 0.0,
        ]);
        e.patch[0] = Element {
            enabled: true,
            method: Method::Organ,
            params,
            dur_ms: 20000.0,
            ..Element::OFF
        };
        e
    }

    /// Peak of the last tenth of `n` samples rendered from `e`.
    fn tail_level(e: &mut Engine, n: usize) -> f32 {
        let mut out = vec![0.0f32; n];
        e.process(&mut out);
        out[n - n / 10..].iter().fold(0.0, |m, v| m.max(v.abs()))
    }

    #[test]
    fn a_held_organ_key_does_not_fade() {
        let mut e = organ();
        e.trigger_note(0.8, 2);
        let early = tail_level(&mut e, 24000);
        let late = tail_level(&mut e, 48000 * 5);
        assert!(late > 0.8 * early, "{early} {late}");
        e.release(2);
        assert!(tail_level(&mut e, 9600) < 0.001, "released key is silent");
        assert_eq!(e.active_voices(), 0);
    }

    #[test]
    fn an_organ_hit_without_a_key_lasts_its_gate() {
        let mut e = organ();
        e.trigger(0.8);
        assert!(tail_level(&mut e, 9600) > 0.05);
        assert!(tail_level(&mut e, 24000) < 0.001);
    }

    #[test]
    fn striking_an_organ_key_again_does_not_stack_voices() {
        let mut e = organ();
        for _ in 0..5 {
            e.trigger_note(0.8, 2);
            tail_level(&mut e, 4800);
        }
        assert_eq!(e.active_voices(), 1);
    }

    #[test]
    fn a_rack_takes_the_organ_after_its_rotary_speaker() {
        let play = |route: u8| {
            let mut e = organ();
            e.patch[0].fx = route;
            e.trigger(0.8);
            render(&mut e, 24000)
        };
        let dry = play(0);
        for (a, b) in dry.iter().zip(play(1)) {
            assert!((a - b).abs() < 1e-6, "an empty rack changes nothing");
        }
    }

    #[test]
    fn the_rotary_switch_changes_the_sound_and_the_block_size_does_not() {
        let run = |fast: bool, block: usize| {
            let mut e = organ();
            e.set_rotary_fast(Some(fast));
            e.trigger_note(0.8, 2);
            let mut out = vec![0.0f32; 48000];
            for c in out.chunks_mut(block) {
                e.process(c);
            }
            out
        };
        assert_eq!(run(false, 64), run(false, 1000));
        assert!(run(false, 512) != run(true, 512));
    }

    fn keys() -> Engine {
        let mut e = Engine::new_const();
        let mut params = [0.0; MAX_PARAMS];
        params[..19].copy_from_slice(&[
            220.0, 1.0, 10.0, 6.0, 0.6, 0.3, 0.2, 6.0, 0.2, 0.5, 0.3, 0.2, 0.5, 0.0, 3.0, 1.0, 4.0,
            0.0, 100.0,
        ]);
        e.patch[0] = Element {
            enabled: true,
            method: Method::Tine,
            params,
            dur_ms: 4000.0,
            ..Element::OFF
        };
        e
    }

    #[test]
    fn releasing_a_key_damps_only_that_tine() {
        let mut e = keys();
        e.trigger_note(0.8, 3);
        e.trigger_note(0.8, 7);
        let mut out = vec![0.0f32; 4800];
        e.process(&mut out);
        e.release(5);
        e.process(&mut out);
        assert_eq!(e.active_voices(), 2, "another key's release");
        e.release(3);
        let mut long = vec![0.0f32; 9600];
        e.process(&mut long);
        assert_eq!(e.active_voices(), 1, "the released tine stops");
    }

    #[test]
    fn a_drum_ignores_the_key_release() {
        let mut e = Engine::new_const();
        kick(&mut e);
        let mut a = e.patch[0];
        a.dur_ms = 500.0;
        e.patch[0] = a;
        e.trigger_note(0.8, 3);
        e.release(3);
        let mut out = vec![0.0f32; 9600];
        e.process(&mut out);
        assert_eq!(e.active_voices(), 1);
    }

    #[test]
    fn a_harder_strike_changes_the_tine_tone() {
        // share of the signal's energy in its sample-to-sample change: higher = brighter
        let bright = |v: f64| {
            let mut e = keys();
            e.comp = false;
            e.master = 0.05;
            e.trigger(v);
            let mut out = vec![0.0f32; 4800];
            e.process(&mut out);
            let d: f32 = out.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
            d / out.iter().map(|x| x * x).sum::<f32>()
        };
        assert!(
            bright(1.0) > 1.2 * bright(0.3),
            "{} {}",
            bright(1.0),
            bright(0.3)
        );
    }

    #[test]
    fn reset_seed_makes_renders_repeatable() {
        let mut e = Engine::new_const();
        e.set_sample_rate(24000.0);
        e.beater = Beater {
            kind: BeaterKind::Brush,
            ..Beater::NONE
        }; // noisy strike
        e.patch[0] = Element {
            enabled: true,
            ..Element::OFF
        };
        e.patch[0].params[..8].copy_from_slice(&[50.0, 4.0, 15.0, 0.4, 0.0, 3000.0, 6.0, 2.0]);
        let run = |e: &mut Engine| {
            e.reset_seed();
            e.trigger(0.9);
            let mut b = [0.0f32; 2048];
            e.process(&mut b);
            for _ in 0..40 {
                e.process(&mut [0.0f32; 2048]); // let the voice end
            }
            b
        };
        let a = run(&mut e);
        assert_eq!(a, run(&mut e));
        // a full reset also clears compressor / reverb state left by a loud earlier hit
        e.master = 2.0;
        e.trigger(1.0);
        e.process(&mut [0.0f32; 512]);
        e.master = 0.7;
        e.reset();
        assert_eq!(a, run(&mut e));
    }

    #[test]
    fn silent_until_triggered_then_sounds_then_ends() {
        let mut e = Engine::new_const();
        kick(&mut e);
        assert!(render(&mut e, 512).iter().all(|&x| x == 0.0));
        e.trigger(1.0);
        assert_eq!(e.active_voices(), 1);
        let out = render(&mut e, 48000);
        assert!(out.iter().all(|x| x.is_finite()));
        assert!(out.iter().any(|&x| x.abs() > 0.3));
        assert_eq!(e.active_voices(), 0, "voice must be released after dur_ms");
        assert!(out[out.len() - 256..].iter().all(|&x| x == 0.0));
    }

    #[test]
    fn block_size_does_not_change_the_sound() {
        let (mut a, mut b) = (Engine::new_const(), Engine::new_const());
        kick(&mut a);
        kick(&mut b);
        a.trigger(0.8);
        b.trigger(0.8);
        let x = render(&mut a, 4096);
        let mut y = std::vec![0.0f32; 4096];
        b.process(&mut y);
        assert_eq!(x, y);
    }

    #[test]
    fn velocity_scales_level() {
        let (mut a, mut b) = (Engine::new_const(), Engine::new_const());
        kick(&mut a);
        kick(&mut b);
        a.trigger(1.0);
        b.trigger(0.25);
        let pk = |v: &[f32]| v.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(pk(&render(&mut a, 4800)) > pk(&render(&mut b, 4800)));
    }

    #[test]
    fn voice_stealing_never_exceeds_16() {
        let mut e = Engine::new_const();
        kick(&mut e);
        for _ in 0..40 {
            e.trigger(1.0);
            let _ = render(&mut e, 64);
            assert!(e.active_voices() <= VOICES);
        }
    }

    #[test]
    fn all_methods_run_as_elements_with_delay() {
        let mut e = Engine::new_const();
        for chunk in kd_dsp::methods::METHODS.chunks(MAX_ELEMENTS) {
            for e_ in e.patch.iter_mut() {
                e_.enabled = false;
            }
            for (i, m) in chunk.iter().enumerate() {
                let mut p = [0.0; MAX_PARAMS];
                // mid-range-ish safe values per method, click off
                let set: &[f64] = match m {
                    Method::Osc => &[50.0, 4.0, 15.0, 0.4, 0.0, 3000.0, 6.0, 2.0],
                    Method::Duffing => &[60.0, 0.05, 10.0, 0.0, 3000.0, 6.0, 2.0],
                    Method::Dispersion => &[0.5, 80.0, -0.9, -0.6, 0.4, 60.0, 0.4, 0.5, 2.0],
                    Method::Cycle => &[200.0, 50.0, 5.0, 0.5, 0.5, 8.0, 0.0, 5.0, 2.0],
                    Method::Modal => &[
                        80.0, 0.1, 50.0, 0.0, 5.0, 1.6, 2.1, 2.3, 2.7, 3.0, 0.6, 0.4, 0.3, 0.2,
                        0.2, 0.1, 1.0, 0.6, 0.4, 0.3, 0.2, 0.1,
                    ],
                    Method::Reson => &[
                        150.0, 2.0, 3.1, 4.7, 6.3, 7.9, 9.4, 11.0, 0.5, 0.4, 0.3, 0.3, 0.2, 0.2,
                        0.15, 0.1, 1.0, 0.7, 0.6, 0.5, 0.4, 0.3, 0.2, 0.1,
                    ],
                    Method::Fm => &[60.0, 3.0, 10.0, 0.4, 1.41, 4.0, 40.0, 0.3, 0.0, 5.0, 2.0],
                    Method::Fm4 => &[
                        60.0, 3.0, 10.0, 0.4, 2.0, 1.41, 2.0, 3.5, 4.0, 2.0, 3.0, 40.0, 80.0, 30.0,
                        0.3, 0.0, 5.0, 2.0,
                    ],
                    Method::Metal => &[200.0, 2.0, 10.0, 0.4, 0.2, 1500.0, 9000.0, 0.0, 5.0, 2.0],
                    Method::Rattle => &[30.0, 0.9, 0.3, 1500.0, 2.0, 0.05, 0.5, 0.8, 2.0],
                    Method::Organ => &[
                        220.0, 8.0, 0.0, 8.0, 4.0, 0.0, 2.0, 0.0, 0.0, 1.0, 0.5, 3.0, 0.3, 0.1,
                        3.0, 1.0, 500.0, 30.0, 0.8, 0.0, 0.3,
                    ],
                    Method::Tine => &[
                        220.0, 1.0, 10.0, 4.0, 0.6, 0.3, 0.2, 6.0, 0.2, 0.5, 0.3, 0.2, 0.5, 0.1,
                        3.0, 1.0, 4.0, 0.3, 200.0,
                    ],
                    Method::Hat => &[3000.0, 2.5, 0.5, 0.3, 0.5, 0.6, 0.3, 1.0, 0.0, 5.0, 2.0],
                    Method::Shaker => &[
                        4000.0, 3.0, 7000.0, 4.0, 0.5, 3000.0, 3.0, 90.0, 0.4, 2.0, 140.0, 0.6,
                        0.85, 0.3, 0.2, 0.3, 1.0, 0.5,
                    ],
                    Method::Cymbal => &[
                        5.0, 440.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.2, 0.3, 0.2, 1.0, 0.5, 1.0,
                    ],
                    Method::Pot => &[
                        400.0, 4.0, 0.8, 1.5, 0.5, 0.5, 0.5, 4000.0, 1.0, 10.0, 0.3, 700.0, 1.0,
                        0.3, 0.0, 0.5, 1.0,
                    ],
                };
                p[..set.len()].copy_from_slice(set);
                e.patch[i] = Element {
                    enabled: true,
                    method: *m,
                    gain: 0.3,
                    delay_ms: 2.0 * i as f64,
                    dur_ms: 300.0,
                    attack_ms: 0.0,
                    params: p,
                    norm: 0.0,
                    shape: Shape::OFF,
                    pan: 0.0,
                    width: 0.0,
                    fx: 0,
                };
            }
            e.trigger(1.0);
            let out = render(&mut e, 24000);
            assert!(out.iter().all(|x| x.is_finite()));
            assert!(out.iter().any(|&x| x.abs() > 0.1));
        }
    }

    #[test]
    fn the_beater_rings_on_every_method_and_independently_of_the_block_size() {
        let render = |block: usize, kind: BeaterKind| {
            let mut e = Engine::new_const();
            kick(&mut e);
            e.patch[0].dur_ms = 30.0; // elements end long before the beater's ring does
            e.beater = Beater {
                kind,
                hardness: 0.8,
                layer: 0.8,
                tone: 0.0,
            };
            e.trigger(1.0);
            let mut out = Vec::new();
            while out.len() < 24000 {
                let mut b = vec![0.0f32; block];
                e.process(&mut b);
                out.extend(b);
            }
            out.truncate(24000);
            out
        };
        let (a, b) = (
            render(64, BeaterKind::MetalBall),
            render(512, BeaterKind::MetalBall),
        );
        let diff = a
            .iter()
            .zip(&b)
            .fold(0.0f32, |m, (x, y)| m.max((x - y).abs()));
        assert!(diff < 1e-4, "block size changes the output by {diff}");
        // 200 ms after the 30 ms element, the metal ball still rings; with no beater it is silent
        let late = |x: &[f32]| x[9600..12000].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(
            late(&a) > 0.01,
            "the metal ball should still ring: {}",
            late(&a)
        );
        assert!(late(&render(128, BeaterKind::None)) < 1e-3);
    }

    #[test]
    fn precomputed_norm_matches_trigger_time_probe() {
        for m in [Method::Duffing, Method::Dispersion, Method::Modal] {
            let mut p = [0.0; MAX_PARAMS];
            // mid-range-ish values valid for each method's first 9 params
            for (i, v) in [60.0, 0.05, 20.0, 0.2, 0.3, 0.4, 0.3, 0.5, 1.5]
                .iter()
                .enumerate()
            {
                p[i] = *v;
            }
            if m == Method::Dispersion {
                p[..9].copy_from_slice(&[0.5, 60.0, -0.8, -0.5, 0.3, 55.0, 0.5, 0.5, 1.5]);
            }
            if m == Method::Modal {
                p[..22].copy_from_slice(&[
                    100.0, 0.1, 40.0, 0.3, 4.0, 1.6, 2.1, 2.3, 2.6, 2.9, 0.5, 0.4, 0.3, 0.3, 0.2,
                    0.2, 1.0, 0.6, 0.5, 0.4, 0.3, 0.2,
                ]);
            }
            let norm = Hit::norm(m, &p, 24000.0);
            assert!(norm.is_finite() && norm > 0.0);
            let mut out = std::vec::Vec::new();
            for n in [0.0, norm] {
                let mut e = Engine::new_const();
                e.set_sample_rate(24000.0);
                e.patch[0] = Element {
                    enabled: true,
                    method: m,
                    gain: 0.5,
                    delay_ms: 0.0,
                    dur_ms: 300.0,
                    params: p,
                    attack_ms: 0.0,
                    norm: n,
                    shape: Shape::OFF,
                    pan: 0.0,
                    width: 0.0,
                    fx: 0,
                };
                e.trigger(1.0);
                out.push(render(&mut e, 4096));
            }
            assert_eq!(out[0], out[1], "{m:?}");
        }
    }

    #[test]
    fn attack_fades_in_the_element() {
        let early = |attack_ms: f64| {
            let mut e = Engine::new_const();
            e.set_sample_rate(24000.0);
            kick(&mut e);
            e.patch[0].attack_ms = attack_ms;
            e.trigger(1.0);
            let out = render(&mut e, 2400);
            let first: f64 = out[..60].iter().map(|v| (*v as f64).powi(2)).sum();
            let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            (first, peak)
        };
        let (hard, p0) = early(0.0);
        let (soft, p5) = early(5.0);
        assert!(
            soft < 0.1 * hard,
            "first 2.5 ms should be much quieter: {soft} vs {hard}"
        );
        assert!(p5 > 0.3 * p0, "the sound must still arrive after the fade");
    }

    /// High-frequency share of the signal: energy of the first difference over total energy.
    fn brightness(x: &[f32]) -> f64 {
        let total: f64 = x.iter().map(|v| (*v as f64).powi(2)).sum();
        let diff: f64 = x.windows(2).map(|w| ((w[1] - w[0]) as f64).powi(2)).sum();
        diff / total.max(1e-18)
    }

    fn reson_patch(e: &mut Engine) {
        let mut p = [0.0; MAX_PARAMS];
        p[..24].copy_from_slice(&[
            150.0, 2.0, 3.1, 4.7, 6.3, 7.9, 9.4, 11.0, 0.5, 0.4, 0.3, 0.3, 0.2, 0.2, 0.15, 0.1,
            1.0, 0.7, 0.6, 0.5, 0.4, 0.3, 0.2, 0.1,
        ]);
        e.patch[0] = Element {
            enabled: true,
            method: Method::Reson,
            gain: 1.0,
            delay_ms: 0.0,
            dur_ms: 500.0,
            attack_ms: 0.0,
            params: p,
            norm: 0.0,
            shape: Shape::OFF,
            pan: 0.0,
            width: 0.0,
            fx: 0,
        };
    }

    #[test]
    fn harder_beaters_excite_brighter_resonances() {
        let mut b = std::vec::Vec::new();
        for kind in [
            BeaterKind::Felt,
            BeaterKind::Wood,
            BeaterKind::Plastic,
            BeaterKind::MetalBall,
        ] {
            let mut e = Engine::new_const();
            e.set_sample_rate(24000.0);
            e.master = 0.2;
            e.beater = Beater {
                kind,
                hardness: 0.5,
                layer: 0.0,
                tone: 0.0,
            };
            reson_patch(&mut e);
            e.trigger(1.0);
            let out = render(&mut e, 12000);
            assert!(out.iter().all(|v| v.is_finite()));
            b.push(brightness(&out));
        }
        assert!(
            b.windows(2).all(|w| w[0] < w[1]),
            "felt < wood < plastic < metal ball: {b:?}"
        );
    }

    #[test]
    fn hardness_and_velocity_brighten_the_hit() {
        let run = |h: f64, vel: f64| {
            let mut e = Engine::new_const();
            e.set_sample_rate(24000.0);
            e.master = 0.2;
            e.beater = Beater {
                kind: BeaterKind::Felt,
                hardness: h,
                layer: 0.0,
                tone: 0.0,
            };
            reson_patch(&mut e);
            e.trigger(vel);
            brightness(&render(&mut e, 12000))
        };
        assert!(run(0.9, 1.0) > run(0.1, 1.0));
        assert!(run(0.5, 1.0) > run(0.5, 0.2));
    }

    #[test]
    fn tone_filter_dulls_every_method_and_brush_is_audible() {
        let run = |kind: BeaterKind, tone: f64, layer: f64| {
            let mut e = Engine::new_const();
            e.set_sample_rate(24000.0);
            e.beater = Beater {
                kind,
                hardness: 0.5,
                layer,
                tone,
            };
            kick(&mut e);
            e.trigger(1.0);
            render(&mut e, 12000)
        };
        let dry = run(BeaterKind::None, 0.0, 0.0);
        let felt = run(BeaterKind::Felt, 1.0, 0.0);
        assert!(
            brightness(&felt) < brightness(&dry),
            "felt must dull the kick's click"
        );
        let brush = run(BeaterKind::Brush, 1.0, 1.0);
        let swish: f64 = brush[..2400]
            .iter()
            .zip(&felt[..2400])
            .map(|(a, b)| ((a - b) as f64).powi(2))
            .sum();
        assert!(
            swish > 1e-3,
            "brush layer should add audible noise: {swish}"
        );
        assert!(brush.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn reverb_tail_outlives_the_voices_and_mix_zero_is_dry() {
        let run = |mix: f64, kind: ReverbKind| {
            let mut e = Engine::new_const();
            e.set_sample_rate(24000.0);
            e.reverb = ReverbSettings {
                kind,
                time: 4.0,
                mix,
                damp: 0.4,
            };
            kick(&mut e);
            e.trigger(1.0);
            let out = render(&mut e, 24000 * 3);
            (out, e.active_voices())
        };
        let (dry, _) = run(0.0, ReverbKind::Hall);
        let (off, _) = run(0.5, ReverbKind::Off);
        assert_eq!(dry, off, "mix 0 and reverb off must both be the dry signal");
        let (wet, active) = run(0.5, ReverbKind::Hall);
        assert_eq!(active, 0, "voices have ended");
        let tail = |x: &[f32]| {
            x[24000 * 2..]
                .iter()
                .map(|v| (*v as f64).powi(2))
                .sum::<f64>()
        };
        assert!(tail(&dry) < 1e-12, "kick is over after 2 s");
        assert!(
            tail(&wet) > 1e-6,
            "the hall must still ring after the kick has ended"
        );
        assert!(wet.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
    }

    #[test]
    fn granular_is_silent_at_zero_and_smears_past_the_hit() {
        let mut dry = Engine::new_const();
        kick(&mut dry);
        let mut off = Engine::new_const();
        kick(&mut off);
        off.grain = GrainSettings {
            spray_ms: 900.0,
            density: 90.0,
            ..GrainSettings::OFF
        };
        let mut wet = Engine::new_const();
        kick(&mut wet);
        wet.grain = GrainSettings {
            amount: 0.8,
            ..off.grain
        };
        for e in [&mut dry, &mut off, &mut wet] {
            e.trigger(1.0);
        }
        let (a, b, c) = (
            render(&mut dry, 48000),
            render(&mut off, 48000),
            render(&mut wet, 48000),
        );
        assert_eq!(a, b);
        let tail = |x: &[f32]| x[24000..].iter().map(|v| (v * v) as f64).sum::<f64>();
        assert!(tail(&c) > 10.0 * tail(&a) + 1e-3);
    }

    #[test]
    fn granular_does_not_depend_on_the_block_size_and_reset_repeats_it() {
        let mut e = Engine::new_const();
        kick(&mut e);
        e.grain = GrainSettings {
            amount: 1.0,
            reverse: 0.5,
            octave: 0.5,
            jitter_ct: 100.0,
            size_ms: 500.0,
            spray_ms: 1500.0,
            density: 100.0,
            freeze: false,
        };
        e.trigger(1.0);
        let whole = render(&mut e, 96000);
        e.reset();
        e.trigger(1.0);
        let mut parts = std::vec::Vec::new();
        for _ in 0..960 {
            parts.extend(render(&mut e, 100));
        }
        assert_eq!(whole, parts);
        assert!(whole.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn freeze_holds_the_last_sound_until_released() {
        let mut e = Engine::new_const();
        kick(&mut e);
        e.grain.amount = 1.0;
        e.trigger(1.0);
        render(&mut e, 24000);
        e.grain.freeze = true;
        render(&mut e, 96000);
        let held = render(&mut e, 48000);
        assert!(
            held.iter().any(|v| v.abs() > 0.01),
            "frozen grains keep playing"
        );
        e.grain.freeze = false;
        render(&mut e, 96000);
        let after = render(&mut e, 4800);
        assert!(
            after.iter().all(|v| v.abs() < 1e-4),
            "released: silence again"
        );
    }

    fn math_kick(math: MathSettings, n: usize) -> std::vec::Vec<f32> {
        let mut e = Engine::new_const();
        kick(&mut e);
        e.math = math;
        e.trigger(1.0);
        render(&mut e, n)
    }

    #[test]
    fn sample_math_off_leaves_the_sound_alone() {
        let mut e = Engine::new_const();
        kick(&mut e);
        e.trigger(1.0);
        let dry = render(&mut e, 24000);
        assert_eq!(dry, math_kick(MathSettings::OFF, 24000));
    }

    #[test]
    fn every_quirk_and_operation_stays_bounded_and_dies_away() {
        use kd_dsp::samplefx::{OPS, QUIRKS};
        let dry = math_kick(MathSettings::OFF, 48000);
        for (q, name) in QUIRKS.iter().enumerate().skip(1) {
            for (amount, speed) in [(0.0, 0.0), (0.6, 0.45), (1.0, 1.0)] {
                let m = MathSettings {
                    quirk: q as u8,
                    amount,
                    speed,
                    ..MathSettings::OFF
                };
                let x = math_kick(m, 48000 * 8);
                let ok = x.iter().all(|v| v.is_finite() && v.abs() <= 1.0);
                assert!(ok, "{name} at {amount}");
                // a full-amount string or membrane rings on; nothing may sit there humming
                let tail = x[48000 * 7..].iter().fold(0.0f32, |a, v| a.max(v.abs()));
                assert!(tail < 0.02, "{name} at {amount}: tail {tail}");
                if (amount, speed) == (0.6, 0.45) {
                    assert!(x[..48000] != dry[..], "{name} does nothing");
                }
            }
        }
        for (op, name) in OPS.iter().enumerate().skip(1) {
            for src in 0..4 {
                let mut m = MathSettings::OFF;
                for s in m.stages.iter_mut() {
                    *s = kd_dsp::Stage {
                        op: op as u8,
                        src,
                        k: 4800,
                        amount: 1.0,
                    };
                }
                let x = math_kick(m, 48000);
                assert!(x.iter().all(|v| v.is_finite() && v.abs() <= 1.0), "{name}");
            }
        }
    }

    #[test]
    fn the_tuned_comb_gives_noise_a_pitch() {
        // white noise through the comb correlates with itself one period later
        let mut t = kd_dsp::Tuner::new_const();
        let set = TuneSettings {
            amount: 1.0,
            note: 45.0,
            ring: 0.6,
        };
        let mut seed = 1u64;
        let y: std::vec::Vec<f64> = (0..48000)
            .map(|_| {
                seed = (seed * 48271) % 2147483647;
                t.tick(&set, seed as f64 / 2147483647.0 - 0.5, 48000.0)
            })
            .collect();
        let at = |lag: usize| (lag..y.len()).map(|i| y[i] * y[i - lag]).sum::<f64>();
        assert!(at(436) > 0.2 * at(0), "ratio {}", at(436) / at(0));
        assert!(at(436) > 3.0 * at(300).abs());
        let off = TuneSettings::OFF;
        assert_eq!(t.tick(&off, 0.25, 48000.0), 0.25);
    }

    #[test]
    fn peak_meter_reports_pre_limiter_level_and_resets() {
        let mut e = Engine::new_const();
        e.set_sample_rate(24000.0);
        kick(&mut e);
        e.master = 0.5;
        e.trigger(1.0);
        render(&mut e, 4800);
        let quiet = e.take_peak();
        assert!(quiet > 0.1 && quiet < 1.0, "{quiet}");
        assert_eq!(e.take_peak(), 0.0, "reading the meter resets it");
        e.master = 8.0;
        e.trigger(1.0);
        render(&mut e, 4800);
        assert!(
            e.take_peak() > 1.0,
            "a hot patch must read above 1.0 (limiter saturating)"
        );
    }

    #[test]
    fn compressor_is_transparent_for_quiet_signals_and_tames_stacked_hits() {
        let run = |comp: bool, master: f64, n: usize| {
            let mut e = Engine::new_const();
            e.set_sample_rate(24000.0);
            kick(&mut e);
            e.comp = comp;
            e.master = master;
            for _ in 0..n {
                e.trigger(1.0);
            }
            let mut buf = vec![0.0f32; 4800];
            e.process(&mut buf);
            buf
        };
        // a single quiet hit is bit-identical with the compressor on or off
        assert_eq!(run(true, 0.2, 1), run(false, 0.2, 1));
        // many stacked voices: peak is lower with the compressor, finite, and never above 1
        let peak = |b: &[f32]| b.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let (on, off) = (run(true, 0.7, 8), run(false, 0.7, 8));
        assert!(on.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        assert!(peak(&on) < peak(&off), "{} vs {}", peak(&on), peak(&off));
    }

    fn stereo(e: &mut Engine, n: usize) -> (std::vec::Vec<f32>, std::vec::Vec<f32>) {
        let (mut l, mut r) = (std::vec![0.0f32; n], std::vec![0.0f32; n]);
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            e.process_stereo(a, b);
        }
        (l, r)
    }

    #[test]
    fn centred_stereo_equals_mono_and_pan_moves_the_image() {
        let mk = |pan: f64| {
            let mut e = Engine::new_const();
            e.set_sample_rate(24000.0);
            kick(&mut e);
            e.patch[0].pan = pan;
            e.trigger(1.0);
            e
        };
        let mono = render(&mut mk(0.0), 4800);
        let (l, r) = stereo(&mut mk(0.0), 4800);
        assert_eq!(l, mono, "centre pan, no reverb: stereo = mono");
        assert_eq!(r, mono);
        let (l, r) = stereo(&mut mk(-1.0), 4800);
        assert!(r.iter().all(|v| *v == 0.0), "hard left: right silent");
        assert_eq!(l, mono, "hard left keeps full level on the left");
        let (l, r) = stereo(&mut mk(0.5), 4800);
        let e = |x: &[f32]| x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>();
        assert!(e(&r) > e(&l) && e(&l) > 0.0);
    }

    #[test]
    fn width_widens_highs_and_keeps_lows_mono() {
        // a steady tone: f_end = f, ratio 1 (no sweep), no click
        let side_over_mid = |f: f64, width: f64, pan: f64| {
            let mut e = Engine::new_const();
            e.set_sample_rate(24000.0);
            kick(&mut e);
            e.patch[0].params[..8].copy_from_slice(&[f, 1.0, 400.0, 2.0, 0.0, 3000.0, 6.0, 0.0]);
            e.patch[0].dur_ms = 400.0;
            e.patch[0].width = width;
            e.patch[0].pan = pan;
            e.comp = false;
            e.trigger(1.0);
            let (l, r) = stereo(&mut e, 6000);
            let en = |x: &dyn Fn(usize) -> f64| (1000..6000).map(|i| x(i).powi(2)).sum::<f64>();
            let side = en(&|i| (l[i] - r[i]) as f64);
            let mid = en(&|i| (l[i] + r[i]) as f64);
            side / mid
        };
        assert!(
            side_over_mid(1500.0, 0.0, 0.0) < 1e-12,
            "width 0: centred = mono"
        );
        assert!(
            side_over_mid(1500.0, 1.0, 0.0) > 0.2,
            "a 1.5 kHz tone is widened"
        );
        assert!(
            side_over_mid(60.0, 1.0, 0.0) < 0.02,
            "a 60 Hz tone stays (almost) mono"
        );
        // the earlier side is the one the pan points to
        let lead = |pan: f64| {
            let mut e = Engine::new_const();
            e.set_sample_rate(24000.0);
            kick(&mut e);
            e.patch[0].width = 1.0;
            e.patch[0].pan = pan;
            e.trigger(1.0);
            let (l, r) = stereo(&mut e, 2400);
            let first = |x: &[f32]| x.iter().position(|v| v.abs() > 1e-3).unwrap_or(usize::MAX);
            (first(&l), first(&r))
        };
        let (l, r) = lead(0.0);
        assert!(l <= r, "centre: the right side lags");
        let (l, r) = lead(0.5);
        assert!(r <= l, "panned right: the left side lags");
    }

    #[test]
    fn stereo_reverb_is_wide_and_its_mid_matches_mono() {
        let mut e = Engine::new_const();
        e.set_sample_rate(24000.0);
        e.reverb = ReverbSettings {
            kind: ReverbKind::Hall,
            time: 2.0,
            mix: 0.3,
            damp: 0.4,
        };
        let mut rv = Reverb::new_const();
        rv.configure(e.reverb, 24000.0);
        let mut rv2 = Reverb::new_const();
        rv2.configure(e.reverb, 24000.0);
        let (mut diff, mut side) = (0.0f64, 0.0f64);
        for i in 0..6000 {
            let x = if i == 0 { 1.0 } else { 0.0 };
            let m = rv.tick(x);
            let (l, r) = rv2.tick_stereo(x);
            diff = diff.max((0.5 * (l + r) - m).abs());
            side += (l - r).abs();
        }
        assert!(diff < 1e-12, "{diff}");
        assert!(side > 0.1, "stereo tail must differ between channels");
    }

    #[test]
    fn choke_group_cuts_the_previous_voice_quickly() {
        let run = |choke: u8| {
            let mut e = Engine::new_const();
            e.set_sample_rate(24000.0);
            kick(&mut e);
            e.patch[0].dur_ms = 2000.0;
            e.patch[0].params[3] = 1.5; // long t60
            e.choke = choke;
            e.trigger(1.0);
            render(&mut e, 2400);
            e.patch[0].enabled = false; // second hit: silent patch, only its choke acts
            e.patch[1] = e.patch[0];
            e.trigger(1.0);
            render(&mut e, 1200); // 50 ms
            let tail = render(&mut e, 1200);
            tail.iter().fold(0.0f32, |m, v| m.max(v.abs()))
        };
        assert!(run(0) > 0.05, "no choke: the first hit rings on");
        assert!(run(3) < 1e-3, "same choke group: the first hit is cut");
    }

    #[test]
    fn quietest_steal_keeps_the_loud_voices() {
        let mut e = Engine::new_const();
        e.set_sample_rate(24000.0);
        kick(&mut e);
        e.patch[0].dur_ms = 3000.0;
        e.patch[0].params[3] = 1.8;
        e.steal = Steal::Quietest;
        // voice 0 is loud and oldest, the rest progressively quieter
        for k in 0..VOICES {
            e.trigger(if k == 0 { 1.0 } else { 0.05 });
        }
        render(&mut e, 256);
        let loud_started = e.voices[0].started;
        e.trigger(1.0);
        assert!(
            e.voices
                .iter()
                .any(|v| v.active && v.started == loud_started),
            "loud voice kept"
        );
        let mut o = Engine::new_const();
        o.set_sample_rate(24000.0);
        kick(&mut o);
        o.patch[0].dur_ms = 3000.0;
        for k in 0..VOICES {
            o.trigger(if k == 0 { 1.0 } else { 0.05 });
        }
        render(&mut o, 256);
        let first = o.voices[0].started;
        o.trigger(1.0);
        assert!(
            !o.voices.iter().any(|v| v.active && v.started == first),
            "oldest stolen"
        );
    }

    #[test]
    fn ducking_pulls_the_reverb_down_under_the_hit() {
        // wet = (reverb on) - (reverb off), at low master so tanh is close to linear
        let run = |duck: f64, kind: ReverbKind| {
            let mut e = Engine::new_const();
            e.set_sample_rate(24000.0);
            kick(&mut e);
            e.comp = false;
            e.master = 0.05;
            e.reverb = ReverbSettings {
                kind,
                time: 2.0,
                mix: 0.5,
                damp: 0.3,
            };
            e.duck = duck;
            e.trigger(1.0);
            render(&mut e, 4800)
        };
        let dry = run(0.0, ReverbKind::Off);
        let wet = |duck: f64| {
            let y = run(duck, ReverbKind::Plate);
            y.iter()
                .zip(&dry)
                .map(|(a, b)| ((a - b) as f64).powi(2))
                .sum::<f64>()
        };
        let (w0, w1) = (wet(0.0), wet(1.0));
        assert!(w1 < 0.5 * w0, "ducked wet {w1} vs {w0}");
    }

    #[test]
    fn shaper_changes_the_element_and_off_does_not() {
        let run = |shape: Shape| {
            let mut e = Engine::new_const();
            e.set_sample_rate(24000.0);
            kick(&mut e);
            e.patch[0].params[4] = 0.0; // no click: the source stays within ±1
            e.patch[0].shape = shape;
            e.trigger(1.0);
            render(&mut e, 2400)
        };
        let plain = run(Shape::OFF);
        let fold = run(Shape {
            kind: kd_dsp::ShapeKind::Fold,
            amount: 0.0,
        });
        assert_eq!(plain, fold, "fold at amount 0 is transparent");
        let crushed = run(Shape {
            kind: kd_dsp::ShapeKind::Crush,
            amount: 1.0,
        });
        assert_ne!(plain, crushed);
    }

    /// Two different drums, the second sent to `route`; quiet and uncompressed, so sums stay linear.
    fn two(route: u8, first: bool, second: bool, rack: FxSettings) -> std::vec::Vec<f32> {
        let mut e = Engine::new_const();
        e.master = 0.001;
        e.comp = false;
        e.beater.tone = 1.0;
        e.beater.kind = BeaterKind::Felt;
        e.beater.layer = 0.0;
        kick(&mut e);
        let mut high = e.patch[0];
        high.params[0] = 180.0;
        high.pan = 0.5;
        high.width = 0.4;
        high.fx = route;
        // silenced by gain, not switched off: each enabled element takes the next random seed
        high.gain = if second { 1.0 } else { 0.0 };
        e.patch[0].gain = if first { 1.0 } else { 0.0 };
        e.patch[1] = high;
        e.racks = [rack; FX_RACKS];
        e.trigger(0.9);
        let (mut l, mut r) = (vec![0.0f32; 24000], vec![0.0f32; 24000]);
        e.process_stereo(&mut l, &mut r);
        l.extend(r);
        l
    }

    fn worst(a: &[f32], b: &[f32]) -> f32 {
        a.iter()
            .zip(b)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn an_empty_rack_leaves_the_sound_as_it_was() {
        let plain = two(0, true, true, FxSettings::OFF);
        for route in 1..=FX_RACKS as u8 {
            assert!(worst(&plain, &two(route, true, true, FxSettings::OFF)) < 1e-7);
        }
    }

    #[test]
    fn a_rack_changes_only_the_elements_sent_to_it() {
        let mut fx = FxSettings::OFF;
        fx.reverb = ReverbSettings {
            kind: ReverbKind::Room,
            time: 0.8,
            mix: 0.6,
            damp: 0.3,
        };
        fx.math.stages[0] = kd_dsp::Stage {
            op: 8,
            src: 0,
            k: 1,
            amount: 0.7,
        };
        fx.tune = kd_dsp::TuneSettings {
            amount: 1.0,
            note: 45.0,
            ring: 0.5,
        };
        let both = two(1, true, true, fx);
        let apart: std::vec::Vec<f32> = two(1, true, false, fx)
            .iter()
            .zip(two(1, false, true, fx))
            .map(|(a, b)| a + b)
            .collect();
        assert!(worst(&both, &apart) < 1e-6, "{}", worst(&both, &apart));
        let dry = two(0, false, true, FxSettings::OFF);
        assert!(
            worst(&dry, &two(1, false, true, fx)) > 1e-5,
            "the rack is heard"
        );
        // an element that is not sent to a rack ignores it
        assert_eq!(dry, two(0, false, true, fx));
    }

    /// Element 0 is a kick, element 1 an LFO driving it through `routes`.
    fn lfo_kick(routes: &[Route]) -> Engine {
        let mut e = Engine::new_const();
        kick(&mut e);
        e.patch[1] = e.patch[0];
        e.patch[1].dur_ms = 400.0;
        e.lfo.mult[1] = 0.2; // 10 Hz at the end of its drop
        e.lfo.routes[..routes.len()].copy_from_slice(routes);
        e.lfo.n = routes.len();
        e
    }

    const PITCH: Route = Route {
        src: 1,
        dst: 0,
        param: 0,
        depth: 0.4,
        lo: 28.0,
        hi: 420.0,
        log: true,
        curve: 0,
    };

    fn hit(e: &mut Engine) -> std::vec::Vec<f32> {
        e.trigger(0.8);
        render(e, 19200)
    }

    #[test]
    fn an_lfo_element_is_not_heard_and_moves_the_sounding_note() {
        let mut plain = Engine::new_const();
        kick(&mut plain);
        let dry = hit(&mut plain);
        assert_eq!(dry, hit(&mut lfo_kick(&[])), "no rows: the LFO is silent");
        let zero = Route {
            depth: 0.0,
            ..PITCH
        };
        assert_eq!(dry, hit(&mut lfo_kick(&[zero])), "depth 0 changes nothing");
        let wet = hit(&mut lfo_kick(&[PITCH]));
        assert_ne!(dry, wet);
        assert!(
            dry[..32]
                .iter()
                .zip(&wet[..32])
                .all(|(a, b)| (a - b).abs() < 0.01),
            "the LFO starts from zero"
        );
        let gain = Route { param: -1, ..PITCH };
        assert_ne!(dry, hit(&mut lfo_kick(&[gain])));
    }

    #[test]
    fn a_faster_multiplier_gives_a_different_sound_and_block_size_does_not() {
        let mut slow = lfo_kick(&[PITCH]);
        let mut fast = lfo_kick(&[PITCH]);
        fast.lfo.mult[1] = 2.0;
        assert_ne!(hit(&mut slow), hit(&mut fast));
        let mut one = lfo_kick(&[PITCH]);
        one.trigger(0.8);
        let mut y = std::vec![0.0f32; 19200];
        one.process(&mut y);
        assert_eq!(y, hit(&mut lfo_kick(&[PITCH])));
    }

    #[test]
    fn a_row_from_an_element_that_is_off_does_nothing() {
        let mut e = lfo_kick(&[PITCH]);
        e.patch[1].enabled = false;
        let mut plain = Engine::new_const();
        kick(&mut plain);
        assert_eq!(hit(&mut plain), hit(&mut e));
    }
}
