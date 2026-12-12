//! # Loop Gizmo panel for the browser
//!
//! The app's egui panel (`plugin/src/panel.rs`, `lcd.rs`, `widgets.rs` of
//! droogia/loop-gizmo-app), ported to run in a web page with eframe. The
//! engine runs in an AudioWorklet (crate `loop-gizmo-engine`); the panel talks
//! to it through [`remote::Remote`]. See `CLAUDE.md` → "Ported files".

pub mod audio_dialog;
pub mod editor;
pub mod lcd;
pub mod panel;
pub mod params;
pub mod remote;
pub mod touch;
pub mod widgets;

#[cfg(target_arch = "wasm32")]
mod web;
