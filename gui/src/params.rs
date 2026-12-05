//! The panel's continuous controls (web edition of the app's `params.rs`).
//!
//! In the app these are host parameters (nih-plug). The browser has no host,
//! so this file provides small stand-ins with the same names and methods the
//! ported panel code calls (`FloatParam`, `BoolParam`, `ParamSetter`,
//! `unmodulated_normalized_value`, `set_parameter`, …). That keeps `panel.rs`
//! and `widgets.rs` easy to compare with the app's.
//!
//! As in the app, the engine learns about changes through a change-driven
//! sync ([`ParamSync`], the web counterpart of the plugin's `sync_params`).
//!
//! Dropped from the app (host-only): the editor state, RHY EDIT / INFX EDT /
//! TRFX EDT / TEMPO selectors (MK3 knob pages; the panel changes those through
//! engine commands), LOOP → SYNC, the DAW session.

use loop_gizmo_core::{Command, Settings, NUM_TRACKS};
use loop_gizmo_proto::midi::MidiMap;
use std::cell::Cell;
use std::fmt;
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering};
use std::sync::Mutex;

/// How a float parameter shows its value.
#[derive(Clone, Copy)]
enum Kind {
    Percent,
    Pan,
}

pub struct FloatParam {
    name: &'static str,
    value: Cell<f32>,
    default: f32,
    kind: Kind,
}

impl FloatParam {
    fn new(name: &'static str, default: f32, kind: Kind) -> FloatParam {
        FloatParam {
            name,
            value: Cell::new(default),
            default,
            kind,
        }
    }
    pub fn name(&self) -> &'static str {
        self.name
    }
    /// All web parameters are 0..1: plain = normalized.
    pub fn value(&self) -> f32 {
        self.value.get()
    }
    pub fn unmodulated_plain_value(&self) -> f32 {
        self.value.get()
    }
    pub fn unmodulated_normalized_value(&self) -> f32 {
        self.value.get()
    }
    pub fn default_normalized_value(&self) -> f32 {
        self.default
    }
}

impl fmt::Display for FloatParam {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            Kind::Percent => write!(f, "{}", (self.value() * 100.0).round() as i32),
            Kind::Pan => write!(f, "{}", pan_text(self.value())),
        }
    }
}

pub struct BoolParam {
    value: Cell<bool>,
}

impl BoolParam {
    pub fn value(&self) -> bool {
        self.value.get()
    }
}

/// `setter.set_parameter(&param, plain)` for both parameter kinds.
pub trait Param {
    type Plain;
    fn set_plain(&self, v: Self::Plain);
}

impl Param for FloatParam {
    type Plain = f32;
    fn set_plain(&self, v: f32) {
        self.value.set(v.clamp(0.0, 1.0));
    }
}

impl Param for BoolParam {
    type Plain = bool;
    fn set_plain(&self, v: bool) {
        self.value.set(v);
    }
}

/// Stand-in for nih-plug's `ParamSetter`: sets the value at once (gestures
/// only matter to a DAW).
pub struct ParamSetter;

impl ParamSetter {
    pub fn begin_set_parameter<P: Param>(&self, _p: &P) {}
    pub fn end_set_parameter<P: Param>(&self, _p: &P) {}
    pub fn set_parameter<P: Param>(&self, p: &P, v: P::Plain) {
        p.set_plain(v);
    }
    pub fn set_parameter_normalized(&self, p: &FloatParam, v: f32) {
        p.set_plain(v);
    }
}

pub struct LoopGizmoParams {
    pub levels: [FloatParam; NUM_TRACKS],
    pub pans: [FloatParam; NUM_TRACKS],
    pub input_fx_amount: FloatParam,
    pub track_fx_amount: FloatParam,
    pub input_level: FloatParam,
    pub output_level: FloatParam,
    pub rhythm_level: FloatParam,
    pub monitor: BoolParam,
    /// MIDI map (MIDI LEARN, SYSTEM MENU → MIDI MAP; milestone 6).
    pub midi_map: Mutex<MidiMap>,
    /// SYSTEM MENU → MAX LOOP LENGTH, seconds (milestone 3 makes it a setting).
    pub max_loop_s: AtomicU32,
    /// Current MEMORY slot (1–99), shown in the LCD header (milestone 5).
    pub memory: AtomicU8,
}

/// MAX LOOP LENGTH choices in the browser, seconds (default 1 min; the app's
/// are 1–5 min, default 2).
pub const MAX_LOOP_CHOICES: [u32; 6] = [30, 60, 120, 180, 240, 300];
pub const MAX_LOOP_DEFAULT: u32 = 60;

impl LoopGizmoParams {
    pub fn max_loop_seconds(&self) -> f64 {
        let v = self.max_loop_s.load(Ordering::Relaxed);
        if MAX_LOOP_CHOICES.contains(&v) {
            v as f64
        } else {
            MAX_LOOP_DEFAULT as f64
        }
    }
    pub fn level(&self, k: usize) -> &FloatParam {
        &self.levels[k]
    }
    pub fn pan(&self, k: usize) -> &FloatParam {
        &self.pans[k]
    }
}

pub fn pan_text(v: f32) -> String {
    let p = ((v - 0.5) * 100.0).round() as i32;
    match p {
        0 => "C".into(),
        p if p < 0 => format!("L{}", -p),
        p => format!("R{p}"),
    }
}

impl Default for LoopGizmoParams {
    fn default() -> Self {
        const LVL: [&str; NUM_TRACKS] = [
            "Trk1 Lvl", "Trk2 Lvl", "Trk3 Lvl", "Trk4 Lvl", "Trk5 Lvl", "Trk6 Lvl",
        ];
        const PAN: [&str; NUM_TRACKS] = [
            "Trk1 Pan", "Trk2 Pan", "Trk3 Pan", "Trk4 Pan", "Trk5 Pan", "Trk6 Pan",
        ];
        Self {
            levels: LVL.map(|n| FloatParam::new(n, 0.8, Kind::Percent)),
            pans: PAN.map(|n| FloatParam::new(n, 0.5, Kind::Pan)),
            input_fx_amount: FloatParam::new("InFX Amt", 0.4, Kind::Percent),
            track_fx_amount: FloatParam::new("TrFX Amt", 0.5, Kind::Percent),
            input_level: FloatParam::new("IN LVL", 0.8, Kind::Percent),
            output_level: FloatParam::new("OUT LVL", 0.8, Kind::Percent),
            rhythm_level: FloatParam::new("RHY LVL", 0.6, Kind::Percent),
            monitor: BoolParam {
                value: Cell::new(false),
            },
            midi_map: Mutex::new(MidiMap::default()),
            max_loop_s: AtomicU32::new(MAX_LOOP_DEFAULT),
            memory: AtomicU8::new(1),
        }
    }
}

/// Copies engine settings into the parameters (start-up, later MEMORY LOAD).
pub fn apply_settings(params: &LoopGizmoParams, s: &Settings) {
    let set = |p: &FloatParam, v: f32| p.set_plain(v);
    for (k, t) in s.tracks.iter().enumerate() {
        set(params.level(k), t.level);
        set(params.pan(k), t.pan);
    }
    let ib = s.input_fx.bank as usize % s.input_fx.amount.len();
    let tb = s.track_fx.bank as usize % s.track_fx.amount.len();
    set(&params.input_fx_amount, s.input_fx.amount[ib]);
    set(&params.track_fx_amount, s.track_fx.amount[tb]);
    set(&params.rhythm_level, s.rhythm_level);
    set(&params.input_level, s.input_level);
    set(&params.output_level, s.output_level);
    params.monitor.set_plain(s.monitor);
}

const N_SYNC: usize = 2 * NUM_TRACKS + 6;

/// Change-driven parameter → engine sync (the plugin's `sync_params`): a
/// command goes out only when a value changed since the last call, so the
/// panel, MIDI and loaded settings can all change the same values.
pub struct ParamSync {
    last: [f32; N_SYNC],
}

impl Default for ParamSync {
    fn default() -> Self {
        ParamSync {
            last: [f32::NAN; N_SYNC],
        }
    }
}

impl ParamSync {
    /// Commands for the values that changed. `dry`: only record them (the
    /// engine already has these values).
    pub fn sync(&mut self, p: &LoopGizmoParams, dry: bool) -> Vec<Command> {
        let mut out = Vec::new();
        let mut send = |i: usize, v: f32, c: Command| {
            if self.last[i] != v {
                self.last[i] = v;
                if !dry {
                    out.push(c);
                }
            }
        };
        for k in 0..NUM_TRACKS {
            let v = p.level(k).value();
            send(k, v, Command::SetTrackLevel(k as u8, v));
            let v = p.pan(k).value();
            send(NUM_TRACKS + k, v, Command::SetTrackPan(k as u8, v));
        }
        let b = 2 * NUM_TRACKS;
        let v = p.input_fx_amount.value();
        send(b, v, Command::SetInputFxAmount(v));
        let v = p.track_fx_amount.value();
        send(b + 1, v, Command::SetTrackFxAmount(v));
        let v = p.rhythm_level.value();
        send(b + 2, v, Command::SetRhythmLevel(v));
        let v = p.output_level.value();
        send(b + 3, v, Command::SetOutputLevel(v));
        let v = p.input_level.value();
        send(b + 4, v, Command::SetInputLevel(v));
        let m = p.monitor.value();
        send(b + 5, m as u8 as f32, Command::SetMonitor(m));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_sends_only_changes() {
        let p = LoopGizmoParams::default();
        let mut s = ParamSync::default();
        assert!(s.sync(&p, true).is_empty(), "dry run records only");
        assert!(s.sync(&p, false).is_empty());
        ParamSetter.set_parameter(p.level(2), 0.25);
        ParamSetter.set_parameter(&p.monitor, true);
        assert_eq!(
            s.sync(&p, false),
            vec![Command::SetTrackLevel(2, 0.25), Command::SetMonitor(true)]
        );
        assert!(s.sync(&p, false).is_empty());
    }

    #[test]
    fn settings_reach_the_params() {
        let p = LoopGizmoParams::default();
        let mut s = Settings::default();
        s.tracks[1].pan = 0.0;
        s.track_fx.bank = 2;
        s.track_fx.amount[2] = 0.125;
        s.monitor = true;
        apply_settings(&p, &s);
        assert_eq!(p.pan(1).value(), 0.0);
        assert_eq!(p.track_fx_amount.value(), 0.125);
        assert!(p.monitor.value());
        assert_eq!(format!("{}", p.pan(1)), "L50");
        assert_eq!(format!("{}", p.level(0)), "80");
    }
}
