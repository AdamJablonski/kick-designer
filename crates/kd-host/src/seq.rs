//! The lab's sequencer on the host: patterns A-D, chain, step probability, ratchets, nudge, swing and
//! parameter locks, with the same timing rules as `web/src/seq.ts` (and the same lock keys as
//! `web/src/notes.ts`), so a patch saved from the lab plays here as it does there.
use crate::{spec, BeaterJson, PatchFile, Prepared, Rig, SoundJson};
use serde::Deserialize;
use std::collections::BTreeMap;

pub const STEPS: usize = 16;
pub const PATTERN_NAMES: &str = "ABCD";

/// Per-step overrides, keyed `"<element>:<field>"` (`gain`, `delay_ms`, `dur_ms`, `attack_ms`, `pan`, `width`,
/// `enabled`, `shape.amount` or a parameter name), `"beater:<hardness|layer|tone>"` or `"choke"`.
/// Values are absolute.
pub type Locks = BTreeMap<String, f64>;

#[derive(Deserialize, Clone, Debug)]
pub struct StepJson {
    #[serde(default)]
    pub on: bool,
    #[serde(default)]
    pub note: i32,
    #[serde(default = "d_vel")]
    pub vel: f64,
    #[serde(default = "d_one")]
    pub prob: f64,
    #[serde(default = "d_ratchet")]
    pub ratchet: f64,
    #[serde(default)]
    pub nudge: f64,
    #[serde(default)]
    pub locks: Option<Locks>,
}
fn d_vel() -> f64 {
    0.9
}
fn d_one() -> f64 {
    1.0
}
fn d_ratchet() -> f64 {
    1.0
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct PatternJson {
    #[serde(default)]
    pub steps: Vec<StepJson>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct SeqJson {
    #[serde(default = "d_bpm")]
    pub bpm: f64,
    #[serde(default)]
    pub swing: f64,
    #[serde(default)]
    pub patterns: Vec<PatternJson>,
    /// The pattern being edited in the lab: what an empty chain plays.
    #[serde(default)]
    pub edit: usize,
    #[serde(default = "d_chain")]
    pub chain: String,
}
fn d_bpm() -> f64 {
    124.0
}
fn d_chain() -> String {
    "A".into()
}

impl SeqJson {
    pub fn step_dur(&self) -> f64 {
        60.0 / self.bpm.clamp(20.0, 400.0) / 4.0
    }
    pub fn bar_dur(&self) -> f64 {
        STEPS as f64 * self.step_dur()
    }
    /// Start of step `i` in the bar; swing delays every second 16th by `swing` x a 16th.
    pub fn step_start(&self, i: usize) -> f64 {
        self.step_dur()
            * (i as f64
                + if i % 2 == 1 {
                    self.swing.clamp(0.0, 0.5)
                } else {
                    0.0
                })
    }
    /// Pattern indices to play, from a chain like "AABC" (unknown letters ignored; empty = the edited
    /// pattern). Indices past the stored patterns are dropped.
    pub fn chain_of(&self) -> Vec<usize> {
        let c: Vec<usize> = self
            .chain
            .to_uppercase()
            .chars()
            .filter_map(|ch| PATTERN_NAMES.find(ch))
            .filter(|&i| i < self.patterns.len())
            .collect();
        if c.is_empty() && self.edit < self.patterns.len() {
            vec![self.edit]
        } else {
            c
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// Seconds from the bar start.
    pub t: f64,
    pub step: usize,
    pub note: i32,
    pub vel: f64,
    pub locks: Locks,
}

/// The hits of one step: none if off or the probability roll fails, several for a ratchet.
/// `rand` returns values in [0, 1).
pub fn step_hits(
    seq: &SeqJson,
    pattern: usize,
    i: usize,
    rand: &mut impl FnMut() -> f64,
) -> Vec<Hit> {
    let Some(st) = seq.patterns.get(pattern).and_then(|p| p.steps.get(i)) else {
        return vec![];
    };
    if !st.on || rand() >= st.prob {
        return vec![];
    }
    let sd = seq.step_dur();
    let n = st.ratchet.round().clamp(1.0, 4.0) as usize;
    let t0 = seq.step_start(i) + st.nudge.clamp(-0.5, 0.5) * sd;
    (0..n)
        .map(|j| Hit {
            t: (t0 + j as f64 * sd / n as f64).max(0.0),
            step: i,
            note: st.note,
            // softer rolls after the first hit
            vel: if j == 0 { st.vel } else { st.vel * 0.75 },
            locks: st.locks.clone().unwrap_or_default(),
        })
        .collect()
}

/// All hits of a pattern played as one bar.
pub fn bar_hits(seq: &SeqJson, pattern: usize, rand: &mut impl FnMut() -> f64) -> Vec<Hit> {
    (0..STEPS)
        .flat_map(|i| step_hits(seq, pattern, i, rand))
        .collect()
}

/// A small repeatable random stream (xorshift) for step probability.
pub struct Rand(u64);
impl Rand {
    pub fn new(seed: u64) -> Rand {
        Rand(seed.max(1))
    }
    pub fn uniform(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Apply step locks to a sound's settings (same keys and meaning as the lab's `applyLocks`).
/// Locks on things the sound lacks (an element past the patch, a parameter its method does not
/// have) are ignored.
pub fn apply_locks(sound: &mut SoundJson, locks: &Locks) {
    if locks.is_empty() {
        return;
    }
    let spec = spec();
    for (key, &v) in locks {
        if key == "choke" {
            sound.choke = v.round().clamp(0.0, 8.0) as u8;
            continue;
        }
        let Some((a, f)) = key.split_once(':') else {
            continue;
        };
        if a == "beater" {
            let b = sound.beater.get_or_insert(BeaterJson {
                kind: "none".into(),
                hardness: 0.5,
                layer: 0.25,
                tone: 1.0,
            });
            match f {
                "hardness" => b.hardness = v,
                "layer" => b.layer = v,
                "tone" => b.tone = v,
                _ => {}
            }
            continue;
        }
        let Some(e) = a.parse::<usize>().ok().and_then(|i| sound.patch.get_mut(i)) else {
            continue;
        };
        match f {
            "enabled" => e.enabled = v != 0.0,
            "gain" => e.gain = v,
            "delay_ms" => e.delay_ms = v,
            "dur_ms" => e.dur_ms = v,
            "attack_ms" => e.attack_ms = v,
            "pan" => e.pan = v,
            "width" => e.width = v,
            "shape.amount" => e.shape.amount = v,
            name => {
                let k = spec
                    .iter()
                    .find(|(m, _)| *m == e.method)
                    .and_then(|(_, ps)| ps.iter().position(|p| p.name == name));
                if let Some(slot) = k.and_then(|k| e.params.get_mut(k)) {
                    *slot = v;
                }
            }
        }
    }
}

/// A trigger at an absolute frame.
#[derive(Clone, Copy)]
pub struct Event {
    pub frame: u64,
    pub sound: Prepared,
    pub vel: f64,
}

/// Events of one bar of `pattern` starting at `bar_start` seconds (frames = round(seconds x sr)).
pub fn bar_events(
    rig: &mut Rig,
    seq: &SeqJson,
    pattern: usize,
    bar_start: f64,
    sr: f64,
    rand: &mut impl FnMut() -> f64,
) -> Result<Vec<Event>, String> {
    bar_hits(seq, pattern, rand)
        .into_iter()
        .map(|h| {
            Ok(Event {
                frame: ((bar_start + h.t) * sr).round().max(0.0) as u64,
                sound: rig.sound_locked(h.note, &h.locks)?,
                vel: h.vel,
            })
        })
        .collect()
}

/// Render the whole chain as a seamless loop (stereo): two passes, the second kept, so tails and
/// reverb wrap around. Returns the audio and the loop length in seconds.
pub fn render_loop(
    file: &PatchFile,
    sr: f64,
    seed: u64,
) -> Result<(Vec<f32>, Vec<f32>, f64), String> {
    let seq = file.seq.as_ref().ok_or("the patch file has no sequencer")?;
    let chain = seq.chain_of();
    if chain.is_empty() {
        return Err("the sequencer has no patterns".into());
    }
    let bar = seq.bar_dur();
    let len = chain.len() as f64 * bar;
    let mut rig = Rig::new(file.clone(), sr);
    let mut rand = Rand::new(seed);
    let mut events = Vec::new();
    for pass in 0..2 {
        for (k, &p) in chain.iter().enumerate() {
            let start = pass as f64 * len + k as f64 * bar;
            events.extend(bar_events(&mut rig, seq, p, start, sr, &mut || {
                rand.uniform()
            })?);
        }
    }
    events.sort_by_key(|e| e.frame);
    let total = (2.0 * len * sr).round() as usize;
    let mut eng = crate::new_engine(sr);
    file.bus().load(&mut eng);
    let (mut l, mut r) = (vec![0.0f32; total], vec![0.0f32; total]);
    let (mut i, mut next) = (0usize, 0usize);
    while i < total {
        while next < events.len() && events[next].frame as usize <= i {
            events[next].sound.load(&mut eng);
            eng.trigger(events[next].vel);
            next += 1;
        }
        let mut m = 512.min(total - i);
        if let Some(e) = events.get(next) {
            m = m.min((e.frame as usize).saturating_sub(i).max(1));
        }
        eng.process_stereo(&mut l[i..i + m], &mut r[i..i + m]);
        i += m;
    }
    let cut = (len * sr).round() as usize;
    Ok((l.split_off(cut), r.split_off(cut), len))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(on: &[usize]) -> String {
        let s: Vec<String> = (0..16)
            .map(|i| {
                format!(
                    r#"{{"on":{},"note":{}}}"#,
                    on.contains(&i),
                    if i == 8 { 12 } else { 0 }
                )
            })
            .collect();
        format!(r#"{{"steps":[{}]}}"#, s.join(","))
    }

    fn file(seq_extra: &str, on: &[usize]) -> PatchFile {
        PatchFile::parse(&format!(
            r#"{{"master":0.7,"reverb":{{"kind":"off"}},
            "patch":[{{"method":"osc","params":[50,4,15,0.4,0,3000,6,2],"dur_ms":200}}],
            "seq":{{"bpm":120,"chain":"AB","patterns":[{a},{a}]{seq_extra}}}}}"#,
            a = steps(on)
        ))
        .unwrap()
    }

    #[test]
    fn timing_matches_the_lab() {
        let f = file("", &[0, 4, 8, 12]);
        let s = f.seq.as_ref().unwrap();
        assert!((s.step_dur() - 0.125).abs() < 1e-12);
        assert!((s.bar_dur() - 2.0).abs() < 1e-12);
        assert_eq!(s.chain_of(), vec![0, 1]);
        let h = bar_hits(s, 0, &mut || 0.0);
        assert_eq!(h.len(), 4);
        assert!((h[1].t - 0.5).abs() < 1e-12 && h[2].note == 12);
        let sw = SeqJson {
            swing: 0.5,
            ..s.clone()
        };
        assert!((sw.step_start(1) - 0.125 * 1.5).abs() < 1e-12);
        assert_eq!(sw.step_start(2), 0.25);
    }

    #[test]
    fn probability_ratchet_and_nudge() {
        let mut s = file("", &[0]).seq.unwrap();
        let st = &mut s.patterns[0].steps[0];
        st.prob = 0.5;
        assert!(step_hits(&s, 0, 0, &mut || 0.6).is_empty());
        assert_eq!(step_hits(&s, 0, 0, &mut || 0.4).len(), 1);
        let st = &mut s.patterns[0].steps[0];
        st.prob = 1.0;
        st.ratchet = 3.0;
        st.nudge = -0.25;
        let h = step_hits(&s, 0, 0, &mut || 0.99);
        assert_eq!(h.len(), 3);
        assert_eq!(h[0].t, 0.0, "an early first hit is held at the bar start");
        assert!((h[1].t - (0.125 * (-0.25 + 1.0 / 3.0))).abs() < 1e-12);
        assert_eq!((h[0].vel, h[1].vel), (0.9, 0.9 * 0.75));
    }

    #[test]
    fn chain_falls_back_to_the_edited_pattern() {
        let mut s = file("", &[0]).seq.unwrap();
        s.chain = "xyz".into();
        s.edit = 1;
        assert_eq!(s.chain_of(), vec![1]);
        s.chain = "dca".into();
        assert_eq!(
            s.chain_of(),
            vec![0],
            "letters past the stored patterns are dropped"
        );
    }

    #[test]
    fn locks_change_the_sound_like_the_lab() {
        let f = file("", &[0]);
        let mut locks = Locks::new();
        locks.insert("0:gain".into(), 0.25);
        locks.insert("0:f_end".into(), 80.0); // a parameter of osc
        locks.insert("0:shape.amount".into(), 0.5);
        locks.insert("beater:hardness".into(), 0.9);
        locks.insert("choke".into(), 3.0);
        locks.insert("7:gain".into(), 1.0); // no such element: ignored
        locks.insert("0:nothing".into(), 1.0); // no such parameter: ignored
        let p = f.prepare_locked(0, &locks, 24000.0).unwrap();
        let plain = f.prepare(0, 24000.0).unwrap();
        assert_eq!(p.elements[0].gain, 0.25);
        assert_eq!(p.elements[0].params[0], 80.0);
        assert_eq!(p.elements[0].shape.amount, 0.5);
        assert_eq!(p.beater.hardness, 0.9);
        assert_eq!(p.choke, 3);
        assert_eq!(plain.elements[0].gain, 1.0);
        // locks apply before transposing: a lock on a pitch parameter still follows the note
        let up = f.prepare_locked(12, &locks, 24000.0).unwrap();
        assert_eq!(up.elements[0].params[0], 160.0);
    }

    #[test]
    fn events_land_on_exact_frames_and_the_loop_wraps() {
        let f = file("", &[0, 8]);
        let s = f.seq.as_ref().unwrap();
        let mut rig = Rig::new(f.clone(), 24000.0);
        let ev = bar_events(&mut rig, s, 0, 2.0, 24000.0, &mut || 0.0).unwrap();
        assert_eq!(
            ev.iter().map(|e| e.frame).collect::<Vec<_>>(),
            vec![48000, 48000 + 24000]
        );
        let (l, r, len) = render_loop(&f, 24000.0, 1).unwrap();
        assert_eq!(len, 4.0);
        assert_eq!((l.len(), r.len()), (96000, 96000));
        // hits at 0, 1 s, 2 s, 3 s of the kept pass
        for t in [0usize, 1, 2, 3] {
            let a = t * 24000;
            let e: f32 = l[a..a + 2400].iter().map(|v| v * v).sum();
            assert!(e > 1e-3, "hit at {t} s");
        }
        // no hit in between ("0.5 s" is the tail of the kick, which is shorter than 200 ms + decay)
        let quiet: f32 = l[24000 * 3 / 2 + 6000..24000 * 3 / 2 + 7200]
            .iter()
            .map(|v| v * v)
            .sum();
        assert!(quiet < 1e-3);
        let again = render_loop(&f, 24000.0, 1).unwrap();
        assert_eq!(l, again.0, "repeatable");
    }
}
