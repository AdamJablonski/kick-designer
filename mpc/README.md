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

### From a Mac, in one command

With the MPC's drive mounted on the Mac (as `/Volumes/NVMe`; set `DRIVE` for another name):

    bash mpc/deploy-to-live.sh

It downloads the newest build from main (release `mpc-latest`), replaces only the Kick Lab folder in
`VST2 Plugins`, and keeps the download and the replaced copy next to the script (in `backups/`). Give it a zip to
install that instead. Then eject the drive and restart the MPC.

## Screens and Q-Links

The screens are tables: values are read and edited in cells, and nothing is a drawn knob. The MPC
Live III has four Q-Link knobs that switch between four columns, A to D. Each screen colours its four
columns, numbers the cells 1 to 4, and the MPC frames the active column. Tapping a value switches the
knobs to its column.

Every value can also be changed on screen (or with the mouse in MPC desktop): drag a number up or
down, tap a list value (method, shaper, beater, ...) to pick it from a list, tap a switch to flip it. Editing a cell of a table points
the Q-Links at its row.

| Tab | Table | Columns A / B / C / D |
|---|---|---|
| PERFORM | the main controls, presets, elements on/off | Aphex / beater / variation / preset, master, reverb |
| PRESET | preset, master, what is edited | sound / editing |
| ELEMENTS | ten elements; tap a row to select it | gain to attack / shaper to width / on, method / row |
| PARAMS (two pages) | the selected element's method parameters | four cards of four |
| SOUND | beater, reverb, aphex, output | one card each |
| MOD | all 16 modulation rows | depth of rows 1-4 / 5-8 / 9-12 / 13-16 |
| KIT | one cell per key | key, preset, group, kit on |
| STEPS | 16 steps by lane; tap a lane name to turn it | one beat each |
| SEQ | chain and sequencer | chain 1-4 / 5-8 / sequencer |

For a parameter lock, pick the step in the p-locks row of STEPS, switch P-LOCK on and change values
on the other tabs.

SOUND has two more sub-pages for the effects on the whole sound: grains (with freeze) and the tuned
comb, and then a blank FX page. Double tap its **FX** title to show the sample math: four chained
steps (one Q-Link column each), the quirk, DICE, UNDO, ALL OFF and seven starting points. The lab's
formula, curve and memory tape are not drawn.

PERFORM is the first screen: Aphex, beater and variation each have a Q-Link column, with REROLL and
dice beside the mod knob and beater wheel, and BACK returns to the previous seed or mod table.
Every preset you load comes with a fresh random mod table and wheel table, with both knobs at zero,
so it sounds as stored until you turn them.

## Presets

The lab's presets are also in the MPC's preset browser, numbered and grouped as in the lab. Loading
one there changes the sound only; your kit, patterns and mod table stay. `mpc/browser_presets.py`
makes the files from `web/public/presets.json` at every build.

## Try it on a Mac first

The MPC 3 desktop software (3.10.2 or later) can load the plugin. Take the `kick-lab-mac` artifact of
the "MPC plugin" workflow (Apple silicon), unzip it into a folder `Kick Lab - VST - Kick Lab` inside
`Documents/MPC 3/VST2 Plugins/`, run
`xattr -dr com.apple.quarantine ~/Documents/"MPC 3/VST2 Plugins/Kick Lab - VST - Kick Lab"`, then in
MPC choose Tools > Rescan 'External' Plugins. It shows the same screens, smaller and side by side, with
no Q-Link columns.

Buttons are switches that run once and turn themselves off. The lab's sequencer follows the MPC's
transport and tempo. MIDI: note 60 plays the patch at its own pitch, the sustain pedal holds the electric piano and tine sounds (and plays ghost notes on the rest),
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
