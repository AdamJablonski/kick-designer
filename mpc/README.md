# Kick Lab for Akai MPC standalone

A native instrument plugin for the MPC Live III (and the other standalone MPCs), built with Akai's
[MPC Plugin SDK](https://github.com/inmusic-software/mpc-plugin-builder-sdk). The sound engine is the
same Rust code as the web lab (`crates/kd-engine`); the lab's note logic is ported in `crates/kd-mpc`.

## Install

1. MPC OS 3.10.1 or later. On the MPC: Preferences > Enhancements > turn on **Enable Enhancements** and
   **External Plugin Support**.
2. Unzip the build and copy `Kick Lab - VST - Kick Lab/` into a folder named `VST2 Plugins` at the top
   of a USB stick or SD card.
3. Add an instrument to a track and pick **External Plugins > Kick Lab**.

Third-party plugins can crash an MPC: save your project often.

## Pages and Q-Links

Each page is a 4 x 4 grid that matches the 16 Q-Link knobs.

| Page | Controls |
|---|---|
| PRESET | 174 lab presets, master, which element / kit key is edited, mod knob, beater wheel |
| ELEMENT | the selected element's method, level, timing, pan, width, shaper |
| PARAMS 1 / 2 | the method's own parameters (each value shows its name) |
| BEATER, REVERB | beater, choke, voice stealing, ducking, pitch scale, reverb |
| APHEX | per-note variation |
| MOD | mod table (16 rows) and beater wheel |
| KIT | one sound per key, preset to key, auto-kit |
| STEPS, STEP | 16 steps of the selected pattern; note, velocity, chance, ratchet, nudge, morph, ghost, chord, p-locks |
| SEQ | the lab's sequencer (off by default), chain, rhythm capture |

Buttons are switches that run once and turn themselves off. The lab's sequencer follows the MPC's
transport and tempo. MIDI: note 60 plays the patch at its own pitch, sustain pedal plays ghost notes,
CC 1 = mod knob, CC 2 = beater wheel, CC 7 = master.

## Not carried over from the web lab

WAV / AIFF export and drag to DAW (use MPC resampling), loading and saving patch / kit / table files
(everything is saved inside the MPC project instead), MIDI learn inside the plugin (use the MPC's),
the waveform, spectrogram and metric panels, and editing the mod wheel's beater list by hand.

## Build

Needs Rust (rustup) and Python 3.9+; Zig and the SDK are downloaded on first use.

    python3 mpc/build.py            # -> mpc/build/Kick Lab - VST - Kick Lab/

`cargo test -p kd-mpc` checks the port against the lab (`web/test/mpc_fixtures.mjs` regenerates the
reference values).
