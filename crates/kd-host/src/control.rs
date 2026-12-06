//! Control input for the live host: MIDI bytes and OSC messages both become [`Ctl`] commands, so
//! the mapping is in one place and testable without devices.
//!
//! | Input | Command |
//! |-------|---------|
//! | MIDI note-on (velocity > 0), any channel | `Note { note: key - 60, vel: velocity / 127 }` |
//! | MIDI CC 7 (volume) | `Master(value / 127)` |
//! | OSC `/kd/note <note> [vel]` | `Note` (note in semitones, 0 = the patch; vel 0..1, default 0.9) |
//! | OSC `/kd/master <0..2>` | `Master` |
//! | OSC `/kd/reload` | `Reload` (re-read the patch file) |
//! | MIDI Start / Continue, OSC `/kd/play` | `Play` (sequencer from the first bar) |
//! | MIDI Stop, OSC `/kd/stop` | `Stop` |
//! | OSC `/kd/bpm <40..300>` | `Bpm` (from the next bar) |
use crate::osc::Message;

/// MIDI note that plays the patch at its own pitch (semitone 0), as in the lab.
pub const MIDI_ROOT: i32 = 60;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ctl {
    Note { note: i32, vel: f64 },
    Master(f64),
    Reload,
    Play,
    Stop,
    Bpm(f64),
}

pub fn from_midi(bytes: &[u8]) -> Option<Ctl> {
    let (&st, rest) = bytes.split_first()?;
    match st {
        0xfa | 0xfb => return Some(Ctl::Play),
        0xfc => return Some(Ctl::Stop),
        _ => {}
    }
    match (st & 0xf0, rest) {
        (0x90, [k, v, ..]) if *v > 0 => Some(Ctl::Note {
            note: *k as i32 - MIDI_ROOT,
            vel: *v as f64 / 127.0,
        }),
        (0xb0, [7, v, ..]) => Some(Ctl::Master(*v as f64 / 127.0)),
        _ => None,
    }
}

pub fn from_osc(m: &Message) -> Option<Ctl> {
    let num = |i: usize| m.args.get(i).and_then(|a| a.num());
    match m.addr.as_str() {
        "/kd/note" => Some(Ctl::Note {
            note: num(0)?.round() as i32,
            vel: num(1).unwrap_or(0.9).clamp(0.0, 1.0),
        }),
        "/kd/master" => Some(Ctl::Master(num(0)?.clamp(0.0, 2.0))),
        "/kd/reload" => Some(Ctl::Reload),
        "/kd/play" => Some(Ctl::Play),
        "/kd/stop" => Some(Ctl::Stop),
        "/kd/bpm" => Some(Ctl::Bpm(num(0)?.clamp(40.0, 300.0))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::osc::{decode, encode, Arg};

    #[test]
    fn midi() {
        assert_eq!(
            from_midi(&[0x93, 64, 127]),
            Some(Ctl::Note { note: 4, vel: 1.0 })
        );
        assert_eq!(from_midi(&[0x90, 64, 0]), None, "note-on 0 = note-off");
        assert_eq!(from_midi(&[0x80, 64, 10]), None);
        assert_eq!(from_midi(&[0xb0, 7, 127]), Some(Ctl::Master(1.0)));
        assert_eq!(from_midi(&[0xf8]), None);
        assert_eq!(from_midi(&[0xfa]), Some(Ctl::Play));
        assert_eq!(from_midi(&[0xfc]), Some(Ctl::Stop));
        assert_eq!(from_midi(&[]), None);
    }

    #[test]
    fn osc() {
        let m = |a: &str, args: &[Arg]| from_osc(&decode(&encode(a, args)).unwrap()[0]);
        assert_eq!(
            m("/kd/note", &[Arg::Int(-12)]),
            Some(Ctl::Note {
                note: -12,
                vel: 0.9
            })
        );
        assert_eq!(
            m("/kd/note", &[Arg::Float(3.0), Arg::Float(2.0)]),
            Some(Ctl::Note { note: 3, vel: 1.0 })
        );
        assert_eq!(m("/kd/master", &[Arg::Float(0.5)]), Some(Ctl::Master(0.5)));
        assert_eq!(m("/kd/play", &[]), Some(Ctl::Play));
        assert_eq!(m("/kd/stop", &[]), Some(Ctl::Stop));
        assert_eq!(m("/kd/bpm", &[Arg::Float(999.0)]), Some(Ctl::Bpm(300.0)));
        assert_eq!(m("/kd/reload", &[]), Some(Ctl::Reload));
        assert_eq!(m("/kd/note", &[]), None);
        assert_eq!(m("/other", &[Arg::Int(1)]), None);
    }
}
