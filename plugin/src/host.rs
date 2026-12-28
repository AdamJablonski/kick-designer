//! The plugin's host parameters for everything in `kd_host::expose` (automation and mapping in the DAW).
//!
//! A control is *live* once the editor or the host has moved it; only then does it go over the saved
//! bundle, so projects saved before these parameters existed still sound as they did. Which ones are
//! live is saved with the project.
use kd_host::expose::{controls, Control, Kind};
use nih_plug::params::internals::ParamPtr;
use nih_plug::prelude::*;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Where the live controls are listed in the saved project.
const LIVE_KEY: &str = "host_live";

pub enum Value {
    Float(FloatParam),
    Int(IntParam),
    Bool(BoolParam),
}

pub struct HostParams {
    pub controls: Vec<Control>,
    values: Vec<Value>,
    live: Vec<AtomicBool>,
}

fn value_of(c: &Control) -> Value {
    let name = c.name.clone();
    match c.kind {
        Kind::Float { lo, hi, skew } => {
            let (min, max) = (lo as f32, hi as f32);
            let range = if skew == 1.0 {
                FloatRange::Linear { min, max }
            } else {
                FloatRange::Skewed { min, max, factor: skew as f32 }
            };
            let whole = hi - lo > 20.0;
            Value::Float(
                FloatParam::new(name, c.default as f32, range).with_value_to_string(Arc::new(
                    move |v| if whole { format!("{v:.0}") } else { format!("{v:.3}") },
                )),
            )
        }
        Kind::Int { lo, hi } => Value::Int(IntParam::new(name, c.default as i32, IntRange::Linear { min: lo, max: hi })),
        Kind::Choice(names) => Value::Int(
            IntParam::new(name, c.default as i32, IntRange::Linear { min: 0, max: names.len() as i32 - 1 })
                .with_value_to_string(Arc::new(move |v| names.get(v as usize).copied().unwrap_or("").to_string()))
                .with_string_to_value(Arc::new(move |s| names.iter().position(|n| *n == s.trim()).map(|i| i as i32))),
        ),
        Kind::Bool => Value::Bool(BoolParam::new(name, c.default >= 0.5)),
    }
}

impl Default for HostParams {
    fn default() -> Self {
        let controls = controls();
        HostParams {
            values: controls.iter().map(value_of).collect(),
            live: controls.iter().map(|_| AtomicBool::new(false)).collect(),
            controls,
        }
    }
}

impl HostParams {
    pub fn len(&self) -> usize {
        self.controls.len()
    }

    /// The plain value (a choice's index, 0 / 1 for a switch).
    pub fn value(&self, i: usize) -> f64 {
        match &self.values[i] {
            Value::Float(p) => f64::from(p.value()),
            Value::Int(p) => f64::from(p.value()),
            Value::Bool(p) => f64::from(u8::from(p.value())),
        }
    }

    pub fn is_live(&self, i: usize) -> bool {
        self.live[i].load(Ordering::Relaxed)
    }

    pub fn set_live(&self, i: usize) {
        self.live[i].store(true, Ordering::Relaxed);
    }

    /// Do two plain values of control `i` mean the same setting (allowing for the host's rounding)?
    pub fn same(&self, i: usize, a: f64, b: f64) -> bool {
        match self.controls[i].kind {
            Kind::Float { lo, hi, .. } => (a - b).abs() <= (hi - lo) * 1e-5,
            _ => a.round() == b.round(),
        }
    }

    /// Move control `i` from the editor, as a gesture the host can record or map.
    pub fn set_from_editor(&self, setter: &ParamSetter, i: usize, v: f64) {
        self.set_live(i);
        if self.same(i, self.value(i), v) {
            return;
        }
        macro_rules! gesture {
            ($p:expr, $v:expr) => {{
                setter.begin_set_parameter($p);
                setter.set_parameter($p, $v);
                setter.end_set_parameter($p);
            }};
        }
        match &self.values[i] {
            Value::Float(p) => gesture!(p, v as f32),
            Value::Int(p) => gesture!(p, v.round() as i32),
            Value::Bool(p) => gesture!(p, v >= 0.5),
        }
    }
}

// SAFETY: the parameters live in `values`, which is never resized, inside the `Arc` the plugin holds.
unsafe impl Params for HostParams {
    fn param_map(&self) -> Vec<(String, ParamPtr, String)> {
        self.controls
            .iter()
            .zip(&self.values)
            .map(|(c, v)| {
                let ptr = match v {
                    Value::Float(p) => ParamPtr::FloatParam(p as *const _ as *mut _),
                    Value::Int(p) => ParamPtr::IntParam(p as *const _ as *mut _),
                    Value::Bool(p) => ParamPtr::BoolParam(p as *const _ as *mut _),
                };
                (c.id.clone(), ptr, c.group.to_string())
            })
            .collect()
    }

    fn serialize_fields(&self) -> BTreeMap<String, String> {
        let ids: Vec<&str> = (0..self.len()).filter(|&i| self.is_live(i)).map(|i| self.controls[i].id.as_str()).collect();
        BTreeMap::from([(LIVE_KEY.to_string(), ids.join(" "))])
    }

    fn deserialize_fields(&self, serialized: &BTreeMap<String, String>) {
        let ids: std::collections::HashSet<&str> =
            serialized.get(LIVE_KEY).map_or_else(Default::default, |s| s.split_whitespace().collect());
        for (c, live) in self.controls.iter().zip(&self.live) {
            live.store(ids.contains(c.id.as_str()), Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The nested parameters are listed beside the output trim, under ids of their own (nih-plug tells
    /// them apart by a 31-bit hash), and which are live survives a save and load.
    #[test]
    fn ids_do_not_collide_and_live_controls_are_saved() {
        let params = crate::KickParams::default();
        let map = params.param_map();
        assert_eq!(map.len(), params.host.len() + 1);
        let hashes: std::collections::HashSet<u32> = map
            .iter()
            .map(|(id, _, _)| id.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b.into())) & !(1 << 31))
            .collect();
        assert_eq!(hashes.len(), map.len());
        params.host.set_live(3);
        let saved = params.serialize_fields();
        let again = crate::KickParams::default();
        again.deserialize_fields(&saved);
        assert!(again.host.is_live(3) && !again.host.is_live(4));
        // a project saved before these parameters leaves every one of them to the bundle
        again.deserialize_fields(&BTreeMap::new());
        assert!((0..again.host.len()).all(|i| !again.host.is_live(i)));
    }
}
