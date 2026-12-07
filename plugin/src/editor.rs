//! The editor: the lab's web UI (`web/dist-plugin`, embedded at build time) in a web view. The page talks
//! to the plugin with JSON messages (`window.sendToPlugin` / `window.onPluginMessage`):
//!
//! | page -> plugin | meaning |
//! |----------------|---------|
//! | `{type:"hello"}` | the page is up; the plugin answers with `restore` if the project has a saved session |
//! | `{type:"bake", bundle, state}` | the lab's resolved sounds and sequence (played by the plugin) and its full state |
//! | `{type:"play", data, velocity}` | audition one packed sound now (computer keyboard, Hit button) |
//!
//! | plugin -> page | meaning |
//! |----------------|---------|
//! | `{type:"restore", state}` | the saved lab state (a patch file) |
//! | `{type:"transport", playing, beat}` | the host transport, for the playhead |
use crate::{KickParams, Shared};
use include_dir::{include_dir, Dir};
use nih_plug::prelude::Editor;
use nih_plug_webview::{http::Response, HTMLSource, Key, WebViewEditor};
use serde_json::{json, Value};
use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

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
        _ => "application/octet-stream",
    }
}

pub fn create(params: Arc<KickParams>, shared: Arc<Shared>) -> Option<Box<dyn Editor>> {
    // last transport sent to the page (beat bits), to send only changes
    let last_beat = Arc::new(AtomicU64::new(u64::MAX));
    let last_playing = Arc::new(std::sync::atomic::AtomicBool::new(false));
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
        .with_event_loop(move |ctx, _setter, _window| {
            while let Ok(v) = ctx.next_event() {
                match v.get("type").and_then(Value::as_str) {
                    Some("hello") => {
                        let state = params.lab.read().unwrap().clone();
                        if !state.is_empty() {
                            ctx.send_json(json!({ "type": "restore", "state": state }));
                        }
                    }
                    Some("bake") => {
                        let bundle = v.get("bundle").and_then(Value::as_str).unwrap_or("");
                        let state = v.get("state").and_then(Value::as_str);
                        if let Err(e) = shared.load_bundle(&params, bundle, state) {
                            nih_plug::nih_error!("bake: {e}");
                        }
                    }
                    Some("play") => {
                        let data: Vec<f64> = v
                            .get("data")
                            .and_then(Value::as_array)
                            .map(|a| a.iter().filter_map(Value::as_f64).collect())
                            .unwrap_or_default();
                        let vel = v.get("velocity").and_then(Value::as_f64).unwrap_or(0.9);
                        if let Err(e) = shared.audition(&data, vel) {
                            nih_plug::nih_error!("play: {e}");
                        }
                    }
                    _ => {}
                }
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
