//! The realtime core shared by the native front ends (the VST3/CLAP plugin, `kd-render --baked`):
//! an engine plus a sorted list of triggers at absolute frames, a baked bundle and a transport-driven
//! sequencer. `process` does no allocation and takes no locks; everything it needs is prepared before.
use crate::baked::{bus_from_packed, Baked};
use crate::expose::Overrides;
use crate::{new_engine, Prepared};
use kd_engine::{Engine, NO_NOTE};
use std::sync::Arc;

/// Triggers that can wait at once (a bar of 16 steps x 4 ratchets plus played notes, with headroom).
const PENDING: usize = 512;

#[derive(Clone, Copy)]
struct Pending {
    frame: u64,
    /// `None` = the key of `note` came up.
    sound: Option<Prepared>,
    vel: f64,
    note: i32,
}

/// Host transport at the start of a block.
#[derive(Clone, Copy, Debug)]
pub struct Transport {
    pub playing: bool,
    pub tempo: f64,
    /// Song position in quarter notes at the first sample of the block.
    pub beat: f64,
}

pub struct Player {
    engine: Box<Engine>,
    sr: f64,
    pos: u64,
    pending: Vec<Pending>,
    /// Sustain pedal (CC 64) down.
    pedal: bool,
    /// Damped notes whose key came up while the pedal was down.
    sustained: Vec<i32>,
    baked: Option<Arc<Baked>>,
    /// What the host has set over the bundle (plugin parameters).
    host: Overrides,
    /// Room to merge them into the bundle's engine-wide settings without allocating.
    bus_scratch: Vec<f64>,
    /// Beat <-> frame mapping of the running sequencer: `origin` = (beat, frame, tempo) set when playback
    /// starts, jumps or changes tempo. Windows are computed from it, so consecutive blocks join exactly
    /// (no hit is played twice or skipped) whatever the block size or the host's rounding.
    origin: Option<(f64, u64, f64)>,
    base_master: f64,
    trim: f64,
    /// Seed for step probability (fixed per session so a looped section repeats).
    pub seed: u64,
}

impl Player {
    pub fn new(sr: f64) -> Player {
        Player {
            engine: new_engine(sr),
            sr,
            pos: 0,
            pending: Vec::with_capacity(PENDING),
            pedal: false,
            sustained: Vec::with_capacity(PENDING),
            baked: None,
            host: Overrides::default(),
            bus_scratch: vec![0.0; kd_engine::layout::PATCH_LEN],
            origin: None,
            base_master: 0.7,
            trim: 1.0,
            seed: 1,
        }
    }

    /// Use a new bundle (its bus settings are loaded into the engine). Returns the previous one so the
    /// caller can drop it off the audio thread.
    /// Forget sounding voices, the reverb tail and every scheduled hit (a transport restart), keeping the
    /// bundle and settings. Allocation-free and cheap, so a host may call it from its audio thread.
    pub fn reset(&mut self) {
        self.pending.clear();
        self.pedal = false;
        self.sustained.clear();
        self.origin = None;
        self.engine.reset();
    }

    pub fn set_baked(&mut self, b: Arc<Baked>) -> Option<Arc<Baked>> {
        let old = self.baked.replace(b);
        self.load_bus();
        old
    }

    /// Set host control `index` (see [`crate::expose::controls`]); it stays over later bundles.
    pub fn set_control(&mut self, index: usize, v: f64) {
        self.host.set(index, v);
    }

    /// The bundle's engine-wide settings with the host's on top.
    fn load_bus(&mut self) {
        self.host.take_bus_dirty();
        let Some(b) = self.baked.as_ref() else {
            return;
        };
        self.bus_scratch.copy_from_slice(b.bus_packed());
        self.host.patch_packed(&mut self.bus_scratch);
        let bus = bus_from_packed(&self.bus_scratch, self.host.master.unwrap_or(b.bus.master));
        bus.load(&mut self.engine);
        self.base_master = bus.master;
        self.engine.master = self.base_master * self.trim;
    }

    /// Output trim on top of the bundle's master level (a plugin parameter).
    pub fn set_trim(&mut self, g: f64) {
        self.trim = g;
        self.engine.master = self.base_master * g;
    }

    /// Play a note of the bundle `offset` frames into the next block. With the sustain pedal down a
    /// one-shot sound plays as a ghost note; a damped one plays normally and is held by the pedal.
    pub fn note(&mut self, note: i32, vel: f64, offset: usize) {
        let Some(mut s) = self
            .baked
            .as_ref()
            .and_then(|b| b.note(note, false))
            .copied()
        else {
            return;
        };
        if self.pedal && !s.damped() {
            if let Some(g) = self.baked.as_ref().and_then(|b| b.note(note, true)) {
                s = *g;
            }
        }
        self.sustained.retain(|&n| n != note);
        self.push(self.pos + offset as u64, Some(s), vel, note);
    }

    /// The key of `note` came up: damp it (if it has a damper), unless the pedal holds it.
    pub fn note_off(&mut self, note: i32, offset: usize) {
        if !self.pedal {
            self.push(self.pos + offset as u64, None, 0.0, note);
        } else if self.sustained.len() < self.sustained.capacity()
            && !self.sustained.contains(&note)
        {
            self.sustained.push(note);
        }
    }

    /// The sustain pedal moved.
    pub fn set_pedal(&mut self, down: bool, offset: usize) {
        self.pedal = down;
        if !down {
            while let Some(n) = self.sustained.pop() {
                self.push(self.pos + offset as u64, None, 0.0, n);
            }
        }
    }

    /// The mod wheel's rotor speed switch for organ sounds.
    pub fn set_rotary_fast(&mut self, fast: bool) {
        self.engine.set_rotary_fast(Some(fast));
    }

    /// Play a prepared sound `offset` frames into the next block (an audition from the editor); `note`
    /// is what a later `note_off` matches (`NO_NOTE` = none).
    pub fn play(&mut self, sound: &Prepared, vel: f64, note: i32, offset: usize) {
        self.push(self.pos + offset as u64, Some(*sound), vel, note);
    }

    fn push(&mut self, frame: u64, sound: Option<Prepared>, vel: f64, note: i32) {
        if self.pending.len() == self.pending.capacity() {
            return; // full: drop rather than allocate
        }
        // keep sorted (stable for equal frames); the list is short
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

    /// Forget scheduled triggers (e.g. the transport jumped); sounding voices ring out.
    pub fn clear_pending(&mut self) {
        self.pending.clear();
    }

    pub fn frames(&self) -> u64 {
        self.pos
    }

    /// Render a block, scheduling the sequencer from `transport` when it is playing.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], transport: Option<Transport>) {
        let n = l.len().min(r.len());
        if self.host.take_bus_dirty() {
            self.load_bus();
        }
        match (transport.filter(|t| t.playing), self.baked.clone()) {
            (Some(t), Some(b)) => {
                let per_frame = t.tempo / 60.0 / self.sr; // beats per frame
                let end = self.pos + n as u64;
                // keep the mapping while the host position follows it (within two frames) at the same tempo
                let keep = self.origin.filter(|&(ob, of, ot)| {
                    ot == t.tempo
                        && (ob + (self.pos - of) as f64 * per_frame - t.beat).abs()
                            <= 2.0 * per_frame
                });
                let (ob, of, _) = *self
                    .origin
                    .insert(keep.unwrap_or((t.beat, self.pos, t.tempo)));
                let (b0, b1) = (
                    ob + (self.pos - of) as f64 * per_frame,
                    ob + (end - of) as f64 * per_frame,
                );
                let (pos, seed) = (self.pos, self.seed);
                let host = self.host.seq;
                b.hits_with(&host, b0, b1, seed, |beat, s, vel| {
                    let frame = of + ((beat - ob) / per_frame).round().max(0.0) as u64;
                    self.push(frame.clamp(pos, end - 1), Some(*s), vel, NO_NOTE);
                });
            }
            _ => self.origin = None,
        }
        let mut done = 0;
        while done < n {
            while self.pending.first().is_some_and(|p| p.frame <= self.pos) {
                let p = self.pending.remove(0);
                match p.sound {
                    Some(sound) => {
                        sound.load(&mut self.engine);
                        self.engine.trigger_note(p.vel, p.note);
                    }
                    None => self.engine.release(p.note),
                }
            }
            let mut m = n - done;
            if let Some(p) = self.pending.first() {
                m = m.min((p.frame - self.pos) as usize);
            }
            self.engine
                .process_stereo(&mut l[done..done + m], &mut r[done..done + m]);
            done += m;
            self.pos += m as u64;
        }
    }
}

/// Offline render of `bars` bars of the bundle's sequence at `tempo` (plus `tail_s` seconds), in blocks
/// of `block` frames, exactly as a plugin host would drive it. Returns (left, right).
pub fn render_bars(
    baked: Arc<Baked>,
    sr: f64,
    tempo: f64,
    bars: usize,
    tail_s: f64,
    block: usize,
) -> (Vec<f32>, Vec<f32>) {
    let mut p = Player::new(sr);
    p.set_baked(baked);
    let total = (bars as f64 * 4.0 * 60.0 / tempo * sr).round() as usize + (tail_s * sr) as usize;
    let seq_frames = (bars as f64 * 4.0 * 60.0 / tempo * sr).round() as usize;
    let (mut l, mut r) = (vec![0.0f32; total], vec![0.0f32; total]);
    let mut i = 0;
    while i < total {
        let n = block.min(total - i);
        let t = Transport {
            playing: i < seq_frames,
            tempo,
            beat: i as f64 * tempo / 60.0 / sr,
        };
        p.process(&mut l[i..i + n], &mut r[i..i + n], Some(t));
        i += n;
    }
    (l, r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundle() -> Arc<Baked> {
        let mut s = vec![0.0f64; kd_engine::layout::PATCH_LEN];
        s[..5].copy_from_slice(&[1.0, 0.0, 1.0, 0.0, 150.0]);
        s[5..13].copy_from_slice(&[50.0, 4.0, 15.0, 0.4, 0.0, 3000.0, 6.0, 2.0]);
        let steps: Vec<String> = (0..16)
            .map(|i| format!(r#"{{"on":{},"ratchet":{}}}"#, i % 3 == 0, 1 + i % 3))
            .collect();
        let json = format!(
            r#"{{"format":"kick-lab-baked","version":1,"seq":{{"swing":0.2,"chain":"A","patterns":[[{}]]}},
            "notes":{{"0":0}},"sounds":[{}]}}"#,
            steps.join(","),
            serde_json::to_string(&s).unwrap()
        );
        Arc::new(Baked::parse(&json, 48000.0).unwrap())
    }

    #[test]
    fn output_does_not_depend_on_the_block_size() {
        let b = bundle();
        let (l1, r1) = render_bars(b.clone(), 48000.0, 128.0, 2, 0.5, 64);
        let (l2, _) = render_bars(b.clone(), 48000.0, 128.0, 2, 0.5, 481);
        let (l3, _) = render_bars(b.clone(), 48000.0, 128.0, 2, 0.5, 4096);
        // block sizes that put hits exactly on block edges, at an awkward tempo
        let base = render_bars(b.clone(), 44100.0, 127.3, 3, 0.2, 64).0;
        for blk in [100, 128, 512, 1000, 1024] {
            assert_eq!(
                base,
                render_bars(b.clone(), 44100.0, 127.3, 3, 0.2, blk).0,
                "block {blk}"
            );
        }
        assert!(l1.iter().any(|v| v.abs() > 0.1), "something plays");
        assert_eq!(l1, l2);
        assert_eq!(l1, l3);
        assert_eq!(l1, r1, "centred patch: mono");
    }

    #[test]
    fn played_notes_trigger_at_their_offset() {
        let mut p = Player::new(48000.0);
        p.set_baked(bundle());
        p.note(0, 1.0, 100);
        let (mut l, mut r) = (vec![0.0f32; 400], vec![0.0f32; 400]);
        p.process(&mut l, &mut r, None);
        assert!(l[..100].iter().all(|v| *v == 0.0) && l[100..].iter().any(|v| *v != 0.0));
        p.note(5, 1.0, 0); // not in the bundle: ignored
        assert_eq!(p.frames(), 400);
    }

    #[test]
    fn host_controls_go_over_the_bundle() {
        let all = crate::expose::controls();
        let at = |id: &str| all.iter().position(|c| c.id == id).unwrap();
        let t = Transport {
            playing: true,
            tempo: 120.0,
            beat: 0.0,
        };
        let play = |set: &[(&str, f64)]| {
            let mut p = Player::new(48000.0);
            p.set_baked(bundle());
            for &(id, v) in set {
                p.set_control(at(id), v);
            }
            let (mut l, mut r) = (vec![0.0f32; 24000], vec![0.0f32; 24000]);
            p.process(&mut l, &mut r, Some(t));
            l
        };
        let plain = play(&[]);
        assert!(plain.iter().any(|v| *v != 0.0));
        assert!(play(&[("seq_on", 0.0)]).iter().all(|v| *v == 0.0));
        assert!(
            play(&[("seq_pattern", 2.0)]).iter().all(|v| *v == 0.0),
            "B is empty"
        );
        assert_ne!(plain, play(&[("sA2_on", 1.0)]), "an added step");
        assert_ne!(plain, play(&[("master", 0.2)]));
        assert_ne!(plain, play(&[("rv_kind", 1.0), ("rv_mix", 0.5)]));
        assert_ne!(
            plain,
            play(&[("q_kind", 1.0), ("q_mix", 1.0), ("q_amount", 1.0)])
        );
        assert_eq!(
            plain,
            play(&[("knob", 1.0)]),
            "resolved by the editor, not here"
        );
    }

    #[test]
    fn reset_clears_hits_but_keeps_the_bundle() {
        let mut p = Player::new(48000.0);
        p.set_baked(bundle());
        p.note(0, 1.0, 100);
        p.reset();
        let (mut l, mut r) = (vec![0.0f32; 400], vec![0.0f32; 400]);
        p.process(&mut l, &mut r, None);
        assert!(
            l.iter().all(|v| *v == 0.0),
            "scheduled hit survived the reset"
        );
        p.note(0, 1.0, 0);
        p.process(&mut l, &mut r, None);
        assert!(
            l.iter().any(|v| *v != 0.0),
            "the bundle was lost by the reset"
        );
    }

    #[test]
    fn key_release_and_pedal_on_a_tine() {
        let mut s = vec![0.0f64; kd_engine::layout::PATCH_LEN];
        s[..5].copy_from_slice(&[1.0, 11.0, 1.0, 0.0, 8000.0]);
        s[5..24].copy_from_slice(&[
            220.0, 1.0, 10.0, 8.0, 0.6, 0.3, 0.1, 6.0, 0.2, 0.0, 0.3, 0.0, 0.5, 0.0, 3.0, 1.0, 4.0,
            0.0, 60.0,
        ]);
        let tine = crate::baked::prepared_from_packed(&s, 48000.0).unwrap();
        assert!(tine.damped());
        let level = |p: &mut Player| {
            let (mut l, mut r) = (vec![0.0f32; 9600], vec![0.0f32; 9600]);
            p.process(&mut l, &mut r, None);
            l[4800..].iter().fold(0.0f32, |m, v| m.max(v.abs()))
        };
        let mut p = Player::new(48000.0);
        p.play(&tine, 0.8, 4, 0);
        assert!(level(&mut p) > 0.05, "held key rings");
        p.note_off(4, 0);
        assert!(level(&mut p) < 0.001, "released key is damped");
        p.play(&tine, 0.8, 4, 0);
        p.set_pedal(true, 0);
        p.note_off(4, 0);
        assert!(level(&mut p) > 0.05, "pedal holds it");
        p.set_pedal(false, 0);
        assert!(level(&mut p) < 0.001, "pedal up damps it");
    }
}
