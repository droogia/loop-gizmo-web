//! AUDIO SETTINGS in the browser (web counterpart of the app's
//! `plugin/src/audio_dialog.rs`): microphone, mono / stereo input, output
//! device. The page lists the devices ([`AudioDevices`], JSON from
//! `main.js`) and applies the chosen [`AudioConfig`]; this window only edits
//! a draft. The browser picks the sample rate and buffer.

use egui::{self, Color32, RichText};
use serde::{Deserialize, Serialize};

use crate::editor::GuiState;
use crate::remote::PageRequest;

const TXT: f32 = 16.0;

/// The audio choices the page applies and keeps (localStorage, by `main.js`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    /// Microphone: "" = the browser's default, "off" = none, else a device id.
    pub input: String,
    /// Use only the left input channel (on both sides).
    pub mono: bool,
    /// Output: "" = the browser's default, else a device id.
    pub output: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Device {
    pub id: String,
    pub label: String,
}

/// What the page reports for the dialog.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct AudioDevices {
    pub inputs: Vec<Device>,
    pub outputs: Vec<Device>,
    /// The browser can choose the output device (`AudioContext.setSinkId`).
    pub sink: bool,
    pub config: AudioConfig,
    pub sample_rate: f64,
    pub in_latency_ms: f64,
    pub out_latency_ms: f64,
}

fn label(ui: &mut egui::Ui, t: &str) {
    ui.label(RichText::new(t).size(TXT).color(Color32::from_gray(0xb0)));
}

fn combo(
    ui: &mut egui::Ui,
    id: &str,
    value: &mut String,
    choices: &[(String, String)],
    width: f32,
) {
    let shown = choices
        .iter()
        .find(|(v, _)| v == value)
        .map(|(_, t)| t.clone())
        .unwrap_or_else(|| "-".into());
    egui::ComboBox::from_id_salt(id)
        .width(width)
        .selected_text(RichText::new(shown).size(TXT))
        .show_ui(ui, |ui| {
            for (v, t) in choices {
                ui.selectable_value(value, v.clone(), RichText::new(t).size(TXT));
            }
        });
}

fn device_choices(first: &[(&str, &str)], list: &[Device]) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = first
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
    for (i, d) in list.iter().enumerate() {
        let name = if d.label.is_empty() {
            format!("Device {}", i + 1)
        } else {
            d.label.clone()
        };
        if !v.iter().any(|(id, _)| *id == d.id) {
            v.push((d.id.clone(), name));
        }
    }
    v
}

/// Draws the dialog while `st.audio_dialog` is Some; Apply asks the page.
pub fn show(ctx: &egui::Context, st: &mut GuiState) {
    let Some(cfg) = st.audio_dialog.as_mut() else {
        return;
    };
    let mut open = true;
    let mut apply = false;
    let mut close = false;
    let devs = st.remote.devices.clone();
    egui::Window::new(RichText::new("AUDIO SETTINGS").size(18.0).strong())
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .min_width(640.0)
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(12.0, 10.0);
            let Some(d) = devs else {
                label(ui, "Reading the devices…");
                return;
            };
            let w = 440.0;
            egui::Grid::new("audio-grid")
                .num_columns(2)
                .spacing([16.0, 10.0])
                .show(ui, |ui| {
                    label(ui, "Microphone");
                    let ins = device_choices(&[("off", "None"), ("", "Default")], &d.inputs);
                    combo(ui, "in", &mut cfg.input, &ins, w);
                    ui.end_row();

                    label(ui, "Input channels");
                    let mut mono = if cfg.mono { "mono" } else { "stereo" }.to_string();
                    combo(
                        ui,
                        "inch",
                        &mut mono,
                        &[
                            ("stereo".into(), "Stereo (as the device gives it)".into()),
                            ("mono".into(), "Mono (left channel on both sides)".into()),
                        ],
                        w,
                    );
                    cfg.mono = mono == "mono";
                    ui.end_row();

                    label(ui, "Output");
                    if d.sink {
                        let outs = device_choices(&[("", "Default")], &d.outputs);
                        combo(ui, "out", &mut cfg.output, &outs, w);
                    } else {
                        label(ui, "Chosen by the system (this browser cannot change it)");
                    }
                    ui.end_row();

                    label(ui, "Sample rate");
                    label(ui, &format!("{} Hz (chosen by the browser)", d.sample_rate));
                    ui.end_row();

                    label(ui, "Latency");
                    label(
                        ui,
                        &format!(
                            "input {:.0} ms + output {:.0} ms (LATENCY COMP AUTO uses it)",
                            d.in_latency_ms, d.out_latency_ms
                        ),
                    );
                    ui.end_row();
                });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(RichText::new("Apply").size(TXT)).clicked() {
                    apply = true;
                }
                if ui.button(RichText::new("Close").size(TXT)).clicked() {
                    close = true;
                }
            });
        });
    if apply {
        let c = cfg.clone();
        st.remote.request(PageRequest::ApplyAudio(c));
        st.audio_dialog = None;
    } else if close || !open {
        st.audio_dialog = None;
    }
}
