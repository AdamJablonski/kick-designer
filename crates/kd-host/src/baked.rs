//! The *baked* bundle: what the lab sends to a native player (plugin or `kd-play`) so that the player
//! needs no copy of the lab's note logic (Aphex variation, ghost notes, mod knob, kit, pitch scaling,
//! p-locks). The lab resolves every sound the player may need into the packed patch layout
//! (`kd_engine::layout`) and sends them with the sequence and a note table; the player only plays.
//!
//! ```json
//! { "format": "kick-lab-baked", "version": 1, "master": 0.7,
//!   "seq": { "bpm": 124, "swing": 0.0, "chain": "AAB", "patterns": [ [ {"on":true,"vel":0.9,"prob":1,
//!            "ratchet":1,"nudge":0,"sound":3}, ... 16 steps ], ... ] },
//!   "notes": { "0": 0, "1": 4 }, "ghost": { "0": 7 },
//!   "sounds": [ [ ...PATCH_LEN numbers... ], ... ] }
//! ```
//! `notes` / `ghost` map a played note (semitones from the root key) to an index in `sounds`
//! (`ghost` is used while the sustain pedal is down). Bus settings (reverb, stealing, ducking) come
//! from the globals of `sounds[0]`.
use crate::expose::{SeqOverrides, PATTERNS as LAB_PATTERNS};
use crate::{BusSettings, Prepared};
use kd_dsp::Hit;
use kd_engine::layout::{self, GLOBALS, GLOBALS_V1, PATCH_LEN};

use kd_engine::MAX_ELEMENTS;
use serde::Deserialize;
use std::collections::HashMap;

pub const FORMAT: &str = "kick-lab-baked";
const STEPS: usize = 16;
/// Patterns in a bundle: the lab's four, plus copies the bake makes where a morph step plays differently in
/// different places of the chain (letters A-P).
const PATTERNS: usize = 16;

#[derive(Deserialize)]
struct StepJ {
    #[serde(default)]
    on: bool,
    #[serde(default = "d09")]
    vel: f64,
    #[serde(default = "d1")]
    prob: f64,
    #[serde(default = "d1")]
    ratchet: f64,
    #[serde(default)]
    nudge: f64,
    #[serde(default)]
    sound: usize,
    /// The note the step plays (so a host that changes it knows when the baked sound still fits).
    #[serde(default)]
    note: i32,
    /// Further sounds of a chord (the step plays `sound` and these together, or strums them with a ratchet).
    #[serde(default)]
    chord: Vec<usize>,
}
fn d09() -> f64 {
    0.9
}
fn d1() -> f64 {
    1.0
}
#[derive(Deserialize)]
struct SeqJ {
    #[serde(default = "d124")]
    bpm: f64,
    #[serde(default)]
    swing: f64,
    #[serde(default)]
    chain: String,
    #[serde(default)]
    patterns: Vec<Vec<StepJ>>,
    /// The lab pattern (0-3) each pattern was baked from (letters E-P are copies).
    #[serde(default)]
    origin: Vec<usize>,
}
fn d124() -> f64 {
    124.0
}
#[derive(Deserialize)]
struct BakedJ {
    format: String,
    #[serde(default)]
    version: u32,
    #[serde(default = "d07")]
    master: f64,
    seq: SeqJ,
    #[serde(default)]
    notes: HashMap<String, usize>,
    #[serde(default)]
    ghost: HashMap<String, usize>,
    sounds: Vec<Vec<f64>>,
}
fn d07() -> f64 {
    0.7
}

#[derive(Clone, Copy)]
struct Step {
    on: bool,
    vel: f64,
    prob: f64,
    ratchet: usize,
    nudge: f64,
    sound: usize,
    note: i32,
    /// Chord: further sounds (`extra_n` used); `sound` is the first note.
    extra: [usize; MAX_CHORD - 1],
    extra_n: usize,
}

/// Most notes in one step's chord.
pub const MAX_CHORD: usize = 8;

/// A parsed bundle: sounds are prepared (normalisation gains known) so the audio thread only copies.
pub struct Baked {
    pub bus: BusSettings,
    sounds: Vec<Prepared>,
    steps: [[Step; STEPS]; PATTERNS],
    chain: Vec<usize>,
    origin: [usize; PATTERNS],
    /// The first sound's packed numbers, which carry the engine-wide settings.
    bus_packed: Vec<f64>,
    swing: f64,
    /// Tempo the lab was set to (a host uses its own).
    pub bpm: f64,
    notes: HashMap<i32, usize>,
    ghost: HashMap<i32, usize>,
}

/// The engine-wide settings carried in a packed sound.
pub fn bus_from_packed(s: &[f64], master: f64) -> BusSettings {
    let (reverb, steal, duck) = layout::unpack_bus_globals(s);
    let (tune, math) = layout::unpack_fx(s);
    BusSettings {
        master: master.clamp(0.0, 2.0),
        reverb,
        steal,
        duck,
        grain: layout::unpack_grain(s),
        tune,
        math,
        racks: layout::unpack_racks(s),
    }
}

/// One packed sound (`kd_engine::layout`) as a ready-to-play `Prepared`; missing normalisation gains are
/// computed here, so call it off the audio thread.
pub fn prepared_from_packed(s: &[f64], sr: f64) -> Result<Prepared, String> {
    // bundles saved before the granular settings are shorter: they load with the effect off
    if s.len() > PATCH_LEN || s.len() < PATCH_LEN - GLOBALS + GLOBALS_V1 {
        return Err(format!("{} numbers, expected {PATCH_LEN}", s.len()));
    }
    let mut elements = layout::unpack_elements(s);
    for el in elements.iter_mut().filter(|e| e.enabled && e.norm <= 0.0) {
        el.norm = Hit::norm(el.method, &el.params, sr);
    }
    let (beater, choke) = layout::unpack_sound_globals(s);
    Ok(Prepared {
        elements,
        lfo: layout::unpack_lfo(s),
        beater,
        choke,
    })
}

impl Baked {
    pub fn parse(json: &str, sr: f64) -> Result<Baked, String> {
        let j: BakedJ = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if j.format != FORMAT {
            return Err(format!("not a {FORMAT} file"));
        }
        if j.version != 1 {
            return Err(format!("unsupported bundle version {}", j.version));
        }
        if j.sounds.is_empty() {
            return Err("no sounds".into());
        }
        let mut sounds = Vec::with_capacity(j.sounds.len());
        for (i, s) in j.sounds.iter().enumerate() {
            sounds.push(prepared_from_packed(s, sr).map_err(|e| format!("sound {i}: {e}"))?);
        }
        let bus = bus_from_packed(&j.sounds[0], j.master);
        let mut bus_packed = j.sounds[0].clone();
        bus_packed.resize(PATCH_LEN, 0.0);
        let mut origin = [0; PATTERNS];
        for (p, o) in origin.iter_mut().enumerate() {
            *o = j
                .seq
                .origin
                .get(p)
                .copied()
                .unwrap_or(p)
                .min(LAB_PATTERNS - 1);
        }
        let mut steps = [[Step {
            on: false,
            vel: 0.9,
            prob: 1.0,
            ratchet: 1,
            nudge: 0.0,
            sound: 0,
            note: 0,
            extra: [0; MAX_CHORD - 1],
            extra_n: 0,
        }; STEPS]; PATTERNS];
        for (p, pat) in j.seq.patterns.iter().take(PATTERNS).enumerate() {
            for (i, s) in pat.iter().take(STEPS).enumerate() {
                if s.sound >= sounds.len() {
                    return Err(format!("pattern {p} step {i}: sound {} missing", s.sound));
                }
                if let Some(&bad) = s.chord.iter().find(|&&c| c >= sounds.len()) {
                    return Err(format!("pattern {p} step {i}: chord sound {bad} missing"));
                }
                let mut extra = [0; MAX_CHORD - 1];
                let extra_n = s.chord.len().min(MAX_CHORD - 1);
                extra[..extra_n].copy_from_slice(&s.chord[..extra_n]);
                steps[p][i] = Step {
                    on: s.on,
                    vel: s.vel.clamp(0.0, 1.0),
                    prob: s.prob.clamp(0.0, 1.0),
                    ratchet: s.ratchet.round().clamp(1.0, 4.0) as usize,
                    nudge: s.nudge.clamp(-0.5, 0.5),
                    sound: s.sound,
                    note: s.note,
                    extra,
                    extra_n,
                };
            }
        }
        let chain: Vec<usize> = j
            .seq
            .chain
            .to_uppercase()
            .chars()
            .filter_map(|c| "ABCDEFGHIJKLMNOP".find(c))
            .collect();
        let n_sounds = sounds.len();
        let table = |m: &HashMap<String, usize>| -> Result<HashMap<i32, usize>, String> {
            m.iter()
                .map(|(k, &v)| {
                    let n = k.parse::<i32>().map_err(|_| format!("note key {k:?}"))?;
                    if v >= n_sounds {
                        return Err(format!("note {k}: sound {v} missing"));
                    }
                    Ok((n, v))
                })
                .collect()
        };
        Ok(Baked {
            bus,
            sounds,
            steps,
            chain: if chain.is_empty() { vec![0] } else { chain },
            origin,
            bus_packed,
            swing: j.seq.swing.clamp(0.0, 0.5),
            bpm: j.seq.bpm.clamp(20.0, 400.0),
            notes: table(&j.notes)?,
            ghost: table(&j.ghost)?,
        })
    }

    /// The sound for a played note (`ghost` = sustain pedal down: falls back to the plain note).
    pub fn note(&self, note: i32, ghost: bool) -> Option<&Prepared> {
        let find = |n: i32| {
            ghost
                .then(|| self.ghost.get(&n))
                .flatten()
                .or_else(|| self.notes.get(&n))
                .map(|&i| &self.sounds[i])
        };
        if let Some(s) = find(note) {
            return Some(s);
        }
        // a key outside the baked range (a drum rack's C1, say) plays the nearest baked octave of it
        let lo = self.notes.keys().min().copied()?;
        let hi = self.notes.keys().max().copied()?;
        let mut n = note;
        while n < lo {
            n += 12;
        }
        while n > hi {
            n -= 12;
        }
        find(n)
    }

    /// The packed numbers of the engine-wide settings (`PATCH_LEN` of them).
    pub fn bus_packed(&self) -> &[f64] {
        &self.bus_packed
    }

    /// Number of distinct sounds in the bundle.
    pub fn sound_count(&self) -> usize {
        self.sounds.len()
    }

    /// Bars in the chain.
    pub fn chain_bars(&self) -> usize {
        self.chain.len()
    }

    /// Every step hit that starts in `[b0, b1)` beats of the song position (4 beats per bar, 16 steps
    /// per bar; the chain repeats). Stateless and allocation-free: step probability is a hash of
    /// `(seed, bar, step)`, so scanning a window twice, or jumping the transport, is consistent.
    /// `f(beat, sound, velocity)`.
    pub fn hits_in(&self, b0: f64, b1: f64, seed: u64, f: impl FnMut(f64, &Prepared, f64)) {
        self.hits_with(&SeqOverrides::default(), b0, b1, seed, f)
    }

    /// [`hits_in`](Self::hits_in) with what a host has set over the lab's sequence.
    pub fn hits_with(
        &self,
        host: &SeqOverrides,
        b0: f64,
        b1: f64,
        seed: u64,
        mut f: impl FnMut(f64, &Prepared, f64),
    ) {
        if host.off {
            return;
        }
        if b1.partial_cmp(&b0) != Some(std::cmp::Ordering::Greater) || b0 < -1.0 {
            return;
        }
        // a nudged step can start up to half a step outside its own bar
        let first = ((b0 / 4.0).floor() as i64 - 1).max(0);
        let last = (b1 / 4.0).floor() as i64 + 1;
        for bar in first..=last {
            let pat = host
                .pattern
                .unwrap_or(self.chain[bar as usize % self.chain.len()]);
            for (i, baked) in self.steps[pat].iter().enumerate() {
                let o = &host.steps[self.origin[pat]][i];
                let mut st = *baked;
                st.on = o.on.unwrap_or(st.on);
                st.vel = o.vel.unwrap_or(st.vel);
                st.prob = o.prob.unwrap_or(st.prob);
                st.ratchet = o.ratchet.unwrap_or(st.ratchet);
                st.nudge = o.nudge.unwrap_or(st.nudge);
                // a new note plays that key's sound (no chord; the step's locks return with the next bake)
                let moved = o.note.filter(|&n| n != st.note);
                if moved.is_some() {
                    st.extra_n = 0;
                }
                if !st.on || unit(seed, bar as u64, i as u64) >= st.prob {
                    continue;
                }
                let step = 0.25;
                let swing = host.swing.unwrap_or(self.swing);
                let t0 = bar as f64 * 4.0
                    + (i as f64 + if i % 2 == 1 { swing } else { 0.0 } + st.nudge) * step;
                // a chord plays together (level shared) or, with a ratchet, one note per hit across the step
                let k = 1 + st.extra_n;
                let other = moved.and_then(|n| self.note(n, false));
                let note = |n: usize| {
                    other.unwrap_or_else(|| {
                        &self.sounds[if n == 0 { st.sound } else { st.extra[n - 1] }]
                    })
                };
                if k > 1 && st.ratchet == 1 {
                    let t = t0.max(0.0);
                    if t >= b0 && t < b1 {
                        for n in 0..k {
                            f(t, note(n), st.vel / (k as f64).sqrt());
                        }
                    }
                    continue;
                }
                for j in 0..st.ratchet {
                    let t = (t0 + j as f64 * step / st.ratchet as f64).max(0.0);
                    if t >= b0 && t < b1 {
                        let vel = if j == 0 { st.vel } else { st.vel * 0.75 };
                        f(t, note(j % k), vel);
                    }
                }
            }
        }
    }
}

/// A deterministic value in [0, 1) from three integers (splitmix64).
fn unit(seed: u64, a: u64, b: u64) -> f64 {
    let mut z = seed
        .wrapping_add(a.wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .wrapping_add(b.wrapping_mul(0xBF58_476D_1CE4_E5B9));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

#[allow(dead_code)]
const _: () = assert!(MAX_ELEMENTS == 10);

#[cfg(test)]
mod tests {
    use super::*;
    use kd_engine::layout::STRIDE;

    /// One osc element (method 0) as a packed sound.
    pub fn sound(gain: f64) -> Vec<f64> {
        let mut v = vec![0.0; PATCH_LEN];
        v[..5].copy_from_slice(&[1.0, 0.0, gain, 0.0, 200.0]);
        v[5..13].copy_from_slice(&[50.0, 4.0, 15.0, 0.4, 0.0, 3000.0, 6.0, 2.0]);
        v[6 + 32] = 0.0;
        let g = 10 * STRIDE;
        v[g + 4] = 0.0; // reverb off
        v[g + 10] = 0.0;
        v
    }

    fn bundle(steps: &str, extra: &str) -> String {
        let sounds = serde_json::to_string(&vec![sound(1.0), sound(0.5)]).unwrap();
        format!(
            r#"{{"format":"kick-lab-baked","version":1,"master":0.7,
            "seq":{{"bpm":120,"swing":0.0,"chain":"AB","patterns":[[{steps}],[{steps}]]{extra}}},
            "notes":{{"0":0,"3":1}},"ghost":{{"0":1}},"sounds":{sounds}}}"#
        )
    }
    #[test]
    fn a_sound_saved_before_the_granular_settings_still_loads() {
        let mut old = sound(1.0);
        old.truncate(PATCH_LEN - GLOBALS + GLOBALS_V1);
        assert!(prepared_from_packed(&old, 48000.0).is_ok());
        assert_eq!(layout::unpack_grain(&old).amount, 0.0);
    }

    #[test]
    fn notes_outside_the_baked_range_fold_by_octaves() {
        let b = Baked::parse(&bundle("", ""), 48000.0).unwrap();
        let near = b.note(3, false).unwrap() as *const _;
        assert!(std::ptr::eq(b.note(3 - 24, false).unwrap(), near)); // two octaves down plays the baked 3
        assert!(std::ptr::eq(b.note(3 + 12, false).unwrap(), near));
        assert!(b.note(5, false).is_none()); // no octave of 5 lies in 0..=3
    }

    fn four_floor() -> String {
        (0..16)
            .map(|i| format!(r#"{{"on":{},"sound":{}}}"#, i % 4 == 0, i / 8))
            .collect::<Vec<_>>()
            .join(",")
    }

    #[test]
    fn chords_play_together_or_strum_with_a_ratchet() {
        // sound 0 has gain 1, sound 1 gain 0.5 (see `sound`): a step with notes [0, 1]
        let together = r#"{"on":true,"sound":0,"chord":[1]}"#;
        let b = Baked::parse(&bundle(together, ""), 48000.0).unwrap();
        let mut h = vec![];
        b.hits_in(0.0, 0.25, 7, |t, s, v| h.push((t, s.elements[0].gain, v)));
        assert_eq!(h.len(), 2, "two notes");
        assert!(h[0].0 == 0.0 && h[1].0 == 0.0, "together");
        assert!(h[0].1 != h[1].1, "different sounds");
        assert!((h[0].2 - 0.9 / 2f64.sqrt()).abs() < 1e-9, "level shared");
        let strum = r#"{"on":true,"sound":0,"chord":[1],"ratchet":4}"#;
        let b = Baked::parse(&bundle(strum, ""), 48000.0).unwrap();
        let mut h = vec![];
        b.hits_in(0.0, 0.25, 7, |t, s, _| h.push((t, s.elements[0].gain)));
        assert_eq!(h.len(), 4, "one hit per ratchet");
        assert!(
            h[0].1 != h[1].1 && h[0].1 == h[2].1,
            "notes alternate across the step: {h:?}"
        );
        assert!(h.windows(2).all(|w| w[1].0 > w[0].0), "in succession");
        let bad = r#"{"on":true,"sound":0,"chord":[9]}"#;
        assert!(Baked::parse(&bundle(bad, ""), 48000.0).is_err());
    }

    #[test]
    fn parses_and_looks_up_notes() {
        let b = Baked::parse(&bundle(&four_floor(), ""), 48000.0).unwrap();
        assert!(b.note(0, false).is_some() && b.note(7, false).is_none());
        assert_eq!(
            b.note(0, true).unwrap().elements[0].gain,
            0.5,
            "ghost table"
        );
        assert_eq!(
            b.note(3, true).unwrap().elements[0].gain,
            0.5,
            "falls back to the plain note"
        );
        assert!(
            b.sounds[0].elements[0].norm > 0.0,
            "missing norms are computed on load"
        );
        assert!(Baked::parse("{}", 48000.0).is_err());
        assert!(Baked::parse(
            &bundle(&four_floor(), "").replace("\"sound\":1", "\"sound\":9"),
            48000.0
        )
        .is_err());
    }

    #[test]
    fn window_scans_are_consistent() {
        let b = Baked::parse(&bundle(&four_floor(), ""), 48000.0).unwrap();
        let collect = |w: &[(f64, f64)]| {
            let mut v = vec![];
            for &(a, c) in w {
                b.hits_in(a, c, 1, |t, s, vel| v.push((t, s.elements[0].gain, vel)));
            }
            v
        };
        let whole = collect(&[(0.0, 8.0)]);
        assert_eq!(whole.len(), 8, "two bars x four beats");
        assert_eq!(whole[0].0, 0.0);
        assert_eq!(whole[1].0, 1.0);
        // the same hits however the range is cut (blocks of any size)
        let cut = collect(&[(0.0, 0.3), (0.3, 1.0), (1.0, 4.7), (4.7, 8.0)]);
        assert_eq!(whole, cut);
        // the chain repeats after two bars
        assert_eq!(collect(&[(8.0, 16.0)]).len(), 8);
        // sounds per step: the second half of each pattern uses sound 1
        assert_eq!(
            whole.iter().map(|h| h.1).collect::<Vec<_>>(),
            vec![1.0, 1.0, 0.5, 0.5, 1.0, 1.0, 0.5, 0.5]
        );
    }

    #[test]
    fn swing_nudge_ratchet_probability() {
        let steps: Vec<String> = (0..16)
            .map(|i| match i {
                1 => r#"{"on":true}"#.into(),
                2 => r#"{"on":true,"ratchet":3}"#.into(),
                0 => r#"{"on":true,"nudge":-0.5}"#.into(),
                4 => r#"{"on":true,"prob":0.5}"#.into(),
                _ => r#"{"on":false}"#.into(),
            })
            .collect();
        let json = bundle(&steps.join(","), "").replace("\"swing\":0.0", "\"swing\":0.5");
        let b = Baked::parse(&json, 48000.0).unwrap();
        let mut hits = vec![];
        b.hits_in(0.0, 4.0, 7, |t, _, v| hits.push((t, v)));
        // step 1 is swung by half a 16th: (1 + 0.5) / 4
        assert!(hits.iter().any(|h| (h.0 - 0.375).abs() < 1e-12));
        // ratchet 3 on step 2: three hits 1/12 beat apart, the later ones softer
        let r: Vec<_> = hits.iter().filter(|h| h.0 >= 0.5 && h.0 < 0.75).collect();
        assert_eq!(r.len(), 3);
        assert!((r[1].0 - r[0].0 - 0.25 / 3.0).abs() < 1e-12 && r[1].1 < r[0].1);
        // step 0 nudged early clamps at 0 in the first bar, and plays slightly before the next bar line
        let mut later = vec![];
        b.hits_in(7.8, 8.0, 7, |t, _, _| later.push(t));
        assert_eq!(later.len(), 1, "{later:?}");
        // probability 0.5 is a fixed coin per (bar, step): over many bars roughly half play
        let n = (0..400u64).filter(|bar| unit(3, *bar, 4) < 0.5).count();
        assert!(n > 150 && n < 250, "{n}");
        let mut a = 0;
        b.hits_in(0.0, 80.0, 3, |t, _, _| {
            if (t % 4.0 - 1.0).abs() < 1e-9 {
                a += 1
            }
        });
        let mut c = 0;
        b.hits_in(0.0, 80.0, 3, |t, _, _| {
            if (t % 4.0 - 1.0).abs() < 1e-9 {
                c += 1
            }
        });
        assert_eq!(a, c, "deterministic");
    }
}
