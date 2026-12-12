//! Web edition of the app's `plugin/src/editor.rs` (ported from commit
//! 8a65d837, app 1.0): the page instead of a plugin window.
//!
//! The panel is laid out in the app's fixed design space (BASE_W × BASE_H)
//! and zoomed to fit the browser window, centred. The app's utility strip on
//! the left (VIEW FIX, window sizes: Maschine workarounds) is dropped: its
//! STRIP_W stays in the design so every panel position is the app's, and is
//! simply left outside the visible area. Settings are kept in the browser
//! ([`Storage`]); the engine runs in the AudioWorklet ([`Remote`]).

use egui::{self, Color32, FontId, RichText, Stroke, TextStyle, Vec2};
use loop_gizmo_core::{Command, Overview, Settings, NUM_TRACKS};
use std::sync::atomic::Ordering;
use std::time::Duration;
use web_time::Instant;

use crate::lcd::Lcd;
use crate::params::{apply_settings, LoopGizmoParams, ParamSetter, ParamSync};
use crate::remote::Remote;
use crate::widgets::{vgradient, C_WAIT};

pub const BASE_W: f32 = 1500.0;
pub const BASE_H: f32 = 932.0;
/// Width of the app's utility strip (kept in the design, not shown).
pub const STRIP_W: f32 = 24.0;
const ZOOM_MIN: f32 = 0.3;
const ZOOM_MAX: f32 = 4.0;
const PANEL_BG: Color32 = Color32::from_rgb(0x1d, 0x1f, 0x23);
pub const HOLD_TO_CLEAR: Duration = Duration::from_millis(1000);
pub const POPUP_TIME: Duration = Duration::from_millis(1300);
/// Tooltips appear after the pointer rests this long (seconds).
const TOOLTIP_DELAY: f32 = 1.0;

/// Browser storage (localStorage), or nothing in tests.
pub trait Storage {
    fn load(&self, key: &str) -> Option<String>;
    fn save(&self, key: &str, value: &str);
}

/// Key of the engine settings (JSON of the core's `Settings`).
pub const SETTINGS_KEY: &str = "loop-gizmo-web/settings";
/// Settings are written at most this often while they change.
const SAVE_EVERY: Duration = Duration::from_millis(1000);

/// Key of MAX LOOP LENGTH (seconds).
pub const MAX_LOOP_KEY: &str = "loop-gizmo-web/maxloop";

pub fn load_settings(store: &dyn Storage) -> Option<Settings> {
    serde_json::from_str(&store.load(SETTINGS_KEY)?).ok()
}

/// The saved MAX LOOP LENGTH, if it is one of the choices.
pub fn load_max_loop(store: &dyn Storage) -> Option<u32> {
    let v: u32 = store.load(MAX_LOOP_KEY)?.trim().parse().ok()?;
    crate::params::MAX_LOOP_CHOICES.contains(&v).then_some(v)
}

pub struct GuiState {
    pub remote: Remote,
    pub popup: Option<(String, Instant)>,
    /// Press time of each ■ button / stop key, and whether the clear already fired.
    pub hold: [Option<(Instant, bool)>; NUM_TRACKS],
    pub sel: usize,
    pub lcd: Lcd,
    /// Engine values last seen (see `panel::sync_engine_params`).
    pub engine_seen: Option<crate::panel::EngineSeen>,
    /// Show the diagnostics (click the version text).
    pub diag: bool,
    /// MIDI LEARN: waiting for a MIDI source for this target (milestone 6).
    pub learn: Option<loop_gizmo_proto::midi::Target>,
    /// Latest waveform overview of each track.
    pub overviews: [Option<Box<Overview>>; NUM_TRACKS],
    /// IN / OUT meter values with fall-off, and the time of the last update.
    pub meters: (f32, f32, Option<Instant>),
    /// An action waiting for a second press to confirm it, and since when.
    pub confirm: Option<(crate::lcd::Action, Instant)>,
    /// AUDIO SETTINGS dialog draft.
    pub audio_dialog: Option<crate::audio_dialog::AudioConfig>,
    /// Touch screens: fingers after the first, LCD drag (web only).
    pub touches: crate::touch::Touches,
}

impl Default for GuiState {
    fn default() -> Self {
        GuiState {
            remote: Remote::default(),
            popup: None,
            hold: [None; NUM_TRACKS],
            sel: 0,
            lcd: Lcd::default(),
            engine_seen: None,
            diag: false,
            learn: None,
            overviews: Default::default(),
            meters: (0.0, 0.0, None),
            confirm: None,
            audio_dialog: None,
            touches: Default::default(),
        }
    }
}

/// The whole page: parameters, panel state, persistence.
pub struct App {
    pub params: LoopGizmoParams,
    pub st: GuiState,
    sync: ParamSync,
    store: Box<dyn Storage>,
    saved: Option<Settings>,
    last_save: Option<Instant>,
}

impl App {
    /// Restores the saved settings into the parameters. The page passes the
    /// same settings to the engine at POWER ON, so nothing has to be sent.
    pub fn new(store: Box<dyn Storage>) -> App {
        let params = LoopGizmoParams::default();
        let saved = load_settings(store.as_ref());
        apply_settings(&params, &saved.unwrap_or_default());
        if let Some(v) = load_max_loop(store.as_ref()) {
            params.max_loop_s.store(v, Ordering::Relaxed);
        }
        let mut sync = ParamSync::default();
        sync.sync(&params, true);
        App {
            params,
            st: GuiState::default(),
            sync,
            store,
            saved,
            last_save: None,
        }
    }

    /// One frame: the panel, then parameter changes and settings to save.
    pub fn frame(&mut self, ctx: &egui::Context) {
        // fit the design (without the hidden strip) into the window, centred
        let content_w = BASE_W - STRIP_W;
        let own = ctx.screen_rect().size() * ctx.zoom_factor();
        let zoom = (own.x / content_w)
            .min(own.y / BASE_H)
            .clamp(ZOOM_MIN, ZOOM_MAX);
        if (ctx.zoom_factor() - zoom).abs() > 1e-3 {
            ctx.set_zoom_factor(zoom);
        }
        let screen = ctx.screen_rect();
        let origin = screen.min
            + Vec2::new(
                (screen.width() - content_w) / 2.0 - STRIP_W,
                ((screen.height() - BASE_H) / 2.0).max(0.0),
            );
        // other fingers (touch.rs), on the controls drawn last frame
        let (mut cmds, mut levels) = (Vec::new(), Vec::new());
        self.st
            .touches
            .apply(Instant::now(), &mut cmds, &mut levels);
        for c in cmds {
            if let Command::Press(k) = c {
                self.st.sel = k as usize;
            }
            self.st.remote.send(c);
        }
        for (k, v) in levels {
            ParamSetter.set_parameter_normalized(self.params.level(k), v);
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(PANEL_BG))
            .show(ctx, |ui| {
                vgradient(
                    ui.painter(),
                    ui.max_rect(),
                    Color32::from_rgb(0x26, 0x28, 0x2d),
                    Color32::from_rgb(0x16, 0x17, 0x1a),
                );
                crate::panel::draw(ui, origin, &ParamSetter, &self.params, &mut self.st);
            });
        self.st.touches.set_targets(crate::touch::take_targets(ctx));
        if self.st.touches.busy() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        crate::audio_dialog::show(ctx, &mut self.st);
        if self.st.diag {
            diag_overlay(ctx, &diag_text(ctx, &self.st));
        }
        for c in self.sync.sync(&self.params, false) {
            self.st.remote.send(c);
        }
        self.save_settings();
        self.follow_max_loop();
    }

    /// MAX LOOP LENGTH is what the running engine was built with (a refused
    /// change leaves it as it was); keep it for the next visit.
    fn follow_max_loop(&mut self) {
        let Some(r) = self.st.remote.ready.as_ref() else {
            return;
        };
        let v = r.max_loop_s.round() as u32;
        if self.params.max_loop_s.load(Ordering::Relaxed) != v {
            self.params.max_loop_s.store(v, Ordering::Relaxed);
            self.store.save(MAX_LOOP_KEY, &v.to_string());
        }
    }

    /// Keeps the engine's settings in the browser (at most once a second).
    fn save_settings(&mut self) {
        let Some(s) = self.st.remote.poll().map(|s| s.settings) else {
            return;
        };
        if self.saved == Some(s) || self.last_save.is_some_and(|t| t.elapsed() < SAVE_EVERY) {
            return;
        }
        if let Ok(j) = serde_json::to_string(&s) {
            self.store.save(SETTINGS_KEY, &j);
        }
        self.saved = Some(s);
        self.last_save = Some(Instant::now());
    }
}

fn diag_text(ctx: &egui::Context, st: &GuiState) -> String {
    let native = ctx.native_pixels_per_point().unwrap_or(0.0);
    let zoom = ctx.zoom_factor();
    let css = ctx.screen_rect().size() * zoom;
    let audio = st.remote.ready.as_ref().map_or("not started".into(), |a| {
        format!(
            "{} Hz, max loop {} s, engine memory {} MB, mic {}",
            a.sample_rate,
            a.max_loop_s,
            a.memory_mb,
            if !a.mic {
                "none"
            } else if a.mono_in {
                "mono"
            } else {
                "stereo"
            }
        )
    });
    format!(
        "DIAG v{} | window {:.0}x{:.0} CSS px, pixel ratio {native:.2}, zoom {zoom:.2}\n\
         audio: {audio}",
        env!("CARGO_PKG_VERSION"),
        css.x,
        css.y,
    )
}

/// Diagnostics panel anchored to the bottom-left corner.
fn diag_overlay(ctx: &egui::Context, text: &str) {
    let corner = ctx.screen_rect().left_bottom() + Vec2::new(8.0, -8.0);
    egui::Area::new(egui::Id::new("diagnostics"))
        .order(egui::Order::Tooltip)
        .pivot(egui::Align2::LEFT_BOTTOM)
        .fixed_pos(corner)
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(Color32::from_black_alpha(230))
                .stroke(Stroke::new(1.0_f32, C_WAIT))
                .inner_margin(8.0)
                .corner_radius(4.0)
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(text).monospace().size(14.0).color(C_WAIT))
                            .extend()
                            .selectable(false),
                    );
                });
        });
}

pub fn setup_style(ctx: &egui::Context) {
    // always dark, whatever the system's light / dark setting (the browser
    // passes it on; the app's window has no such setting)
    ctx.options_mut(|o| o.theme_preference = egui::ThemePreference::Dark);
    let mut style = (*ctx.style()).clone();
    // Base text 15 px at 100 %: ≥ 14 px as required for 4K monitors.
    style.text_styles = [
        (TextStyle::Small, FontId::proportional(14.0)),
        (TextStyle::Body, FontId::proportional(15.0)),
        (TextStyle::Button, FontId::proportional(15.0)),
        (TextStyle::Heading, FontId::proportional(22.0)),
        (TextStyle::Monospace, FontId::monospace(16.0)),
    ]
    .into();
    style.spacing.button_padding = Vec2::new(10.0, 6.0);
    style.spacing.item_spacing = Vec2::new(10.0, 8.0);
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = PANEL_BG;
    style.interaction.tooltip_delay = TOOLTIP_DELAY;
    style.interaction.tooltip_grace_time = 0.0;
    ctx.set_style(style);
}
