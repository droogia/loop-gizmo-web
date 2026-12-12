//! Ported from loop-gizmo-app `plugin/src/lcd.rs` at commit 8a65d837 (app 1.0), LATENCY TEST from 6d75d51d (app 1.3).
//! Web changes: LOOP → SYNC dropped (no host); MICROPHONE shows the browser's
//! input; items that later web milestones bring are shown "not yet"
//! ([`not_yet`]); `Ctx` without the plugin / standalone fields.
//!
//! The LCD: page model (pure, unit-tested) and painting.

use egui::{self, Color32, FontId, Rect, Sense, Stroke, Vec2};
use loop_gizmo_core::rhythm::PATTERNS;
use loop_gizmo_core::{
    emod, Command, FxType, LatencyMode, RecAction, Status, TrackState, LATENCY_OPTIONS_MS,
    NUM_TRACKS,
};
use loop_gizmo_proto::midi::{MidiMap, Msg};
use web_time::Instant;

use crate::params::pan_text;

use crate::widgets::{gradient_shape, raised_shapes};

pub const LCD_BG: Color32 = Color32::from_rgb(0xb9, 0xc7, 0xa4);
pub const LCD_FG: Color32 = Color32::from_rgb(0x1c, 0x24, 0x14);
const LCD_FONT: f32 = 19.0;
const LINE_H: f32 = 25.0;
/// Pan step of the TRACK page's PAN item.
pub const PAN_STEP: f32 = 0.05;

// ---------------------------------------------------------------- model

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    Main,
    Loop,
    Menu,
    Track,
    /// SYSTEM MENU → MIDI MAP.
    Midi,
    /// SYSTEM MENU → MEMORY.
    Memory,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    Normal,
    /// Works, but unavailable now (e.g. RHYTHM TEMPO while the tempo is locked).
    Disabled,
    /// Not implemented yet.
    NotYet,
    /// Display only.
    Info,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub label: String,
    pub value: String,
    pub style: Style,
    /// Tooltip.
    pub hint: Option<&'static str>,
}

/// What activating an item asks the front end to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Cmd(Command),
    /// Host parameter INPUT MONITOR.
    Monitor(bool),
    /// Host parameter pan of track k.
    Pan(usize, f32),
    Popup(String),
    /// Open the import dialog for track k.
    Import(usize),
    /// Export track k as WAV.
    Export(usize),
    /// New maximum loop length, seconds (recreates the engine).
    MaxLoop(u32),
    /// Open the AUDIO SETTINGS dialog (standalone).
    AudioSettings,
    /// Open another LCD page.
    Open(Page),
    /// MIDI receive channel (0 = ALL).
    MidiChannel(u8),
    MidiReset,
    MidiClearAll,
    MidiRemove(Msg),
    /// Select MEMORY n (1–99).
    MemorySelect(u8),
    /// Confirmed MEMORY actions (see `needs_confirm`).
    MemoryLoad(u8),
    MemorySave(u8),
    MemoryClear(u8),
    MemoryExport(u8),
    MemoryImport(u8),
}

impl Action {
    /// Actions that replace something: the panel asks for a second press.
    pub fn needs_confirm(&self, c: &Ctx) -> Option<String> {
        match *self {
            Action::MemoryLoad(n) if any_audio(c.s) => Some(format!("LOAD MEMORY {n:02}? AGAIN")),
            Action::MemorySave(n) if c.memory_in_use => Some(format!("OVERWRITE {n:02}? AGAIN")),
            Action::MemoryClear(n) => Some(format!("CLEAR MEMORY {n:02}? AGAIN")),
            Action::MemoryImport(n) if c.memory_in_use => Some(format!("REPLACE {n:02}? AGAIN")),
            _ => None,
        }
    }
}

/// Front-end facts the menus show: the browser's microphone.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AudioInfo {
    /// A microphone is connected.
    pub mic: bool,
    pub mono_in: bool,
}

/// Everything the menus read.
pub struct Ctx<'a> {
    pub s: &'a Status,
    pub sel: usize,
    pub monitor: bool,
    pub pan: f32,
    pub audio: AudioInfo,
    /// MAX LOOP LENGTH setting, seconds.
    pub max_loop_s: u32,
    /// The MIDI map (MIDI MAP page).
    pub midi: &'a MidiMap,
    /// Current MEMORY slot (1–99), whether it holds a saved session, and
    /// whether MEMORY work is running.
    pub memory: u8,
    pub memory_in_use: bool,
    pub memory_busy: bool,
}

pub use crate::params::MAX_LOOP_CHOICES;

/// MEMORY slots.
pub const MEMORIES: u8 = 99;

/// Items that a later web milestone brings: the version that brings them.
/// Shown dark grey with a tooltip; activating them only says so. Remove the
/// entries as the features arrive.
pub fn not_yet(p: Page, i: usize) -> Option<&'static str> {
    match (p, i) {
        (Page::Menu, 7) => Some("0.5"),
        (Page::Menu, 6) => Some("0.6"),
        _ => None,
    }
}

/// True while any track holds or is recording audio.
pub fn any_audio(s: &Status) -> bool {
    s.tracks.iter().any(|t| {
        t.len > 0
            || matches!(
                t.state,
                TrackState::Rec | TrackState::Wait | TrackState::Dub
            )
    })
}

const MAX_LOOP_HINT: &str =
    "Longest loop a track can hold. Can be changed only while all tracks are \
     empty (clear them first). Longer loops need more memory (about 280 MB per minute at 48 kHz): \
     tablets may refuse more than 2 minutes.";

#[derive(Clone, Copy, Debug, Default)]
pub struct Lcd {
    pub page: Page,
    pub cursor: usize,
    /// Assignments in the MIDI map (MIDI MAP page length), set by the panel.
    pub midi_entries: usize,
}

impl Lcd {
    /// MENU / LOOP / TRACK buttons. MENU and LOOP close their own page.
    pub fn open(&mut self, p: Page) {
        if self.page == p && p != Page::Track {
            self.page = Page::Main;
        } else {
            self.page = p;
            self.cursor = 0;
        }
    }

    pub fn exit(&mut self) {
        self.page = Page::Main;
    }

    /// ◀ ▶: track select on the main page, cursor in the menus.
    pub fn nav(&mut self, d: i32, sel: &mut usize) {
        match self.page {
            Page::Main => *sel = wrap(*sel as i32 + d, NUM_TRACKS),
            p => self.cursor = wrap(self.cursor as i32 + d, self.count(p)),
        }
    }

    /// Items on page `p` (the MIDI MAP page grows with the map).
    pub fn count(&self, p: Page) -> usize {
        match p {
            Page::Midi => MIDI_FIXED + self.midi_entries,
            p => item_count(p),
        }
    }

    /// ENTER (d = +1) or previous value (d = −1). On the main page: open the
    /// selected track's page.
    pub fn enter(&mut self, d: i32, ctx: &Ctx) -> Vec<Action> {
        if self.page == Page::Main {
            self.open(Page::Track);
            return Vec::new();
        }
        activate(self.page, self.cursor, d, ctx)
    }
}

fn wrap(v: i32, n: usize) -> usize {
    v.rem_euclid(n as i32) as usize
}

pub fn item_count(p: Page) -> usize {
    match p {
        Page::Main => 0,
        Page::Loop => 5,
        Page::Menu => 8,
        Page::Track => 6,
        // the fixed rows; the assignments follow (see `Lcd::count`)
        Page::Midi => MIDI_FIXED,
        Page::Memory => 6,
    }
}

const LATENCY_TEST_HINT: &str = "Measures the real delay from output to input and sets LATENCY \
     COMP to it: six short beeps play and the microphone listens for them. Use the speakers \
     (on a tablet its own speaker and microphone are fine; not headphones) at a clear volume, \
     in a quiet room. All tracks and the rhythm must be stopped. Takes about 4 seconds.";
const MEMORY_HINT: &str =
    "99 memories, each with the loops of all tracks and every setting, kept in this browser.";

/// Menu rows visible at once.
pub const ROWS: usize = 6;

/// First visible row: keeps the cursor in view, two rows from the edge.
pub fn scroll_first(cursor: usize, len: usize) -> usize {
    if len <= ROWS {
        0
    } else {
        cursor.saturating_sub(2).min(len - ROWS)
    }
}

/// RX CHANNEL, RESET TO DEFAULT, CLEAR ALL.
pub const MIDI_FIXED: usize = 3;

const MIDI_ROW_HINT: &str =
    "Click: show the assignment. Right-click (or Shift-click): remove it. Assign with MIDI LEARN (right-click a control on the panel).";

pub fn title(p: Page, sel: usize) -> String {
    match p {
        Page::Main => String::new(),
        Page::Loop => "LOOP SETTINGS".into(),
        Page::Menu => "SYSTEM MENU".into(),
        Page::Track => format!("TRACK {}", sel + 1),
        Page::Midi => "MIDI MAP".into(),
        Page::Memory => "MEMORY".into(),
    }
}

fn on_off(b: bool) -> String {
    if b { "ON" } else { "OFF" }.into()
}

pub fn rec_action_text(r: RecAction) -> &'static str {
    match r {
        RecAction::RecDubPlay => "REC>DUB>PLAY",
        RecAction::RecPlayDub => "REC>PLAY>DUB",
    }
}

/// LATENCY COMP choices in menu order: AUTO, then the fixed values.
pub fn cycle_latency(l: LatencyMode, d: i32) -> LatencyMode {
    let n = LATENCY_OPTIONS_MS.len() + 1;
    let i = match l {
        LatencyMode::Auto => 0,
        LatencyMode::Ms(ms) => match LATENCY_OPTIONS_MS.iter().position(|&o| o == ms) {
            Some(p) => p + 1,
            // a measured value (LATENCY TEST): step to the nearest choice
            None => {
                let above = LATENCY_OPTIONS_MS.iter().position(|&o| o > ms);
                match (above, d > 0) {
                    (Some(p), true) => return LatencyMode::Ms(LATENCY_OPTIONS_MS[p]),
                    (Some(0), false) => return LatencyMode::Auto,
                    (Some(p), false) => return LatencyMode::Ms(LATENCY_OPTIONS_MS[p - 1]),
                    (None, true) => return LatencyMode::Auto,
                    (None, false) => {
                        return LatencyMode::Ms(LATENCY_OPTIONS_MS[LATENCY_OPTIONS_MS.len() - 1])
                    }
                }
            }
        },
    };
    match wrap(i as i32 + d, n) {
        0 => LatencyMode::Auto,
        j => LatencyMode::Ms(LATENCY_OPTIONS_MS[j - 1]),
    }
}

/// Next pan value on the 5 % grid.
pub fn step_pan(pan: f32, d: i32) -> f32 {
    (((pan + d as f32 * PAN_STEP) / PAN_STEP).round() * PAN_STEP).clamp(0.0, 1.0)
}

const IMPORT_HINT: &str =
    "Load an audio file (WAV, MP3, FLAC, OGG, M4A: what the browser can read) \
     onto this track. No master loop yet: the file's length becomes it; otherwise padded or \
     trimmed to whole loops. UNDO reverts.";
const EXPORT_HINT: &str = "Download this track as a 24-bit stereo WAV (reversed if REVERSE is on; \
     without FX, fader and pan).";

fn busy(t: TrackState) -> bool {
    matches!(t, TrackState::Rec | TrackState::Wait | TrackState::Dub)
}

pub fn items(p: Page, c: &Ctx) -> Vec<Item> {
    let mut v = items_all(p, c);
    for (i, it) in v.iter_mut().enumerate() {
        if let Some(ver) = not_yet(p, i) {
            it.style = Style::NotYet;
            it.hint = Some(match ver {
                "0.5" => "Comes in version 0.5.",
                _ => "Comes in version 0.6.",
            });
        }
    }
    v
}

fn items_all(p: Page, c: &Ctx) -> Vec<Item> {
    let s = c.s;
    let st = &s.settings;
    let it = |label: &str, value: String, style| Item {
        label: label.to_string(),
        value,
        style,
        hint: None,
    };
    match p {
        Page::Main => Vec::new(),
        Page::Loop => vec![
            it(
                "REC ACTION",
                rec_action_text(st.rec_action).into(),
                Style::Normal,
            ),
            it(
                "REC QUANTIZE",
                if st.quantize { "MEASURE" } else { "OFF" }.into(),
                Style::Normal,
            ),
            it(
                "LATENCY COMP",
                match st.latency {
                    LatencyMode::Auto => {
                        format!("AUTO ({}ms)", ms(s.latency_samples as f64, s.sample_rate))
                    }
                    LatencyMode::Ms(v) => format!("{v} ms"),
                },
                Style::Normal,
            ),
            Item {
                hint: Some(LATENCY_TEST_HINT),
                ..it(
                    "LATENCY TEST",
                    if s.latency_test {
                        "LISTENING"
                    } else {
                        "START"
                    }
                    .into(),
                    Style::Normal,
                )
            },
            it("LOOP LENGTH", loop_length_text(s), Style::Info),
        ],
        Page::Menu => vec![
            it("INPUT MONITOR", on_off(c.monitor), Style::Normal),
            Item {
                hint: Some(
                    "The browser's microphone input (allowed at POWER ON). \
                     The device is chosen in AUDIO SETTINGS.",
                ),
                ..it(
                    "MICROPHONE",
                    audio_in_text(s.sample_rate, c.audio),
                    Style::Info,
                )
            },
            it(
                "RHYTHM PATTERN",
                PATTERNS[st.pattern as usize % PATTERNS.len()].name.into(),
                Style::Normal,
            ),
            Item {
                hint: s.tempo_locked.then_some(
                    "TEMPO LOCKED: the tempo follows the loop. Clear all tracks to change it.",
                ),
                ..it(
                    "RHYTHM TEMPO",
                    format!("{:.1}", s.tempo),
                    if s.tempo_locked {
                        Style::Disabled
                    } else {
                        Style::Normal
                    },
                )
            },
            Item {
                hint: Some(MAX_LOOP_HINT),
                ..it(
                    "MAX LOOP LENGTH",
                    max_loop_text(c.max_loop_s),
                    if any_audio(s) {
                        Style::Disabled
                    } else {
                        Style::Normal
                    },
                )
            },
            Item {
                hint: Some("Microphone and output devices, mono / stereo input."),
                ..it("AUDIO SETTINGS...", String::new(), Style::Normal)
            },
            Item {
                hint: Some(
                    "MIDI control: notes and CCs assigned to looper actions (defaults for the MK3 pads in \
                     Keyboard mode). Right-click (long-press) a panel control for MIDI LEARN.",
                ),
                ..it(
                    "MIDI MAP...",
                    format!("{} ASSIGNED", c.midi.entries.len()),
                    Style::Normal,
                )
            },
            Item {
                hint: Some(MEMORY_HINT),
                ..it("MEMORY...", format!("{:02}", c.memory), Style::Normal)
            },
        ],
        Page::Track => {
            let ts = st.tracks[c.sel];
            vec![
                it("REVERSE", on_off(ts.reverse), Style::Normal),
                it("ONE SHOT", on_off(ts.one_shot), Style::Normal),
                it("TRACK FX", on_off(ts.fx), Style::Normal),
                it("PAN", pan_text(c.pan), Style::Normal),
                Item {
                    hint: Some(IMPORT_HINT),
                    ..it(
                        "IMPORT AUDIO...",
                        String::new(),
                        if busy(s.tracks[c.sel].state) {
                            Style::Disabled
                        } else {
                            Style::Normal
                        },
                    )
                },
                Item {
                    hint: Some(EXPORT_HINT),
                    ..it(
                        "EXPORT WAV",
                        if s.tracks[c.sel].len > 0 {
                            String::new()
                        } else {
                            "(EMPTY)".into()
                        },
                        if s.tracks[c.sel].len > 0 {
                            Style::Normal
                        } else {
                            Style::Disabled
                        },
                    )
                },
            ]
        }
        Page::Midi => {
            let mut v = vec![
                it(
                    "RX CHANNEL",
                    if c.midi.channel == 0 {
                        "ALL".into()
                    } else {
                        c.midi.channel.to_string()
                    },
                    Style::Normal,
                ),
                it("RESET TO DEFAULT", String::new(), Style::Normal),
                it("CLEAR ALL", String::new(), Style::Normal),
            ];
            v.extend(c.midi.sorted().into_iter().map(|e| Item {
                hint: Some(MIDI_ROW_HINT),
                ..it(&e.msg.label(), e.target.label(), Style::Normal)
            }));
            v
        }
        Page::Memory => {
            let used = c.memory_in_use;
            // (web: EXPORT / IMPORT MEMORY use .zip files)
            let avail = |ok: bool| {
                if c.memory_busy {
                    Style::Disabled
                } else if ok {
                    Style::Normal
                } else {
                    Style::Disabled
                }
            };
            let busy_or = |v: &str| {
                if c.memory_busy {
                    "BUSY".to_string()
                } else {
                    v.to_string()
                }
            };
            vec![
                Item {
                    hint: Some(MEMORY_HINT),
                    ..it(
                        &format!("MEMORY {:02}", c.memory),
                        if used { "SAVED" } else { "EMPTY" }.into(),
                        Style::Normal,
                    )
                },
                Item {
                    hint: Some("Replaces all tracks and settings with this memory (all stopped)."),
                    ..it("LOAD", busy_or(""), avail(used))
                },
                Item {
                    hint: Some("Saves the loops of all tracks and every setting into this memory."),
                    ..it("SAVE", busy_or(""), avail(true))
                },
                it("CLEAR", busy_or(""), avail(used)),
                Item {
                    hint: Some("Saves this memory as a .zip file (to keep or share it)."),
                    ..it("EXPORT MEMORY...", busy_or(""), avail(used))
                },
                Item {
                    hint: Some(
                        "Loads a memory .zip file (settings.json + track WAVs) into this memory.",
                    ),
                    ..it("IMPORT MEMORY...", busy_or(""), avail(true))
                },
            ]
        }
    }
}

/// Activate item `i` of page `p` with direction `d` (+1 next, −1 previous).
pub fn activate(p: Page, i: usize, d: i32, c: &Ctx) -> Vec<Action> {
    if let Some(ver) = not_yet(p, i) {
        return vec![Action::Popup(format!("COMING IN {ver}"))];
    }
    let s = c.s;
    let st = &s.settings;
    let k = c.sel as u8;
    let cmd = |c| vec![Action::Cmd(c)];
    match (p, i) {
        (Page::Loop, 0) => cmd(Command::SetRecAction(match st.rec_action {
            RecAction::RecDubPlay => RecAction::RecPlayDub,
            RecAction::RecPlayDub => RecAction::RecDubPlay,
        })),
        (Page::Loop, 1) => cmd(Command::SetQuantize(!st.quantize)),
        (Page::Loop, 2) => cmd(Command::SetLatency(cycle_latency(st.latency, d))),
        (Page::Loop, 3) => cmd(Command::LatencyTest),
        (Page::Menu, 7) => vec![Action::Open(Page::Memory)],
        (Page::Memory, _) if c.memory_busy && i > 0 => {
            vec![Action::Popup("MEMORY BUSY, WAIT".into())]
        }
        (Page::Memory, 0) => vec![Action::MemorySelect(
            wrap(c.memory as i32 - 1 + d, MEMORIES as usize) as u8 + 1,
        )],
        (Page::Memory, 1) if !c.memory_in_use => {
            vec![Action::Popup(format!("MEMORY {:02} EMPTY", c.memory))]
        }
        (Page::Memory, 1) => vec![Action::MemoryLoad(c.memory)],
        (Page::Memory, 2) => vec![Action::MemorySave(c.memory)],
        (Page::Memory, 3 | 4) if !c.memory_in_use => {
            vec![Action::Popup(format!("MEMORY {:02} EMPTY", c.memory))]
        }
        (Page::Memory, 3) => vec![Action::MemoryClear(c.memory)],
        (Page::Memory, 4) => vec![Action::MemoryExport(c.memory)],
        (Page::Memory, 5) => vec![Action::MemoryImport(c.memory)],
        (Page::Menu, 0) => vec![Action::Monitor(!c.monitor)],
        (Page::Menu, 2) => {
            let n = PATTERNS.len();
            let p = wrap(st.pattern as i32 + d, n);
            vec![
                Action::Cmd(Command::SetPattern(p as u8)),
                Action::Popup(format!("RHYTHM: {}", PATTERNS[p].name)),
            ]
        }
        // When locked the engine refuses and the LCD shows TEMPO LOCKED.
        (Page::Menu, 3) => cmd(Command::SetTempo(st.tempo + d as f64)),
        (Page::Menu, 1 | 5) => vec![Action::AudioSettings],
        (Page::Menu, 4) => {
            if any_audio(s) {
                vec![Action::Popup("CLEAR ALL TRACKS FIRST".into())]
            } else {
                let i = MAX_LOOP_CHOICES
                    .iter()
                    .position(|&v| v == c.max_loop_s)
                    .unwrap_or(1);
                vec![Action::MaxLoop(
                    MAX_LOOP_CHOICES[wrap(i as i32 + d, MAX_LOOP_CHOICES.len())],
                )]
            }
        }
        (Page::Track, 0) => cmd(Command::SetTrackReverse(k, !st.tracks[c.sel].reverse)),
        (Page::Track, 1) => cmd(Command::SetTrackOneShot(k, !st.tracks[c.sel].one_shot)),
        (Page::Track, 2) => cmd(Command::SetTrackFx(k, !st.tracks[c.sel].fx)),
        (Page::Track, 3) => vec![Action::Pan(c.sel, step_pan(c.pan, d))],
        (Page::Track, 4) => {
            if busy(s.tracks[c.sel].state) {
                vec![Action::Popup(format!("TRACK {} BUSY", c.sel + 1))]
            } else {
                vec![Action::Import(c.sel)]
            }
        }
        (Page::Menu, 6) => vec![Action::Open(Page::Midi)],
        (Page::Midi, 0) => vec![Action::MidiChannel(
            wrap(c.midi.channel as i32 + d, 17) as u8
        )],
        (Page::Midi, 1) => vec![Action::MidiReset],
        (Page::Midi, 2) => vec![Action::MidiClearAll],
        (Page::Midi, i) => match c.midi.sorted().get(i - MIDI_FIXED) {
            Some(e) if d < 0 => vec![Action::MidiRemove(e.msg)],
            Some(e) => vec![Action::Popup(format!(
                "{} > {}",
                e.msg.label(),
                e.target.label()
            ))],
            None => Vec::new(),
        },
        (Page::Track, 5) => {
            if s.tracks[c.sel].len > 0 {
                vec![Action::Export(c.sel)]
            } else {
                vec![Action::Popup(format!("TRACK {} EMPTY", c.sel + 1))]
            }
        }
        _ => Vec::new(),
    }
}

fn ms(samples: f64, sr: f64) -> i64 {
    (samples / sr * 1000.0).round() as i64
}

pub fn loop_length_text(s: &Status) -> String {
    if s.master.len > 0 {
        format!(
            "{:.2}s / {} BAR",
            s.master.len as f64 / s.sample_rate,
            s.bars
        )
    } else {
        "-".into()
    }
}

pub fn audio_in_text(sr: f64, a: AudioInfo) -> String {
    if !a.mic {
        return "OFF".into();
    }
    let k = sr / 1000.0;
    let rate = if (k - k.round()).abs() < 0.05 {
        format!("{}k", k.round())
    } else {
        format!("{k:.1}k")
    };
    format!("{} {rate}", if a.mono_in { "MONO" } else { "STEREO" })
}

/// MAX LOOP LENGTH as shown in the menu.
pub fn max_loop_text(secs: u32) -> String {
    if secs.is_multiple_of(60) {
        format!("{} MIN", secs / 60)
    } else {
        format!("{secs} S")
    }
}

/// The value under a big FX knob, in the effect's own units.
pub fn fx_amount_text(t: FxType, v: f32) -> String {
    match t {
        FxType::Transpose => {
            let n = ((v - 0.5) * 24.0).round() as i32;
            if n > 0 {
                format!("+{n} st")
            } else {
                format!("{n} st")
            }
        }
        FxType::WahWah => format!("PEDAL {}%", (v * 100.0).round() as i32),
        _ => format!("{}%", (v * 100.0).round() as i32),
    }
}

/// MEAS / BEAT of the main page ("--/--", "-" without a master loop).
pub fn meas_beat(s: &Status) -> (String, String) {
    let m = s.master;
    if m.len == 0 {
        return ("--/--".into(), "-".into());
    }
    let pos = emod(s.frame - m.anchor, m.len as i64) as f64 / m.len as f64;
    let b = (pos * 4.0 * s.bars as f64).floor() as u32;
    (
        format!("{:02}/{:02}", b / 4 + 1, s.bars),
        format!("{}", b % 4 + 1),
    )
}

/// Position 0..1 within the current beat (TAP TEMPO LED).
pub fn beat_phase(s: &Status) -> f64 {
    let m = s.master;
    if m.len > 0 {
        let beat = m.len as f64 / (4.0 * s.bars.max(1) as f64);
        emod(s.frame - m.anchor, m.len as i64) as f64 % beat / beat
    } else {
        let beat = 60.0 / s.tempo.max(1.0) * s.sample_rate;
        (s.frame as f64 % beat) / beat
    }
}

pub fn state_letter(t: TrackState) -> &'static str {
    match t {
        TrackState::Empty => "",
        TrackState::Wait => "W",
        TrackState::Rec => "R",
        TrackState::Dub => "D",
        TrackState::Play => "P",
        TrackState::Stop => "S",
    }
}

pub fn pan_label(sel: usize, pan: f32) -> String {
    format!("PAN{} {}", sel + 1, pan_text(pan))
}

// ---------------------------------------------------------------- painting

/// What the LCD needs besides the model.
pub struct View<'a> {
    pub ctx: Ctx<'a>,
    pub popup: Option<String>,
    /// IN / OUT meter values with fall-off, and the time of the last update.
    pub meters: &'a mut (f32, f32, Option<Instant>),
    pub rhy_level: f32,
    pub in_level: f32,
}

/// Paints the LCD (bezel + glass) in `rect` and handles clicks on menu items.
/// Returns the actions requested by clicks / wheel on items.
pub fn draw(ui: &mut egui::Ui, rect: Rect, lcd: &mut Lcd, v: View) -> Vec<Action> {
    let s = v.ctx.s;
    let mut out = Vec::new();
    // peak meters with a ~20 dB/s fall-off (status peaks are per audio block)
    let now = Instant::now();
    let dt = v
        .meters
        .2
        .map_or(0.0, |t| now.duration_since(t).as_secs_f32());
    let fall = 10f32.powf(-dt);
    v.meters.0 = (v.meters.0 * fall).max(s.in_peak);
    v.meters.1 = (v.meters.1 * fall).max(s.out_peak);
    v.meters.2 = Some(now);

    let p = ui.painter().clone();
    p.add(raised_shapes(
        rect,
        9.0,
        Color32::from_rgb(0x34, 0x36, 0x3c),
        Color32::from_rgb(0x15, 0x16, 0x19),
    ));
    let g = rect.shrink(8.0);
    p.rect_filled(g, 4.0, LCD_BG);
    p.add(gradient_shape(
        g.shrink(1.0),
        Color32::from_white_alpha(28),
        Color32::TRANSPARENT,
    ));
    p.line_segment(
        [
            g.left_top() + Vec2::new(3.0, 1.0),
            g.right_top() + Vec2::new(-3.0, 1.0),
        ],
        Stroke::new(2.0f32, Color32::from_black_alpha(90)),
    );
    p.line_segment(
        [
            g.left_top() + Vec2::new(1.0, 3.0),
            g.left_bottom() + Vec2::new(1.0, -3.0),
        ],
        Stroke::new(1.5f32, Color32::from_black_alpha(60)),
    );
    let a = g.shrink2(Vec2::new(16.0, 10.0));
    let font = FontId::monospace(LCD_FONT);
    let fg = LCD_FG;
    let text = |pos: egui::Pos2, align: egui::Align2, t: &str, c: Color32| {
        p.text(pos, align, t, font.clone(), c);
    };
    let line_y = |i: usize| a.top() + LINE_H * (i as f32 + 0.5);
    let rule = |y: f32| {
        p.line_segment(
            [egui::pos2(a.left(), y), egui::pos2(a.right(), y)],
            Stroke::new(2.0f32, fg),
        )
    };

    if lcd.page == Page::Main {
        // header: MEMORY / tempo / pattern (+ ▶ while the rhythm runs)
        let y = line_y(0);
        text(
            egui::pos2(a.left(), y),
            egui::Align2::LEFT_CENTER,
            &format!("MEMORY {:02}", v.ctx.memory),
            fg,
        );
        text(
            egui::pos2(a.center().x, y),
            egui::Align2::CENTER_CENTER,
            &if s.grid {
                format!("♩={:.1} SYNC", s.tempo)
            } else {
                format!("♩={:.1}", s.tempo)
            },
            fg,
        );
        let pat = PATTERNS[s.settings.pattern as usize % PATTERNS.len()].name;
        let right = if s.rhythm_on {
            a.right() - 16.0
        } else {
            a.right()
        };
        text(egui::pos2(right, y), egui::Align2::RIGHT_CENTER, pat, fg);
        if s.rhythm_on {
            let c = egui::pos2(a.right() - 5.0, y);
            p.add(egui::Shape::convex_polygon(
                vec![
                    c + Vec2::new(5.0, 0.0),
                    c + Vec2::new(-4.0, -6.0),
                    c + Vec2::new(-4.0, 6.0),
                ],
                fg,
                Stroke::NONE,
            ));
        }
        rule(a.top() + LINE_H + 1.0);
        // track boxes
        let top = a.top() + LINE_H + 6.0;
        let bw = (a.width() - 5.0 * 8.0) / NUM_TRACKS as f32;
        for (k, t) in s.tracks.iter().enumerate() {
            let st = t.state;
            let r = Rect::from_min_size(
                egui::pos2(a.left() + k as f32 * (bw + 8.0), top),
                Vec2::new(bw, LINE_H),
            );
            let inv = matches!(st, TrackState::Rec | TrackState::Dub | TrackState::Play)
                || (k == v.ctx.sel && st == TrackState::Empty);
            if inv {
                p.rect_filled(r, 1.0, fg);
            }
            let w = if k == v.ctx.sel { 3.0f32 } else { 1.5f32 };
            p.rect_stroke(r, 1.0, Stroke::new(w, fg), egui::StrokeKind::Inside);
            let t = format!("{} {}", k + 1, state_letter(st));
            text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                t.trim_end(),
                if inv { LCD_BG } else { fg },
            );
        }
        // master loop position bar
        let by = top + LINE_H + 8.0;
        let bar = Rect::from_min_size(egui::pos2(a.left(), by), Vec2::new(a.width(), 12.0));
        p.rect_stroke(bar, 1.0, Stroke::new(1.5f32, fg), egui::StrokeKind::Inside);
        if s.master.len > 0 {
            let f =
                emod(s.frame - s.master.anchor, s.master.len as i64) as f32 / s.master.len as f32;
            let mut b = bar.shrink(3.0);
            b.set_width(b.width() * f.clamp(0.0, 1.0));
            p.rect_filled(b, 0.0, fg);
        }
        // MEAS / BEAT, input FX
        let y = by + 12.0 + LINE_H * 0.5 + 6.0;
        let (meas, beat) = meas_beat(s);
        text(
            egui::pos2(a.left(), y),
            egui::Align2::LEFT_CENTER,
            &format!("MEAS {meas}  BEAT {beat}"),
            fg,
        );
        let ifx = &s.settings.input_fx;
        if ifx.on {
            text(
                egui::pos2(a.right(), y),
                egui::Align2::RIGHT_CENTER,
                &format!("IFX:{}", ifx.types[ifx.bank as usize].name()),
                fg,
            );
        }
        // meters, latency
        let y = y + LINE_H;
        let mut x = a.left();
        for (name, m) in [("IN", v.meters.0), ("OUT", v.meters.1)] {
            text(egui::pos2(x, y), egui::Align2::LEFT_CENTER, name, fg);
            let mr = Rect::from_min_size(egui::pos2(x + 44.0, y - 7.0), Vec2::new(136.0, 14.0));
            meter(&p, mr, m);
            x = mr.right() + 22.0;
        }
        let lat = p.text(
            egui::pos2(a.right(), y),
            egui::Align2::RIGHT_CENTER,
            format!("LAT {}ms", ms(s.latency_samples as f64, s.sample_rate)),
            font.clone(),
            fg,
        );
        // input monitor indicator (inverted while on)
        let mr = Rect::from_center_size(
            egui::pos2(lat.left() - 34.0, y),
            Vec2::new(46.0, LINE_H - 4.0),
        );
        if v.ctx.monitor {
            p.rect_filled(mr, 1.0, fg);
            text(mr.center(), egui::Align2::CENTER_CENTER, "MON", LCD_BG);
        } else {
            let dim = fg.gamma_multiply(0.35);
            p.rect_stroke(mr, 1.0, Stroke::new(1.0f32, dim), egui::StrokeKind::Inside);
            text(mr.center(), egui::Align2::CENTER_CENTER, "MON", dim);
        }
        // knob labels of the middle row
        let y = a.bottom() - LINE_H * 0.5;
        rule(a.bottom() - LINE_H - 1.0);
        let labels = [
            "TEMPO".to_string(),
            format!("RHY.LV {}", (v.rhy_level * 100.0).round() as i32),
            format!("IN.LV {}", (v.in_level * 100.0).round() as i32),
            pan_label(v.ctx.sel, v.ctx.pan),
        ];
        let cw = a.width() / 4.0;
        for (i, l) in labels.iter().enumerate() {
            text(
                egui::pos2(a.left() + cw * (i as f32 + 0.5), y),
                egui::Align2::CENTER_CENTER,
                l,
                fg,
            );
        }
    } else {
        let y = line_y(0);
        text(
            egui::pos2(a.left(), y),
            egui::Align2::LEFT_CENTER,
            &title(lcd.page, v.ctx.sel),
            fg,
        );
        // "◀▶ MOVE  ENTER SET" (triangles painted: not in every font)
        let hint = p.text(
            egui::pos2(a.right(), y),
            egui::Align2::RIGHT_CENTER,
            "MOVE  ENTER SET",
            font.clone(),
            fg,
        );
        for (i, s) in [(0.0, -1.0f32), (1.0, 1.0)] {
            let c = egui::pos2(hint.left() - 34.0 + i * 15.0, y);
            p.add(egui::Shape::convex_polygon(
                vec![
                    c + Vec2::new(s * 5.0, 0.0),
                    c + Vec2::new(-s * 4.0, -6.0),
                    c + Vec2::new(-s * 4.0, 6.0),
                ],
                fg,
                Stroke::NONE,
            ));
        }
        rule(a.top() + LINE_H + 1.0);
        let its = items(lcd.page, &v.ctx);
        lcd.cursor = lcd.cursor.min(its.len().saturating_sub(1));
        // six rows visible; longer pages scroll with the cursor
        let ih = ((a.height() - LINE_H - 6.0) / ROWS as f32).min(LINE_H + 2.0);
        let first = scroll_first(lcd.cursor, its.len());
        let rows_top = a.top() + LINE_H + 6.0;
        if first > 0 || first + ROWS < its.len() {
            let x = a.right() + 13.0;
            for (up, show) in [(true, first > 0), (false, first + ROWS < its.len())] {
                if show {
                    let y = if up {
                        rows_top + 6.0
                    } else {
                        rows_top + ROWS as f32 * ih - 6.0
                    };
                    let s = if up { -1.0 } else { 1.0 };
                    p.add(egui::Shape::convex_polygon(
                        vec![
                            egui::pos2(x, y + s * 4.0),
                            egui::pos2(x - 4.0, y - s * 3.0),
                            egui::pos2(x + 4.0, y - s * 3.0),
                        ],
                        fg,
                        Stroke::NONE,
                    ));
                }
            }
        }
        for (i, it) in its.iter().enumerate().skip(first).take(ROWS) {
            let r = Rect::from_min_size(
                egui::pos2(a.left() - 6.0, rows_top + (i - first) as f32 * ih),
                Vec2::new(a.width() + 12.0, ih - 1.0),
            );
            let id = ui.id().with(("lcd-item", lcd.page as u8, i));
            let mut resp = ui.interact(r, id, Sense::click());
            if let Some(h) = it.hint {
                resp = resp.on_hover_text(h);
            }
            let sel = i == lcd.cursor;
            let ink = match it.style {
                Style::Normal | Style::Info => fg,
                Style::Disabled => fg.gamma_multiply(0.45),
                Style::NotYet => fg.gamma_multiply(0.22),
            };
            if sel {
                p.rect_filled(r, 1.0, ink);
            } else if resp.hovered() {
                p.rect_stroke(
                    r,
                    1.0,
                    Stroke::new(1.0f32, fg.gamma_multiply(0.5)),
                    egui::StrokeKind::Inside,
                );
            }
            let c = if sel { LCD_BG } else { ink };
            text(
                egui::pos2(a.left(), r.center().y),
                egui::Align2::LEFT_CENTER,
                &it.label,
                c,
            );
            text(
                egui::pos2(a.right(), r.center().y),
                egui::Align2::RIGHT_CENTER,
                &it.value,
                c,
            );
            let shift = ui.input(|i| i.modifiers.shift);
            let mut d = 0;
            if resp.clicked() {
                d = if shift { -1 } else { 1 };
            } else if resp.secondary_clicked() {
                d = -1;
            } else {
                let w = crate::widgets::wheel_steps(ui, &resp);
                if w != 0 && lcd.page == Page::Midi {
                    // the wheel scrolls the MIDI MAP list (never removes)
                    lcd.cursor = (lcd.cursor as i32 - w).clamp(0, its.len() as i32 - 1) as usize;
                } else {
                    d += w;
                }
            }
            if d != 0 {
                lcd.cursor = i;
                out.extend(activate(lcd.page, i, d, &v.ctx));
            }
        }
    }
    // pop-up: inverted box in the middle of the glass
    if let Some(msg) = v.popup {
        let w = (msg.chars().count() as f32 * LCD_FONT * 0.62 + 40.0).min(g.width() - 40.0);
        let r =
            Rect::from_center_size(g.center(), Vec2::new(w.max(g.width() * 0.6), LINE_H + 18.0));
        p.rect_filled(r, 3.0, fg);
        text(r.center(), egui::Align2::CENTER_CENTER, &msg, LCD_BG);
    }
    out
}

/// Horizontal LCD-style level bar: −48 … 0 dBFS, segments, red near clipping.
fn meter(p: &egui::Painter, rect: Rect, v: f32) {
    p.rect_stroke(
        rect,
        1.0,
        Stroke::new(1.0f32, LCD_FG.gamma_multiply(0.6)),
        egui::StrokeKind::Inside,
    );
    let db = 20.0 * v.max(1e-6).log10();
    let f = ((db + 48.0) / 48.0).clamp(0.0, 1.0);
    let segs = 20;
    let on = (f * segs as f32).round() as usize;
    let w = (rect.width() - 4.0) / segs as f32;
    for i in 0..on {
        let x = rect.left() + 2.0 + i as f32 * w;
        let r = Rect::from_min_size(
            egui::pos2(x, rect.top() + 2.0),
            Vec2::new(w - 1.5, rect.height() - 4.0),
        );
        let col = if i >= segs - 2 {
            Color32::from_rgb(0xb0, 0x20, 0x10)
        } else {
            LCD_FG
        };
        p.rect_filled(r, 0.0, col);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use loop_gizmo_core::{AudioIo, Engine, EngineConfig};

    fn status() -> Status {
        let (mut e, mut c) = Engine::new(EngineConfig {
            sample_rate: 48_000.0,
            max_loop_seconds: 2.0,
            ..Default::default()
        });
        let z = vec![0.0f32; 64];
        let (mut ol, mut or) = (vec![0.0f32; 64], vec![0.0f32; 64]);
        e.process(
            &mut AudioIo {
                in_l: &z,
                in_r: &z,
                out_l: &mut ol,
                out_r: &mut or,
                aux: None,
            },
            &[],
        );
        *c.poll().expect("status")
    }

    fn ctx(s: &Status) -> Ctx<'_> {
        Ctx {
            s,
            sel: 2,
            monitor: false,
            pan: 0.5,
            audio: AudioInfo {
                mic: true,
                mono_in: true,
            },
            max_loop_s: 120,
            midi: Box::leak(Box::default()),
            memory: 1,
            memory_in_use: false,
            memory_busy: false,
        }
    }

    #[test]
    fn memory_page() {
        let s = status();
        let mut c = ctx(&s);
        assert_eq!(
            activate(Page::Menu, 7, 1, &c),
            vec![Action::Popup("COMING IN 0.5".into())],
            "MEMORY arrives in 0.5 (then: Open(Page::Memory))"
        );
        assert_eq!(items(Page::Memory, &c).len(), item_count(Page::Memory));
        assert_eq!(
            activate(Page::Memory, 0, -1, &c),
            vec![Action::MemorySelect(99)]
        );
        assert_eq!(
            activate(Page::Memory, 0, 1, &c),
            vec![Action::MemorySelect(2)]
        );
        // empty slot: nothing to load
        assert!(matches!(
            activate(Page::Memory, 1, 1, &c)[0],
            Action::Popup(_)
        ));
        assert_eq!(
            activate(Page::Memory, 2, 1, &c),
            vec![Action::MemorySave(1)]
        );
        assert!(Action::MemorySave(1).needs_confirm(&c).is_none());
        c.memory_in_use = true;
        assert_eq!(
            activate(Page::Memory, 1, 1, &c),
            vec![Action::MemoryLoad(1)]
        );
        assert!(Action::MemorySave(1).needs_confirm(&c).is_some());
        assert!(Action::MemoryClear(1).needs_confirm(&c).is_some());
        c.memory_busy = true;
        assert!(matches!(
            activate(Page::Memory, 2, 1, &c)[0],
            Action::Popup(_)
        ));
    }

    #[test]
    fn midi_page_lists_entries_and_scrolls() {
        let s = status();
        let c = ctx(&s);
        assert_eq!(
            activate(Page::Menu, 6, 1, &c),
            vec![Action::Popup("COMING IN 0.6".into())],
            "MIDI arrives in 0.6 (then: Open(Page::Midi))"
        );
        let it = items(Page::Midi, &c);
        assert_eq!(it.len(), MIDI_FIXED + c.midi.entries.len());
        assert_eq!(it[0].value, "ALL");
        assert_eq!(activate(Page::Midi, 0, 1, &c), vec![Action::MidiChannel(1)]);
        assert_eq!(
            activate(Page::Midi, 0, -1, &c),
            vec![Action::MidiChannel(16)]
        );
        assert_eq!(activate(Page::Midi, 1, 1, &c), vec![Action::MidiReset]);
        let first = c.midi.sorted()[0].msg;
        assert_eq!(
            activate(Page::Midi, MIDI_FIXED, -1, &c),
            vec![Action::MidiRemove(first)]
        );
        assert_eq!(scroll_first(0, 40), 0);
        assert_eq!(scroll_first(10, 40), 8);
        assert_eq!(scroll_first(39, 40), 34);
        assert_eq!(scroll_first(5, 6), 0);
    }

    #[test]
    fn pages_open_close_and_navigate() {
        let mut l = Lcd::default();
        let mut sel = 0;
        l.nav(-1, &mut sel);
        assert_eq!(sel, 5, "main page: ◀ selects the previous track");
        l.open(Page::Menu);
        assert_eq!(l.page, Page::Menu);
        l.nav(-1, &mut sel);
        assert_eq!((l.cursor, sel), (item_count(Page::Menu) - 1, 5));
        l.open(Page::Menu);
        assert_eq!(l.page, Page::Main, "MENU again closes the page");
        l.open(Page::Track);
        l.open(Page::Track);
        assert_eq!(l.page, Page::Track, "TRACK stays open");
        l.exit();
        let s = status();
        assert!(l.enter(1, &ctx(&s)).is_empty());
        assert_eq!(
            l.page,
            Page::Track,
            "ENTER on the main page opens the track page"
        );
    }

    #[test]
    fn every_page_lists_its_items() {
        let s = status();
        let c = ctx(&s);
        for p in [Page::Loop, Page::Menu, Page::Track] {
            assert_eq!(items(p, &c).len(), item_count(p));
        }
        let m = items(Page::Menu, &c);
        assert_eq!(m[1].label, "MICROPHONE");
        assert_eq!(m[1].value, "MONO 48k");
        let t = items(Page::Track, &c);
        assert_eq!(t[4].style, Style::Normal);
        assert_eq!(
            (t[5].value.as_str(), t[5].style),
            ("(EMPTY)", Style::Disabled)
        );
        assert_eq!(m[4].value, "2 MIN");
        assert_eq!(max_loop_text(30), "30 S");
        assert_eq!(m[6].style, Style::NotYet);
        assert_eq!(m[0].style, Style::Normal);
        assert_eq!(items(Page::Loop, &c).len(), 5, "no SYNC in the browser");
        assert_eq!(
            activate(Page::Loop, 3, 1, &c)[0],
            Action::Cmd(Command::LatencyTest)
        );
        assert_eq!(title(Page::Track, 2), "TRACK 3");
    }

    #[test]
    fn latency_cycles_both_ways() {
        assert_eq!(cycle_latency(LatencyMode::Auto, 1), LatencyMode::Ms(0));
        assert_eq!(cycle_latency(LatencyMode::Auto, -1), LatencyMode::Ms(300));
        assert_eq!(cycle_latency(LatencyMode::Ms(300), 1), LatencyMode::Auto);
        assert_eq!(cycle_latency(LatencyMode::Ms(5), -1), LatencyMode::Ms(0));
        assert_eq!(cycle_latency(LatencyMode::Ms(37), 1), LatencyMode::Ms(40));
        assert_eq!(cycle_latency(LatencyMode::Ms(37), -1), LatencyMode::Ms(30));
        assert_eq!(cycle_latency(LatencyMode::Ms(112), 1), LatencyMode::Ms(120));
        assert_eq!(cycle_latency(LatencyMode::Ms(340), 1), LatencyMode::Auto);
    }

    #[test]
    fn pan_steps_on_a_five_percent_grid() {
        assert!((step_pan(0.5, 1) - 0.55).abs() < 1e-6);
        assert!((step_pan(0.53, -1) - 0.5).abs() < 1e-6);
        assert_eq!(step_pan(1.0, 1), 1.0);
        assert_eq!(step_pan(0.0, -1), 0.0);
    }

    #[test]
    fn activations_send_the_right_commands() {
        let s = status();
        let c = ctx(&s);
        assert_eq!(
            activate(Page::Track, 0, 1, &c),
            vec![Action::Cmd(Command::SetTrackReverse(2, true))]
        );
        assert_eq!(activate(Page::Menu, 0, 1, &c), vec![Action::Monitor(true)]);
        assert_eq!(
            activate(Page::Menu, 2, -1, &c)[0],
            Action::Cmd(Command::SetPattern(PATTERNS.len() as u8 - 1))
        );
        assert_eq!(
            activate(Page::Menu, 1, 1, &c),
            vec![Action::AudioSettings],
            "MICROPHONE opens AUDIO SETTINGS"
        );
        assert_eq!(activate(Page::Menu, 5, 1, &c), vec![Action::AudioSettings]);
        assert!(matches!(
            activate(Page::Track, 5, 1, &c)[0],
            Action::Popup(_)
        ));
        assert_eq!(activate(Page::Track, 4, 1, &c), vec![Action::Import(2)]);
        assert_eq!(activate(Page::Menu, 4, 1, &c), vec![Action::MaxLoop(180)]);
        assert_eq!(activate(Page::Menu, 4, -1, &c), vec![Action::MaxLoop(60)]);
        let short = Ctx {
            max_loop_s: 30,
            ..ctx(&s)
        };
        assert_eq!(
            activate(Page::Menu, 4, -1, &short),
            vec![Action::MaxLoop(300)]
        );
        assert_eq!(items(Page::Menu, &short)[4].value, "30 S");
    }

    #[test]
    fn formats() {
        assert_eq!(fx_amount_text(FxType::Transpose, 0.5), "0 st");
        assert_eq!(fx_amount_text(FxType::Transpose, 1.0), "+12 st");
        assert_eq!(fx_amount_text(FxType::Transpose, 0.0), "-12 st");
        assert_eq!(fx_amount_text(FxType::WahWah, 0.4), "PEDAL 40%");
        assert_eq!(fx_amount_text(FxType::Reverb, 0.555), "56%");
        let s = status();
        assert_eq!(meas_beat(&s), ("--/--".to_string(), "-".to_string()));
        assert_eq!(
            audio_in_text(
                44_100.0,
                AudioInfo {
                    mic: true,
                    mono_in: false,
                }
            ),
            "STEREO 44.1k"
        );
        assert_eq!(audio_in_text(48_000.0, AudioInfo::default()), "OFF");
    }
}
