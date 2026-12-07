//! Kick Lab as a VST3 instrument (CLAP is behind the `clap` feature, a later goal). The sound engine and the sequencer are the same Rust code the
//! lab's WASM module and `kd-play` use (kd-engine, kd-host); this crate only adapts them to a plugin API:
//! MIDI notes and the sustain pedal play the bundle's notes, the host transport drives the sequencer
//! (sample-accurate, any block size), and the bundle itself (what the lab's "Bake" produces) arrives
//! either through the editor (the lab UI in a web view, see docs/plan.md §F) or from a file.
use kd_host::baked::Baked;
use kd_host::player::{Player, Transport};
use nih_plug::prelude::*;
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex, RwLock};

/// MIDI note that plays the patch at its own pitch (the lab's semitone 0).
const ROOT_KEY: i32 = 60;

#[derive(Params)]
struct KickParams {
    /// Output trim on top of the lab's master level.
    #[id = "gain"]
    gain: FloatParam,
    /// The last bundle (JSON), saved with the project so a session reopens with its sound.
    #[persist = "bundle"]
    bundle: RwLock<String>,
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

pub struct KickLab {
    params: Arc<KickParams>,
    player: Option<Player>,
    sr: f64,
    /// A parsed bundle waiting to be taken by the audio thread (written by whoever receives a new one).
    incoming: Arc<Mutex<Option<Arc<Baked>>>>,
    /// Replaced bundles, parked here by the audio thread and dropped by the next `load_bundle` (so the
    /// audio thread never frees memory).
    retired: Arc<Mutex<Vec<Arc<Baked>>>>,
    sustain: bool,
}

impl Default for KickLab {
    fn default() -> Self {
        KickLab {
            params: Arc::new(KickParams::default()),
            player: None,
            sr: 48000.0,
            incoming: Arc::new(Mutex::new(None)),
            retired: Arc::new(Mutex::new(Vec::with_capacity(8))),
            sustain: false,
        }
    }
}

impl KickLab {
    /// Parse and queue a bundle (call off the audio thread: it computes normalisation gains).
    pub fn load_bundle(&self, json: &str) -> Result<(), String> {
        let b = Baked::parse(json, self.sr)?;
        self.retired.lock().unwrap().clear();
        *self.params.bundle.write().unwrap() = json.to_string();
        *self.incoming.lock().unwrap() = Some(Arc::new(b));
        Ok(())
    }
}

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
        self.player = Some(Player::new(self.sr));
        let saved = self.params.bundle.read().unwrap().clone();
        let json = if saved.is_empty() {
            bundle_file().and_then(|p| std::fs::read_to_string(p).ok())
        } else {
            Some(saved)
        };
        if let Some(j) = json {
            if let Err(e) = self.load_bundle(&j) {
                nih_error!("bundle: {e}");
            }
        }
        true
    }

    fn reset(&mut self) {
        // a new Player forgets sounding voices and scheduled hits (transport restart, sample rate change)
        if self.player.is_some() {
            self.player = Some(Player::new(self.sr));
            self.sustain = false;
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
        if let Ok(mut slot) = self.incoming.try_lock() {
            if let Some(b) = slot.take() {
                if let Some(old) = player.set_baked(b) {
                    if let Ok(mut r) = self.retired.try_lock() {
                        if r.len() < r.capacity() {
                            r.push(old); // dropped later, off the audio thread
                        } else {
                            std::mem::forget(old); // never free on this thread
                        }
                    } else {
                        std::mem::forget(old);
                    }
                }
            }
        }
        player.set_trim(self.params.gain.value() as f64);

        while let Some(ev) = ctx.next_event() {
            match ev {
                NoteEvent::NoteOn {
                    timing,
                    note,
                    velocity,
                    ..
                } => player.note(note as i32 - ROOT_KEY, velocity as f64, self.sustain, timing as usize),
                // the sustain pedal is Shift: ghost notes while it is down
                NoteEvent::MidiCC { cc: 64, value, .. } => self.sustain = value >= 0.5,
                _ => {}
            }
        }

        let tr = ctx.transport();
        let transport = tr.pos_beats().map(|beat| Transport {
            playing: tr.playing,
            tempo: tr.tempo.unwrap_or(120.0),
            beat,
        });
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
