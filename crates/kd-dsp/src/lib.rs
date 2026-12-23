//! Allocation-free, `no_std` synthesis methods. Streaming (per-sample) so they can run in
//! an audio callback; verified against the Python reference (`spec/golden.json`).
#![cfg_attr(not(test), no_std)]

pub mod beater;
mod cymbal_data;
pub mod granular;
pub mod methods;
pub mod reverb;
pub mod rotary;
pub mod samplefx;
mod shaker_data;
pub mod shaper;
pub mod tuner;
pub mod util;

pub use beater::{BeaterKind, BodyRing, Contact, ToneFilter};
pub use granular::{GrainSettings, Granular};
pub use methods::{Hit, Method, MAX_PARAMS};
pub use reverb::{Reverb, ReverbKind, ReverbSettings};
pub use rotary::{Rotary, RotarySettings};
pub use samplefx::{MathSettings, SampleFx, Stage};
pub use shaper::{Shape, ShapeKind, Shaper};
pub use tuner::{TuneSettings, Tuner};
