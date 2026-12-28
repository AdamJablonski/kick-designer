//! Kick Lab as a VST3 instrument (CLAP is behind the `clap` feature, a later goal). The sound engine and the sequencer are the same Rust code the
//! lab's WASM module and `kd-play` use (kd-engine, kd-host); this crate only adapts them to a plugin API:
//! MIDI notes and the sustain pedal play the bundle's notes, the host transport drives the sequencer
//! (sample-accurate, any block size), and the bundle itself (what the lab's "Bake" produces) arrives
//! either through the editor (the lab UI in a web view, see docs/plan.md §F) or from a file.
use host::HostParams;
use kd_host::baked::{prepared_from_packed, Baked};
use kd_host::Prepared;
use kd_engine::NO_NOTE;
use kd_host::player::{Player, Transport};
use nih_plug::prelude::*;
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Mutex, RwLock};

/// MIDI note that plays the patch at its own pitch (the lab's semitone 0).
const ROOT_KEY: i32 = 60;

#[derive(Params)]
pub struct KickParams {
    /// Output trim on top of the lab's master level.
    #[id = "gain"]
    gain: FloatParam,
    /// The last bundle (JSON), saved with the project so a session reopens with its sound.
    #[persist = "bundle"]
    bundle: RwLock<String>,
    /// The lab's full state (a patch file), so the editor reopens as it was left.
    #[persist = "lab"]
    lab: RwLock<String>,
    /// Effects, sequencer and note controls the DAW can automate and map.
    #[nested]
    host: HostParams,
}

impl Default for KickParams {
    fn default() -> Self {
        KickParams {
            gain: FloatParam::new(
                "Output",
                util::db_to_gain(0.0),
                FloatRange::Skewed {
                    min: util::db_to_gain(-30.0),
                    max: util::db_to_gain(12.0),
                    factor: FloatRange::gain_skew_factor(-30.0, 12.0),
                },
            )
            .with_smoother(SmoothingStyle::Logarithmic(30.0))
            .with_unit(" dB")
            .with_value_to_string(formatters::v2s_f32_gain_to_db(1))
            .with_string_to_value(formatters::s2v_f32_gain_to_db()),
            bundle: RwLock::new(String::new()),
            lab: RwLock::new(String::new()),
            host: HostParams::default(),
        }
    }
}

/// Where a bundle can be left for the plugin to pick up when it has no editor yet (or none was saved
/// with the project): `$KICK_LAB_BUNDLE`, else `~/.kick-lab/bundle.json`.
fn bundle_file() -> Option<std::path::PathBuf> {
    std::env::var_os("KICK_LAB_BUNDLE")
        .map(Into::into)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|h| std::path::PathBuf::from(h).join(".kick-lab/bundle.json"))
        })
}

/// A key from the editor, for the audio thread.
enum Audition {
    Play(Prepared, f64, i32),
    Release(i32),
}

/// State shared between the audio thread, the editor (GUI thread) and the host callbacks.
/// A new player. The engine is large (voices, reverb and Haas buffers): building it on the calling thread
/// overflowed the 512 KB stack of Live's audio IO thread (the host may call `initialize` / `reset` from
/// there), so it is built on a short-lived thread with a roomy stack.
fn make_player(sr: f64) -> Option<Player> {
    // never fall back to building it here: on the host's small stack that overflows (seen when Live quits)
    std::thread::Builder::new()
        .name("kick-lab-init".into())
        .stack_size(64 << 20)
        .spawn(move || Player::new(sr))
        .ok()
        .and_then(|h| h.join().ok())
}

pub struct Shared {
    sr: AtomicU32,
    /// A parsed bundle waiting to be taken by the audio thread.
    incoming: Mutex<Option<Arc<Baked>>>,
    /// Replaced bundles, parked by the audio thread and dropped by the next `load_bundle` (so the audio
    /// thread never frees memory).
    retired: Mutex<Vec<Arc<Baked>>>,
    /// Transport as last seen by the audio thread (for the editor's playhead).
    beat: AtomicU64,
    playing: AtomicBool,
    /// Auditions from the editor (prepared off the audio thread).
    play_tx: SyncSender<Audition>,
    /// Controller moves (CC number, value 0..1) from the host's MIDI, for the editor's CC map (the audio
    /// thread only ever `try_send`s: a full queue drops a move instead of blocking).
    cc_tx: SyncSender<(u8, f32)>,
    cc_rx: Mutex<Receiver<(u8, f32)>>,
}

impl Shared {
    fn sample_rate(&self) -> f64 {
        f32::from_bits(self.sr.load(Ordering::Relaxed)) as f64
    }

    /// Parse and queue a bundle (call off the audio thread: it computes normalisation gains) and keep it,
    /// with the lab's state, in the project.
    pub fn load_bundle(&self, params: &KickParams, json: &str, state: Option<&str>) -> Result<usize, String> {
        let b = Baked::parse(json, self.sample_rate())?;
        let n = b.sound_count();
        self.retired.lock().unwrap().clear();
        *params.bundle.write().unwrap() = json.to_string();
        if let Some(s) = state {
            *params.lab.write().unwrap() = s.to_string();
        }
        *self.incoming.lock().unwrap() = Some(Arc::new(b));
        Ok(n)
    }

    /// An audition: a packed sound played now (`note` = the held key, if any).
    pub fn audition(&self, packed: &[f64], vel: f64, note: Option<i32>) -> Result<(), String> {
        let p = prepared_from_packed(packed, self.sample_rate())?;
        let _ = self
            .play_tx
            .try_send(Audition::Play(p, vel.clamp(0.0, 1.0), note.unwrap_or(NO_NOTE)));
        Ok(())
    }

    /// The editor's key for `note` came up.
    pub fn release(&self, note: i32) {
        let _ = self.play_tx.try_send(Audition::Release(note));
    }
}

pub struct KickLab {
    params: Arc<KickParams>,
    shared: Arc<Shared>,
    play_rx: Receiver<Audition>,
    player: Option<Player>,
    sr: f64,
    /// The host parameters as last seen, to tell when the DAW moves one.
    seen: Vec<f64>,
}

impl Default for KickLab {
    fn default() -> Self {
        let (play_tx, play_rx) = sync_channel(64);
        let (cc_tx, cc_rx) = sync_channel(256);
        let params = Arc::new(KickParams::default());
        KickLab {
            seen: (0..params.host.len()).map(|i| params.host.value(i)).collect(),
            params,
            shared: Arc::new(Shared {
                sr: AtomicU32::new(48000f32.to_bits()),
                incoming: Mutex::new(None),
                retired: Mutex::new(Vec::with_capacity(8)),
                beat: AtomicU64::new(0),
                playing: AtomicBool::new(false),
                play_tx,
                cc_tx,
                cc_rx: Mutex::new(cc_rx),
            }),
            play_rx,
            player: None,
            sr: 48000.0,
        }
    }
}

#[cfg(feature = "editor")]
mod editor;
mod host;
#[cfg(feature = "editor")]
mod drag;

impl Plugin for KickLab {
    const NAME: &'static str = "Kick Lab";
    const VENDOR: &'static str = "Kick Lab";
    const URL: &'static str = "https://github.com/AdamJablonski/kick-designer";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: None,
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    }];
    const MIDI_INPUT: MidiConfig = MidiConfig::Basic;
    const SAMPLE_ACCURATE_AUTOMATION: bool = true;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn initialize(
        &mut self,
        _layout: &AudioIOLayout,
        config: &BufferConfig,
        _ctx: &mut impl InitContext<Self>,
    ) -> bool {
        self.sr = config.sample_rate as f64;
        self.shared.sr.store(config.sample_rate.to_bits(), Ordering::Relaxed);
        self.player = make_player(self.sr);
        if self.player.is_none() {
            nih_error!("could not start the engine thread");
            return false;
        }
        // the values restored with the project are where the DAW starts from, not moves
        for (i, seen) in self.seen.iter_mut().enumerate() {
            *seen = self.params.host.value(i);
        }
        let saved = self.params.bundle.read().unwrap().clone();
        let json = if saved.is_empty() {
            bundle_file().and_then(|p| std::fs::read_to_string(p).ok())
        } else {
            Some(saved)
        };
        if let Some(j) = json {
            let lab = self.params.lab.read().unwrap().clone();
            if let Err(e) = self.shared.load_bundle(&self.params, &j, (!lab.is_empty()).then_some(lab.as_str())) {
                nih_error!("bundle: {e}");
            }
        }
        true
    }

    #[cfg(feature = "editor")]
    fn editor(&mut self, _executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        editor::create(self.params.clone(), self.shared.clone())
    }

    fn reset(&mut self) {
        // forget sounding voices and scheduled hits (transport restart); nothing is built here, because
        // the host calls this from its audio thread (small stack) and Live also calls it while quitting
        if let Some(p) = self.player.as_mut() {
            p.reset();
        }
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        ctx: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let Some(player) = self.player.as_mut() else {
            return ProcessStatus::Normal;
        };
        if let Ok(mut slot) = self.shared.incoming.try_lock() {
            if let Some(b) = slot.take() {
                if let Some(old) = player.set_baked(b) {
                    match self.shared.retired.try_lock() {
                        Ok(mut r) if r.len() < r.capacity() => r.push(old), // dropped later, off this thread
                        _ => std::mem::forget(old),                          // never free here
                    }
                }
            }
        }
        while let Ok(a) = self.play_rx.try_recv() {
            match a {
                Audition::Play(sound, vel, note) => player.play(&sound, vel, note, 0),
                Audition::Release(note) => player.note_off(note, 0),
            }
        }
        player.set_trim(self.params.gain.value() as f64);
        for (i, seen) in self.seen.iter_mut().enumerate() {
            let v = self.params.host.value(i);
            if v != *seen {
                *seen = v;
                self.params.host.set_live(i);
            }
            if self.params.host.is_live(i) {
                player.set_control(i, v); // nothing happens unless it changed
            }
        }

        while let Some(ev) = ctx.next_event() {
            match ev {
                NoteEvent::NoteOn {
                    timing,
                    note,
                    velocity,
                    ..
                } => player.note(note as i32 - ROOT_KEY, velocity as f64, timing as usize),
                NoteEvent::NoteOff { timing, note, .. } => {
                    player.note_off(note as i32 - ROOT_KEY, timing as usize)
                }
                // the sustain pedal holds damped sounds; for one-shots it is Shift (ghost notes)
                NoteEvent::MidiCC {
                    timing,
                    cc: 64,
                    value,
                    ..
                } => player.set_pedal(value >= 0.5, timing as usize),
                // every other controller goes to the editor's CC map (mod knob, beater wheel, ...)
                NoteEvent::MidiCC { cc, value, .. } => {
                    // the mod wheel also switches the organ's rotary speaker (it moves nothing else there)
                    if cc == 1 {
                        player.set_rotary_fast(value >= 0.5);
                    }
                    let _ = self.shared.cc_tx.try_send((cc, value));
                }
                _ => {}
            }
        }

        let tr = ctx.transport();
        let transport = tr.pos_beats().map(|beat| Transport {
            playing: tr.playing,
            tempo: tr.tempo.unwrap_or(120.0),
            beat,
        });
        if let Some(t) = &transport {
            self.shared.beat.store(t.beat.to_bits(), Ordering::Relaxed);
            self.shared.playing.store(t.playing, Ordering::Relaxed);
        }
        let slices = buffer.as_slice();
        if let [l, r, ..] = slices {
            player.process(l, r, transport);
        }
        ProcessStatus::Normal
    }
}

#[cfg(feature = "clap")]
impl ClapPlugin for KickLab {
    const CLAP_ID: &'static str = "dev.kicklab.kick-lab";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("Kick and percussion synthesizer");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::Instrument,
        ClapFeature::Synthesizer,
        ClapFeature::Drum,
        ClapFeature::Stereo,
    ];
}

impl Vst3Plugin for KickLab {
    const VST3_CLASS_ID: [u8; 16] = *b"KickLabSynth0001";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] =
        &[Vst3SubCategory::Instrument, Vst3SubCategory::Synth, Vst3SubCategory::Drum];
}

#[cfg(feature = "clap")]
nih_export_clap!(KickLab);
nih_export_vst3!(KickLab);
