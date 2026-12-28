//! The editor: the lab's web UI (`web/dist-plugin`, embedded at build time) in a web view. The page talks
//! to the plugin with JSON messages (`window.sendToPlugin` / `window.onPluginMessage`):
//!
//! | page -> plugin | meaning |
//! |----------------|---------|
//! | `{type:"hello"}` | the page is up; the plugin answers with `restore` if the project has a saved session |
//! | `{type:"bake", bundle, state}` | the lab's resolved sounds and sequence (played by the plugin) and its full state |
//! | `{type:"play", data, velocity, note?}` | audition one packed sound now (computer keyboard, Hit button) |
//! | `{type:"release", note}` | the key of `note` came up: damp it |
//! | `{type:"params", values}` | controls the user moved, `{id: plain value}`: set the host parameters |
//! | `{type:"export", name, data}` | a rendered file (base64): written to a temp folder, answered with `exported` |
//! | `{type:"drag", path}` | start a native drag of a file written by `export` (macOS) so the DAW can take it |
//!
//! | plugin -> page | meaning |
//! |----------------|---------|
//! | `{type:"info", version, build}` | which plugin build this is (shown in the header) |
//! | `{type:"restore", state}` | the saved lab state (a patch file) |
//! | `{type:"params", values}` | host parameters the DAW moved (after `hello`: every one that is live) |
//! | `{type:"transport", playing, beat}` | the host transport, for the playhead |
//! | `{type:"exported", name, path}` / `{type:"export_failed", error}` | the answer to `export` |
//! | `{type:"dragged", ok}` | whether the native drag started |
//! | `{type:"midi", cc, value}` | a MIDI controller move from the host (value 0-127), for the CC map |
use crate::{KickParams, Shared};
use include_dir::{include_dir, Dir};
use nih_plug::prelude::Editor;
use nih_plug_webview::{http::Response, HTMLSource, Key, WebViewEditor};
use serde_json::{json, Map, Value};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// After the page moves a control, how long the host's echoes of older positions are ignored.
const ECHO: Duration = Duration::from_millis(300);

/// What the page knows of each host parameter.
struct Mirror {
    /// The host value last looked at.
    seen: Vec<f64>,
    /// The value the page has (NaN = not known).
    page: Vec<f64>,
    touched: Vec<Option<Instant>>,
}

static UI: Dir = include_dir!("$CARGO_MANIFEST_DIR/../web/dist-plugin");

fn mime(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "wasm" => "application/wasm",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

/// Where rendered files wait to be dragged into the DAW.
fn export_dir() -> std::path::PathBuf {
    std::env::temp_dir().join("kick-lab-exports")
}

/// Write an exported file (base64 from the page) and return its path. The name is reduced to a plain file name.
fn save_export(name: &str, b64: &str) -> Result<String, String> {
    use base64::Engine as _;
    let clean: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '+') { c } else { '_' })
        .collect();
    let clean = clean.trim_start_matches('.');
    if clean.is_empty() {
        return Err("empty file name".into());
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).map_err(|e| format!("bad data: {e}"))?;
    let dir = export_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(clean);
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

pub fn create(params: Arc<KickParams>, shared: Arc<Shared>) -> Option<Box<dyn Editor>> {
    // last transport sent to the page (beat bits), to send only changes
    let last_beat = Arc::new(AtomicU64::new(u64::MAX));
    let last_playing = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let n = params.host.len();
    let mirror = Mutex::new(Mirror { seen: vec![f64::NAN; n], page: vec![f64::NAN; n], touched: vec![None; n] });
    let index: HashMap<String, usize> = params.host.controls.iter().enumerate().map(|(i, c)| (c.id.clone(), i)).collect();
    let editor = WebViewEditor::new(HTMLSource::URL("kd://localhost/index.html"), (1320, 900))
        .with_background_color((24, 24, 28, 255))
        .with_custom_protocol("kd".to_string(), |req| {
            let path = req.uri().path().trim_start_matches('/');
            let path = if path.is_empty() { "index.html" } else { path };
            Ok(match UI.get_file(path) {
                Some(f) => Response::builder()
                    .header("Content-Type", mime(path))
                    .body(Cow::Borrowed(f.contents()))
                    .unwrap(),
                None => Response::builder()
                    .status(404)
                    .body(Cow::Borrowed(&b"not found"[..]))
                    .unwrap(),
            })
        })
        // the page owns the keyboard (note keys, typing); keep the DAW from also acting on it
        .with_keyboard_handler(|_| true)
        .with_event_loop(move |ctx, setter, _window| {
            let host = &params.host;
            let mut mirror = mirror.lock().unwrap();
            while let Ok(v) = ctx.next_event() {
                match v.get("type").and_then(Value::as_str) {
                    Some("hello") => {
                        ctx.send_json(json!({ "type": "info", "version": env!("CARGO_PKG_VERSION"), "build": env!("KD_BUILD") }));
                        let state = params.lab.read().unwrap().clone();
                        if !state.is_empty() {
                            ctx.send_json(json!({ "type": "restore", "state": state }));
                        }
                        // then what the DAW's parameters hold, which goes over the saved state
                        let mut values = Map::new();
                        for i in 0..host.len() {
                            let v = host.value(i);
                            mirror.seen[i] = v;
                            mirror.page[i] = f64::NAN;
                            mirror.touched[i] = None;
                            if host.is_live(i) {
                                mirror.page[i] = v;
                                values.insert(host.controls[i].id.clone(), json!(v));
                            }
                        }
                        ctx.send_json(json!({ "type": "params", "values": values }));
                    }
                    Some("bake") => {
                        let bundle = v.get("bundle").and_then(Value::as_str).unwrap_or("");
                        let state = v.get("state").and_then(Value::as_str);
                        if let Err(e) = shared.load_bundle(&params, bundle, state) {
                            nih_plug::nih_error!("bake: {e}");
                        }
                    }
                    Some("params") => {
                        for (id, v) in v.get("values").and_then(Value::as_object).into_iter().flatten() {
                            if let (Some(&i), Some(v)) = (index.get(id), v.as_f64()) {
                                mirror.page[i] = v;
                                mirror.touched[i] = Some(Instant::now());
                                host.set_from_editor(&setter, i, v);
                            }
                        }
                    }
                    Some("play") => {
                        let data: Vec<f64> = v
                            .get("data")
                            .and_then(Value::as_array)
                            .map(|a| a.iter().filter_map(Value::as_f64).collect())
                            .unwrap_or_default();
                        let vel = v.get("velocity").and_then(Value::as_f64).unwrap_or(0.9);
                        let note = v.get("note").and_then(Value::as_i64).map(|n| n as i32);
                        if let Err(e) = shared.audition(&data, vel, note) {
                            nih_plug::nih_error!("play: {e}");
                        }
                    }
                    Some("release") => {
                        if let Some(n) = v.get("note").and_then(Value::as_i64) {
                            shared.release(n as i32);
                        }
                    }
                    Some("export") => {
                        let name = v.get("name").and_then(Value::as_str).unwrap_or("kick.wav");
                        let data = v.get("data").and_then(Value::as_str).unwrap_or("");
                        match save_export(name, data) {
                            Ok(path) => ctx.send_json(json!({ "type": "exported", "name": name, "path": path })),
                            Err(e) => ctx.send_json(json!({ "type": "export_failed", "error": e })),
                        }
                    }
                    Some("drag") => {
                        let path = v.get("path").and_then(Value::as_str).unwrap_or("");
                        // only files this editor wrote itself
                        let r = if std::path::Path::new(path).starts_with(export_dir()) && !path.contains("..") {
                            crate::drag::start_file_drag(path)
                        } else {
                            Err("not a file this editor exported")
                        };
                        ctx.send_json(json!({ "type": "dragged", "ok": r.is_ok(), "why": r.err().unwrap_or("") }));
                    }
                    _ => {}
                }
            }
            if let Ok(rx) = shared.cc_rx.try_lock() {
                for (cc, value) in rx.try_iter().take(64) {
                    ctx.send_json(json!({ "type": "midi", "cc": cc, "value": (value * 127.0).round() }));
                }
            }
            // parameters the DAW moved (automation, a mapped controller) go to the page
            let mut values = Map::new();
            for i in 0..host.len() {
                let v = host.value(i);
                if mirror.seen[i].is_nan() || v == mirror.seen[i] || mirror.touched[i].is_some_and(|t| t.elapsed() < ECHO) {
                    continue;
                }
                mirror.seen[i] = v;
                if !host.same(i, v, mirror.page[i]) {
                    mirror.page[i] = v;
                    values.insert(host.controls[i].id.clone(), json!(v));
                }
            }
            if !values.is_empty() {
                ctx.send_json(json!({ "type": "params", "values": values }));
            }
            let playing = shared.playing.load(Ordering::Relaxed);
            let beat = shared.beat.load(Ordering::Relaxed);
            // while stopped only the change to "stopped" is sent; while playing, each new position
            if playing != last_playing.swap(playing, Ordering::Relaxed)
                || (playing && beat != last_beat.swap(beat, Ordering::Relaxed))
            {
                ctx.send_json(json!({ "type": "transport", "playing": playing, "beat": f64::from_bits(beat) }));
            }
        });
    let _ = Key::Escape; // keys are all consumed above (also avoids a known Escape crash in Ableton Live on macOS)
    Some(Box::new(editor))
}
