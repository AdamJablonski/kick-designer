//! The MPC instrument through the same calls the plugin makes.
use kd_mpc::instrument::{Instrument, Transport, ROOT_KEY};
use kd_mpc::params::{format, ElField, Key, Kind, ModField, StepField};
use kd_mpc::state::{State, KEY_LO};

const SR: f64 = 44100.0;

fn ix(k: &Instrument, key: Key) -> usize {
    k.defs.iter().position(|d| d.key == key).expect("parameter")
}
fn set(k: &mut Instrument, key: Key, v: f64) {
    let i = ix(k, key);
    k.set(i, v);
}
fn get(k: &Instrument, key: Key) -> f64 {
    k.get(ix(k, key))
}
fn render(k: &mut Instrument, frames: usize, transport: Option<Transport>) -> Vec<f32> {
    let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
    let mut at = 0;
    while at < frames {
        let n = 128.min(frames - at);
        let t = transport.map(|t| Transport {
            beat: t.beat + at as f64 / SR * t.tempo / 60.0,
            ..t
        });
        k.process(&mut l[at..at + n], &mut r[at..at + n], t);
        at += n;
    }
    assert!(l.iter().chain(&r).all(|v| v.is_finite()));
    l
}
fn hit(k: &mut Instrument, note: i32) -> Vec<f32> {
    k.reset();
    k.midi(0x90, (ROOT_KEY + note) as u8, 110, 0);
    render(k, 8192, None)
}
fn peak(v: &[f32]) -> f32 {
    v.iter().fold(0.0, |a, x| a.max(x.abs()))
}

#[test]
fn every_preset_sounds() {
    let mut k = Instrument::new(SR);
    for i in 0..k.presets.list.len() {
        set(&mut k, Key::Preset, i as f64);
        let p = peak(&hit(&mut k, 0));
        assert!(p > 0.01, "{} is silent ({p})", k.presets.list[i].name);
    }
}

#[test]
fn kit_keys_play_their_own_sound() {
    let mut k = Instrument::new(SR);
    let plain = hit(&mut k, 3);
    set(&mut k, Key::KitKey, 3.0);
    set(&mut k, Key::Preset, 40.0);
    set(&mut k, Key::KitPreset, 1.0);
    set(&mut k, Key::Preset, 0.0);
    let kit = hit(&mut k, 3);
    assert_ne!(plain, kit);
    set(&mut k, Key::KitOn, 0.0);
    assert_eq!(plain.len(), hit(&mut k, 3).len());
    assert_ne!(kit, hit(&mut k, 3));
}

#[test]
fn sequencer_follows_the_transport_and_locks_change_a_step() {
    let mut k = Instrument::new(SR);
    set(&mut k, Key::ReverbKind, 0.0);
    let t = Some(Transport {
        playing: true,
        tempo: 120.0,
        beat: 0.0,
    });
    k.reset();
    assert_eq!(
        peak(&render(&mut k, 22050, t)),
        0.0,
        "off until switched on"
    );
    set(&mut k, Key::SeqOn, 1.0);
    k.reset();
    let plain = render(&mut k, 22050, t);
    assert!(peak(&plain) > 0.05);
    // a lock on step 1 changes that step only, and leaves the patch alone
    let level = get(&k, Key::Gain);
    set(&mut k, Key::PLock, 1.0);
    set(&mut k, Key::Gain, level * 0.25);
    assert!((get(&k, Key::Gain) - level * 0.25).abs() < 1e-9);
    set(&mut k, Key::PLock, 0.0);
    assert_eq!(get(&k, Key::Gain), level);
    k.reset();
    let locked = render(&mut k, 22050, t);
    assert!(peak(&locked[..4000]) < peak(&plain[..4000]));
}

#[test]
fn state_survives_save_and_load() {
    let mut k = Instrument::new(SR);
    set(&mut k, Key::Preset, 12.0);
    set(&mut k, Key::Element, 2.0);
    set(&mut k, Key::KitKey, 5.0);
    set(&mut k, Key::KitStore, 1.0);
    set(&mut k, Key::StepOn(2), 1.0);
    set(&mut k, Key::Step, 3.0);
    set(&mut k, Key::PLock, 1.0);
    set(&mut k, Key::Hardness, 0.9);
    set(&mut k, Key::RandMods, 1.0);
    set(&mut k, Key::ModKnob, 0.4);
    let json = k.state.to_json();
    let state = State::from_json(&k.shared.spec, &json).expect("loads");
    let mut other = Instrument::new(SR);
    other.state.copy_from(&state);
    for (i, d) in k.defs.iter().enumerate() {
        // a rolling die is only a picture, never part of a project
        if !matches!(d.key, Key::ModDie | Key::WheelDie) {
            assert!((k.get(i) - other.get(i)).abs() < 1e-9, "{}", d.id);
        }
    }
    assert_eq!(hit(&mut k, 5), hit(&mut other, 5));
}

#[test]
fn played_hits_are_captured_into_a_pattern() {
    let mut k = Instrument::new(SR);
    let t = Some(Transport {
        playing: false,
        tempo: 120.0,
        beat: 0.0,
    });
    set(&mut k, Key::Record, 1.0);
    // four on the floor at 120 BPM: a hit every half second
    for _ in 0..4 {
        k.midi(0x90, ROOT_KEY as u8, 120, 0);
        render(&mut k, 22050, t);
    }
    set(&mut k, Key::Capture, 1.0);
    let on: Vec<usize> = (0..16)
        .filter(|&i| get(&k, Key::StepOn(i as u8)) > 0.5)
        .collect();
    assert_eq!(on, [0, 4, 8, 12]);
}

#[test]
fn any_control_in_any_order_is_safe() {
    let mut k = Instrument::new(SR);
    let mut rng = kd_mpc::sound::Rng::new(3);
    for n in 0..6000 {
        let i = rng.below(k.defs.len());
        let d = &k.defs[i];
        let v = if d.kind == Kind::Bool {
            rng.below(2) as f64
        } else {
            d.min + rng.uniform() * (d.max - d.min)
        };
        k.set(i, v);
        if n % 40 == 0 {
            k.midi(0x90, 30 + rng.below(70) as u8, 100, rng.below(64));
            let t = Transport {
                playing: true,
                tempo: 140.0,
                beat: n as f64 / 100.0,
            };
            render(&mut k, 512, Some(t));
        }
    }
    let json = k.state.to_json();
    assert!(State::from_json(&k.shared.spec, &json).is_some());
}

#[test]
fn table_cells_and_lanes_edit_their_own_row() {
    let mut k = Instrument::new(SR);
    // a cell edits its element whatever is selected, and the selected element's controls agree
    set(&mut k, Key::El(2, ElField::Gain), 1.5);
    assert_eq!(get(&k, Key::El(0, ElField::Gain)), {
        set(&mut k, Key::Element, 1.0);
        get(&k, Key::Gain)
    });
    set(&mut k, Key::Element, 3.0);
    assert_eq!(get(&k, Key::Gain), 1.5);
    set(&mut k, Key::El(4, ElField::Pan), 0.5);
    assert_eq!(get(&k, Key::Element), 5.0);
    set(&mut k, Key::StepCell(2, StepField::Ratchet), 3.0);
    assert_eq!(get(&k, Key::LaneSel), 4.0);

    // the Q-Links turn the selected lane
    set(&mut k, Key::LaneSel, 1.0); // note
    set(&mut k, Key::Lane(4), 1.0);
    assert_eq!(get(&k, Key::StepCell(4, StepField::Note)), 36.0);
    set(&mut k, Key::LaneSel, 0.0); // on
    set(&mut k, Key::Lane(4), 1.0);
    assert_eq!(get(&k, Key::StepOn(4)), 1.0);
    assert_eq!(format(Key::Lane(4), 1.0, 0).as_deref(), Some("on"));
    assert_eq!(format(Key::Lane(4), 0.5, 1).as_deref(), Some("0"));

    set(&mut k, Key::ModCell(5, ModField::Depth), 0.4);
    assert_eq!(get(&k, Key::ModCell(5, ModField::Used)), 1.0);

    set(&mut k, Key::KitKey, 3.0);
    set(&mut k, Key::KitStore, 1.0);
    assert_eq!(get(&k, Key::KitUsed((3 - KEY_LO) as u8)), 1.0);
}

#[test]
fn back_returns_to_the_previous_seed_and_mods() {
    let mut k = Instrument::new(SR);
    let seed = get(&k, Key::AphexSeed);
    set(&mut k, Key::Reroll, 1.0);
    set(&mut k, Key::RerollBack, 1.0);
    assert_eq!(get(&k, Key::AphexSeed), seed);

    set(&mut k, Key::RandMods, 1.0);
    let depth = get(&k, Key::ModCell(0, ModField::Depth));
    set(&mut k, Key::ClearMods, 1.0);
    set(&mut k, Key::ModsBack, 1.0);
    assert_eq!(get(&k, Key::ModCell(0, ModField::Depth)), depth);

    let beater = get(&k, Key::BeaterKind);
    set(&mut k, Key::BeaterPrev, 1.0);
    set(&mut k, Key::BeaterNext, 1.0);
    assert_eq!(get(&k, Key::BeaterKind), beater);
}

#[test]
fn a_browser_preset_changes_the_sound_and_keeps_kit_and_patterns() {
    use kd_mpc::{kd_free, kd_load, kd_new, kd_save, kd_shared, kd_shared_free};
    let load = |shared, json: &str| unsafe { kd_load(shared, json.as_ptr(), json.len()) };

    let mut k = Instrument::new(SR);
    set(&mut k, Key::KitKey, 3.0);
    set(&mut k, Key::Preset, 40.0);
    set(&mut k, Key::KitPreset, 1.0);
    set(&mut k, Key::StepOn(2), 1.0);
    set(&mut k, Key::Preset, 0.0);
    let kit = hit(&mut k, 3);
    let shared = std::sync::Arc::as_ptr(&k.shared);
    let name = k.presets.list[7].name.clone();
    let json = serde_json::json!({ "preset": name }).to_string();

    assert_eq!(load(shared, &json), 1);
    assert_eq!(load(shared, r#"{"preset":"no such sound"}"#), 0);
    k.apply_staged();
    assert_eq!(get(&k, Key::Preset), 7.0);
    assert_eq!(get(&k, Key::StepOn(2)), 1.0);
    assert_eq!(peak(&hit(&mut k, 3)), peak(&kit));

    // the same through the C calls the plugin makes: the save after it holds the preset
    unsafe {
        let raw = kd_new(SR);
        let shared = kd_shared(raw);
        assert_eq!(load(shared, &json), 1);
        assert!(kd_save(shared, std::ptr::null_mut(), 0) > 0);
        kd_shared_free(shared);
        kd_free(raw);
    }
}

#[test]
fn an_organ_note_holds_while_the_key_is_down() {
    let mut k = Instrument::new(SR);
    let i = (0..k.presets.list.len())
        .find(|&i| {
            let el = &k.presets.list[i].sound.el;
            el.iter()
                .any(|e| e.enabled && e.method == kd_dsp::Method::Organ)
        })
        .expect("an organ preset");
    set(&mut k, Key::Preset, i as f64);
    k.reset();
    k.midi(0x90, ROOT_KEY as u8, 110, 0);
    render(&mut k, 88200, None);
    let held = peak(&render(&mut k, 4096, None));
    k.midi(0x80, ROOT_KEY as u8, 0, 0);
    render(&mut k, 22050, None);
    let released = peak(&render(&mut k, 4096, None));
    assert!(held > 0.01 && released < held / 10.0, "{held} {released}");
}

#[test]
fn a_tine_stops_on_key_up_unless_the_pedal_holds_it() {
    let mut k = Instrument::new(SR);
    let i = (0..k.presets.list.len())
        .find(|&i| {
            k.presets.list[i]
                .sound
                .el
                .iter()
                .any(|e| e.enabled && e.method == kd_dsp::Method::Tine && e.params[18] > 0.0)
        })
        .expect("a damped preset");
    set(&mut k, Key::Preset, i as f64);
    let tail = |k: &mut Instrument, pedal: bool| {
        k.reset();
        k.midi(0xb0, 64, if pedal { 127 } else { 0 }, 0);
        k.midi(0x90, ROOT_KEY as u8, 110, 0);
        render(k, 4096, None);
        k.midi(0x80, ROOT_KEY as u8, 0, 0);
        render(k, 22050, None);
        peak(&render(k, 4096, None))
    };
    let released = tail(&mut k, false);
    let held = tail(&mut k, true);
    assert!(held > released * 10.0, "held {held}, released {released}");
    // letting the pedal go damps it
    k.midi(0xb0, 64, 0, 0);
    render(&mut k, 22050, None);
    assert!(peak(&render(&mut k, 4096, None)) < held / 10.0);
}

#[test]
fn the_mod_knob_works_without_new_mods() {
    let mut k = Instrument::new(SR);
    let plain = hit(&mut k, 0);
    set(&mut k, Key::ModKnob, 1.0);
    let turned = hit(&mut k, 0);
    assert!(plain != turned, "the knob did nothing");
    // the table it made stays: turning back restores the sound, turning again repeats it
    set(&mut k, Key::ModKnob, 0.0);
    set(&mut k, Key::ModKnob, 1.0);
    assert!(hit(&mut k, 0) == turned);
}

#[test]
fn a_new_sound_has_mods_that_are_silent_until_the_knob_turns() {
    let mut k = Instrument::new(SR);
    set(&mut k, Key::Preset, 3.0);
    assert_eq!(get(&k, Key::ModKnob), 0.0);
    let stored = hit(&mut k, 0);
    set(&mut k, Key::ClearMods, 1.0);
    assert!(hit(&mut k, 0) == stored, "the table was heard at knob 0");
    // the dice: each press makes another variation at the same knob position
    set(&mut k, Key::ModKnob, 1.0);
    let first = hit(&mut k, 0);
    set(&mut k, Key::RandMods, 1.0);
    let second = hit(&mut k, 0);
    set(&mut k, Key::RandMods, 1.0);
    assert!(first != stored && second != first && hit(&mut k, 0) != second);
    // the next preset starts plain again
    set(&mut k, Key::Preset, 3.0);
    assert!(hit(&mut k, 0) == stored);
}

#[test]
fn the_beater_wheel_is_silent_at_zero_and_heard_when_turned() {
    let mut k = Instrument::new(SR);
    set(&mut k, Key::Preset, 0.0);
    let stored = hit(&mut k, 0);
    let kind = get(&k, Key::BeaterKind);
    set(&mut k, Key::WheelKnob, 1.0);
    assert!(hit(&mut k, 0) != stored, "the wheel did nothing");
    set(&mut k, Key::WheelKnob, 0.0);
    assert!(hit(&mut k, 0) == stored);
    assert_eq!(get(&k, Key::BeaterKind), kind, "the sound got a beater");
}

#[test]
fn the_dice_roll_and_the_beater_die_picks_a_beater() {
    let mut k = Instrument::new(SR);
    set(&mut k, Key::Preset, 0.0);
    assert_eq!(get(&k, Key::BeaterKind), 0.0);
    let stored = hit(&mut k, 0);
    set(&mut k, Key::RandWheel, 1.0);
    assert!(get(&k, Key::BeaterKind) >= 1.0);
    assert!(hit(&mut k, 0) != stored);
    set(&mut k, Key::RandMods, 1.0);
    let mut seen = Vec::new();
    for _ in 0..200 {
        let v = get(&k, Key::ModDie);
        if seen.last() != Some(&v) {
            seen.push(v);
        }
        render(&mut k, 128, None);
    }
    assert_eq!(seen, [1.0, 2.0, 3.0, 4.0, 5.0, 0.0]);
}

#[test]
fn method_and_shaper_step_one_at_a_time() {
    let mut k = Instrument::new(SR);
    set(&mut k, Key::Preset, 0.0);
    for (key, prev, next) in [
        (Key::Method, Key::MethodPrev, Key::MethodNext),
        (Key::ShapeKind, Key::ShapePrev, Key::ShapeNext),
    ] {
        let start = get(&k, key);
        set(&mut k, next, 1.0);
        assert_eq!(get(&k, key), start + 1.0);
        set(&mut k, prev, 1.0);
        set(&mut k, prev, 1.0);
        let last = k.defs[ix(&k, key)].max;
        assert_eq!(get(&k, key), if start == 0.0 { last } else { start - 1.0 });
    }
}

#[test]
fn chaos_needs_a_double_tap_stays_safe_and_can_be_undone() {
    let mut k = Instrument::new(SR);
    set(&mut k, Key::Preset, 0.0);
    let stored = hit(&mut k, 0);
    // one tap, then a second too late: nothing
    set(&mut k, Key::Chaos, 1.0);
    render(&mut k, 44100, None);
    set(&mut k, Key::Chaos, 1.0);
    assert!(hit(&mut k, 0) == stored);
    render(&mut k, 44100, None);
    for _ in 0..40 {
        set(&mut k, Key::Chaos, 1.0);
        set(&mut k, Key::Chaos, 1.0);
        let out = hit(&mut k, 0);
        assert!(out != stored);
        assert!(peak(&out) <= 1.0, "too loud: {}", peak(&out));
    }
    // back steps through the rolls to the sound from before
    for _ in 0..16 {
        set(&mut k, Key::ModsBack, 1.0);
    }
    set(&mut k, Key::Chaos, 1.0);
    set(&mut k, Key::Chaos, 1.0);
    set(&mut k, Key::ModsBack, 1.0);
    set(&mut k, Key::Preset, 0.0);
    assert!(hit(&mut k, 0) == stored);
}

#[test]
fn back_after_one_chaos_restores_the_sound() {
    let mut k = Instrument::new(SR);
    set(&mut k, Key::Preset, 5.0);
    let stored = hit(&mut k, 0);
    set(&mut k, Key::Chaos, 1.0);
    set(&mut k, Key::Chaos, 1.0);
    assert!(hit(&mut k, 0) != stored);
    set(&mut k, Key::ModsBack, 1.0);
    assert!(hit(&mut k, 0) == stored);
}

#[test]
fn a_tapped_list_cell_opens_the_list_and_choosing_closes_it() {
    let mut k = Instrument::new(SR);
    // method of element 3: list 1, element index 2
    set(&mut k, Key::Pick, (16 + 2) as f64);
    assert_eq!(get(&k, Key::Popup), 1.0);
    assert_eq!(get(&k, Key::Element), 3.0);
    assert_eq!(get(&k, Key::Pick), 0.0);
    set(&mut k, Key::Method, 4.0);
    assert_eq!(get(&k, Key::Popup), 0.0);
    assert_eq!(get(&k, Key::Method), 4.0);
    // a mod row's target: list 7, row 5
    set(&mut k, Key::Pick, (7 * 16 + 4) as f64);
    assert_eq!(get(&k, Key::Popup), 7.0);
    assert_eq!(get(&k, Key::ModRow), 5.0);
    set(&mut k, Key::Popup, 0.0);
    assert_eq!(get(&k, Key::Popup), 0.0);
}

#[test]
fn a_mod_target_is_named_by_the_method_of_its_element() {
    let mut k = Instrument::new(SR);
    set(&mut k, Key::ModCell(0, ModField::Element), 1.0);
    set(&mut k, Key::Method, 0.0);
    assert!(k.sync_mirror());
    let first = k.shared.spec.params(0)[0].name.clone();
    assert_eq!(k.shared.target_name(0, 0), "gain");
    assert_eq!(k.shared.target_name(0, 2), first);
    assert_eq!(k.shared.target_name(0, 26), "-");
    // the popup's cell for a slot the method does not have changes nothing
    set(&mut k, Key::Pick, (7 * 16) as f64);
    set(&mut k, Key::ModTarget, 2.0);
    set(&mut k, Key::ModTarget, 26.0);
    assert_eq!(get(&k, Key::ModCell(0, ModField::Target)), 2.0);
    set(&mut k, Key::Method, 1.0);
    assert!(k.sync_mirror());
    assert_eq!(get(&k, Key::RowMethod), 1.0);
    assert_eq!(k.shared.target_name(0, 2), k.shared.spec.params(1)[0].name);
}

#[test]
fn a_sound_saved_before_the_effects_globals_still_opens() {
    use kd_engine::layout::{GLOBALS_V1, STRIDE};
    let k = Instrument::new(SR);
    let packed = k.state.base.pack();
    let old = &packed[..kd_engine::MAX_ELEMENTS * STRIDE + GLOBALS_V1];
    let sound = kd_mpc::sound::Sound::unpack(&k.shared.spec, old).expect("old sound");
    assert_eq!(sound.pack(), packed);
}

#[test]
fn the_effects_reach_the_engine_and_are_saved_with_the_project() {
    let mut k = Instrument::new(SR);
    set(&mut k, Key::Grain(0), 0.5);
    set(&mut k, Key::Grain(1), 200.0);
    set(&mut k, Key::Freeze, 1.0);
    set(&mut k, Key::TuneNote, 60.0);
    set(&mut k, Key::Quirk, 3.0);
    set(&mut k, Key::Math(1, 2), 1.0);
    render(&mut k, 512, None);
    assert_eq!(k.engine.grain.amount, 0.5);
    assert_eq!(k.engine.tune.note, 60.0);
    assert_eq!(k.engine.math.quirk, 3);
    let saved = k.state.to_json();
    let back = State::from_json(&k.shared.spec, &saved).expect("state");
    assert_eq!(back.grain.size_ms, 200.0);
    assert!(back.grain.freeze);
    assert_eq!(back.math.stages[1].k, 4800);
    assert_eq!(format(Key::TuneNote, 60.0, 0).as_deref(), Some("C4"));
}

#[test]
fn the_sample_math_opens_on_a_double_tap_and_its_dice_can_be_undone() {
    let mut k = Instrument::new(SR);
    set(&mut k, Key::MathTap, 1.0);
    assert_eq!(get(&k, Key::MathOpen), 0.0);
    set(&mut k, Key::MathTap, 1.0);
    assert_eq!(get(&k, Key::MathOpen), 1.0);
    set(&mut k, Key::MathStart(5), 1.0);
    assert_eq!(get(&k, Key::Math(0, 1)), 1.0, "tuned comb reads the output");
    let before = get(&k, Key::Math(0, 3));
    set(&mut k, Key::MathDice, 1.0);
    assert_ne!(get(&k, Key::Math(0, 3)), before);
    set(&mut k, Key::MathUndo, 1.0);
    assert_eq!(get(&k, Key::Math(0, 3)), before);
    // the list of the third step's operation
    set(&mut k, Key::Pick, (19 * 16 + 2) as f64);
    set(&mut k, Key::MathOpSel, 11.0);
    assert_eq!(get(&k, Key::Popup), 0.0);
    assert_eq!(get(&k, Key::Math(2, 0)), 11.0);
}

#[test]
fn reverb_does_not_leak_between_presets_and_its_mix_switches_it_on() {
    let mut k = Instrument::new(44100.0);
    set(&mut k, Key::ReverbKind, 0.0);
    set(&mut k, Key::ReverbMix, 0.3);
    assert_eq!(get(&k, Key::ReverbKind), 2.0, "mix turns an off reverb on");
    set(&mut k, Key::ReverbKind, 1.0);
    set(&mut k, Key::ReverbMix, 0.5);
    assert_eq!(get(&k, Key::ReverbKind), 1.0, "a chosen type is kept");
    set(&mut k, Key::Preset, 0.0);
    assert!(
        get(&k, Key::ReverbMix) < 0.5,
        "the next preset brings its own reverb"
    );
}
