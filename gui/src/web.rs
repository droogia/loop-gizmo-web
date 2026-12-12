//! Browser glue (wasm32 only): starts eframe on the page's canvas and links
//! the panel with `web/main.js`, which owns the AudioContext and the worklet.
//!
//! a) JS → panel: `lg_status`, `lg_event`, `lg_overview`, `lg_ready`,
//!    `lg_error` queue the worklet's messages; the panel picks them up at its
//!    next frame.
//! b) panel → JS: commands go to `lgBridge.send(op, a, b, c)` (defined in
//!    `main.js`), which posts them to the worklet.
//! c) `lg_saved_settings` / `lg_saved_max_loop` give `main.js` what the
//!    engine starts from, so engine and panel start alike.
//! d) The panel's [`PageRequest`]s become calls on `lgBridge` (IMPORT,
//!    EXPORT, engine restart, device lists, audio settings); the page answers
//!    with `lg_popup` (messages) and `lg_devices` (JSON for AUDIO SETTINGS).

use std::cell::RefCell;
use wasm_bindgen::prelude::*;

use crate::audio_dialog::AudioDevices;
use crate::editor::{load_max_loop, load_settings, setup_style, App, Storage};
use crate::remote::{AudioReady, PageRequest};
use loop_gizmo_proto as proto;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = lgBridge, js_name = send)]
    fn bridge_send(op: f64, a: f64, b: f64, c: f64);
    #[wasm_bindgen(js_namespace = lgBridge, js_name = importFile)]
    fn bridge_import(track: u32);
    #[wasm_bindgen(js_namespace = lgBridge, js_name = exportTrack)]
    fn bridge_export(track: u32, frames: f64);
    #[wasm_bindgen(js_namespace = lgBridge, js_name = maxLoop)]
    fn bridge_max_loop(seconds: u32, settings: Vec<f64>);
    #[wasm_bindgen(js_namespace = lgBridge, js_name = listDevices)]
    fn bridge_list_devices();
    #[wasm_bindgen(js_namespace = lgBridge, js_name = applyAudio)]
    fn bridge_apply_audio(config_json: String);
}

#[derive(Default)]
struct Inbox {
    status: Option<Vec<f64>>,
    events: Vec<i32>,
    overviews: Vec<Vec<f32>>,
    ready: Option<AudioReady>,
    error: Option<String>,
    popups: Vec<String>,
    devices: Option<AudioDevices>,
}

thread_local! {
    static INBOX: RefCell<Inbox> = RefCell::new(Inbox::default());
    static CTX: RefCell<Option<egui::Context>> = const { RefCell::new(None) };
}

fn repaint() {
    CTX.with(|c| {
        if let Some(c) = c.borrow().as_ref() {
            c.request_repaint();
        }
    });
}

/// The newest engine status (`STATUS_LEN` numbers).
#[wasm_bindgen]
pub fn lg_status(v: &[f64]) {
    INBOX.with(|i| i.borrow_mut().status = Some(v.to_vec()));
}

/// An engine event (`code * 256 + track`).
#[wasm_bindgen]
pub fn lg_event(e: i32) {
    INBOX.with(|i| i.borrow_mut().events.push(e));
    repaint();
}

/// A waveform overview (`OVERVIEW_LEN` numbers).
#[wasm_bindgen]
pub fn lg_overview(v: &[f32]) {
    INBOX.with(|i| i.borrow_mut().overviews.push(v.to_vec()));
}

/// The engine runs: audio facts for the LCD and the diagnostics.
#[wasm_bindgen]
pub fn lg_ready(sample_rate: f64, max_loop_s: f64, memory_mb: f64, mic: bool, mono_in: bool) {
    INBOX.with(|i| {
        i.borrow_mut().ready = Some(AudioReady {
            sample_rate,
            max_loop_s,
            memory_mb,
            mic,
            mono_in,
        })
    });
    repaint();
}

/// A message from the page for the LCD.
#[wasm_bindgen]
pub fn lg_popup(text: String) {
    INBOX.with(|i| i.borrow_mut().popups.push(text));
    repaint();
}

/// Device lists and the current audio configuration (JSON, see
/// `audio_dialog::AudioDevices`).
#[wasm_bindgen]
pub fn lg_devices(json: String) {
    if let Ok(d) = serde_json::from_str::<AudioDevices>(&json) {
        INBOX.with(|i| i.borrow_mut().devices = Some(d));
        repaint();
    }
}

/// Saved MAX LOOP LENGTH in seconds, or 0 (the page uses its default).
#[wasm_bindgen]
pub fn lg_saved_max_loop() -> u32 {
    load_max_loop(&LocalStorage).unwrap_or(0)
}

#[wasm_bindgen]
pub fn lg_error(message: String) {
    INBOX.with(|i| i.borrow_mut().error = Some(message));
    repaint();
}

/// Saved engine settings for the worklet, or an empty array.
#[wasm_bindgen]
pub fn lg_saved_settings() -> Vec<f64> {
    match load_settings(&LocalStorage) {
        Some(s) => {
            let mut v = vec![0.0; proto::SETTINGS_LEN];
            proto::encode_settings(&s, &mut v);
            v
        }
        None => Vec::new(),
    }
}

struct LocalStorage;

impl Storage for LocalStorage {
    fn load(&self, key: &str) -> Option<String> {
        let s = web_sys::window()?.local_storage().ok()??;
        s.get_item(key).ok()?
    }
    fn save(&self, key: &str, value: &str) {
        if let Some(Ok(Some(s))) = web_sys::window().map(|w| w.local_storage()) {
            let _ = s.set_item(key, value);
        }
    }
}

struct WebApp(App);

impl eframe::App for WebApp {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let lcd = crate::touch::lcd_rect(ctx);
        self.0.st.touches.rewrite(raw, lcd);
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let r = &mut self.0.st.remote;
        INBOX.with(|i| {
            let mut i = i.borrow_mut();
            if let Some(v) = i.status.take() {
                r.push_status(&v);
            }
            for e in i.events.drain(..) {
                r.push_event(e);
            }
            for o in i.overviews.drain(..) {
                r.push_overview(&o);
            }
            if let Some(a) = i.ready.take() {
                r.ready = Some(a);
            }
            if let Some(e) = i.error.take() {
                r.error = Some(e);
            }
            for t in i.popups.drain(..) {
                r.push_popup(t);
            }
            if let Some(d) = i.devices.take() {
                r.devices = Some(d);
            }
        });
        self.0.frame(ctx);
        for [op, a, b, c] in self.0.st.remote.take_outgoing() {
            bridge_send(op, a, b, c);
        }
        for r in self.0.st.remote.take_requests() {
            match r {
                PageRequest::Import(k) => bridge_import(k as u32),
                PageRequest::Export(k, frames) => bridge_export(k as u32, frames as f64),
                PageRequest::MaxLoop(secs, settings) => bridge_max_loop(secs, settings),
                PageRequest::ListDevices => bridge_list_devices(),
                PageRequest::ApplyAudio(c) => {
                    if let Ok(j) = serde_json::to_string(&c) {
                        bridge_apply_audio(j);
                    }
                }
            }
        }
    }
}

/// Starts the panel on `canvas` (called by `main.js`).
#[wasm_bindgen]
pub async fn start(canvas: web_sys::HtmlCanvasElement) -> Result<(), JsValue> {
    eframe::WebRunner::new()
        .start(
            canvas,
            eframe::WebOptions::default(),
            Box::new(|cc| {
                setup_style(&cc.egui_ctx);
                crate::touch::no_egui_long_touch(&cc.egui_ctx);
                CTX.with(|c| *c.borrow_mut() = Some(cc.egui_ctx.clone()));
                Ok(Box::new(WebApp(App::new(Box::new(LocalStorage)))))
            }),
        )
        .await
}
