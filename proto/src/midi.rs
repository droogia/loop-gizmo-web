//! Ported from loop-gizmo-app `plugin/src/midi.rs` at commit 8a65d837 (app 1.0), unchanged.
//!
//! MIDI control (milestone 6): notes and CCs mapped to looper actions, like
//! the RC-505mkII's ASSIGN (SOURCE = MIDI CC / note, TARGET = action), plus
//! MIDI LEARN from the panel.
//!
//! a) [`MidiMap`] — the user's map (serde, saved with the project / the
//!    standalone state). Default: the owner's MK3 pad layout (Keyboard mode,
//!    root C3 = notes 60–75) and CC 20–31 / 80–95 / 102–112.
//! b) [`MapTable`] — the same as two fixed 128-entry tables, `Copy`, sent to
//!    the audio thread through a queue (no locks there).
//! c) [`Mapper`] — audio thread: turns MIDI into engine commands (sample
//!    accurate), handles hold-to-clear and toggles, and reports what it saw to
//!    the GUI ([`Seen`]: LCD feedback, MIDI LEARN, mirroring values into the
//!    host parameters).
//!
//! Buttons act on note-on or CC ≥ 64 (RC "MOMENT"); on/off targets switch at
//! each press (RC "TOGGLE"); continuous targets take CC 0–127.

use loop_gizmo_core::{Command, Settings, TimedCommand, NUM_TRACKS};
use serde::{Deserialize, Serialize};

/// A MIDI source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Msg {
    Note(u8),
    Cc(u8),
}

impl Msg {
    /// "NOTE 60 (C3)" / "CC 20" (Maschine / Yamaha naming: 60 = C3).
    pub fn label(self) -> String {
        match self {
            Msg::Note(n) => format!("NOTE {n} ({})", note_name(n)),
            Msg::Cc(c) => format!("CC {c}"),
        }
    }
}

pub fn note_name(n: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", NAMES[n as usize % 12], n as i32 / 12 - 2)
}

/// What a MIDI source does. Track numbers are 0-based.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum Target {
    #[default]
    None,
    // ---- buttons
    RecPlay(u8),
    /// Stop; held 1 s: CLEAR (as the panel's ■).
    Stop(u8),
    Clear(u8),
    AllStartStop,
    UndoRedo,
    TapTempo,
    RhythmStartStop,
    /// RHYTHM EDIT: next pattern.
    RhythmEdit,
    CurRecPlay,
    CurStop,
    CurInc,
    CurDec,
    InFxBank(u8),
    TrFxBank(u8),
    /// EDIT: next type of the selected bank.
    InFxType,
    TrFxType,
    // ---- on/off (toggle at each press)
    InputFx,
    TrackFx(u8),
    CurTrackFx,
    Reverse(u8),
    Monitor,
    // ---- continuous (0–127)
    Level(u8),
    Pan(u8),
    InFxAmount,
    TrFxAmount,
    RhyLevel,
    InLevel,
    OutLevel,
    Tempo,
}

impl Target {
    pub fn is_continuous(self) -> bool {
        matches!(
            self,
            Target::Level(_)
                | Target::Pan(_)
                | Target::InFxAmount
                | Target::TrFxAmount
                | Target::RhyLevel
                | Target::InLevel
                | Target::OutLevel
                | Target::Tempo
        )
    }

    /// Name shown on the LCD (RC-505mkII style).
    pub fn label(self) -> String {
        let t = |k: u8| k + 1;
        const BANK: [&str; 4] = ["A", "B", "C", "D"];
        let b = |i: u8| BANK[i as usize % 4];
        match self {
            Target::None => "-".into(),
            Target::RecPlay(k) => format!("TRK{} REC/PLAY", t(k)),
            Target::Stop(k) => format!("TRK{} STOP", t(k)),
            Target::Clear(k) => format!("TRK{} CLEAR", t(k)),
            Target::AllStartStop => "ALL START/STOP".into(),
            Target::UndoRedo => "UNDO/REDO".into(),
            Target::TapTempo => "TAP TEMPO".into(),
            Target::RhythmStartStop => "RHYTHM START/STOP".into(),
            Target::RhythmEdit => "RHYTHM EDIT".into(),
            Target::CurRecPlay => "CUR.TRK REC/PLAY".into(),
            Target::CurStop => "CUR.TRK STOP".into(),
            Target::CurInc => "CUR.TRK INC".into(),
            Target::CurDec => "CUR.TRK DEC".into(),
            Target::InFxBank(i) => format!("INPUT FX {}", b(i)),
            Target::TrFxBank(i) => format!("TRACK FX {}", b(i)),
            Target::InFxType => "INPUT FX EDIT".into(),
            Target::TrFxType => "TRACK FX EDIT".into(),
            Target::InputFx => "INPUT FX ON/OFF".into(),
            Target::TrackFx(k) => format!("TRK{} FX", t(k)),
            Target::CurTrackFx => "CUR.TRK FX".into(),
            Target::Reverse(k) => format!("TRK{} REVERSE", t(k)),
            Target::Monitor => "INPUT MONITOR".into(),
            Target::Level(k) => format!("TRK{} LEVEL", t(k)),
            Target::Pan(k) => format!("TRK{} PAN", t(k)),
            Target::InFxAmount => "INPUT FX AMOUNT".into(),
            Target::TrFxAmount => "TRACK FX AMOUNT".into(),
            Target::RhyLevel => "RHY.LV".into(),
            Target::InLevel => "IN.LV".into(),
            Target::OutLevel => "OUTPUT LEVEL".into(),
            Target::Tempo => "TEMPO".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignment {
    pub msg: Msg,
    pub target: Target,
}

/// The user's MIDI map (saved with the project).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiMap {
    /// Receive channel: 0 = ALL, 1–16.
    pub channel: u8,
    pub entries: Vec<Assignment>,
}

impl Default for MidiMap {
    fn default() -> Self {
        Self {
            channel: 0,
            entries: default_entries(),
        }
    }
}

/// The owner's defaults: MK3 pads in Keyboard mode (root C3 = note 60,
/// pad n = note 59 + n), and CCs in the RC-505mkII's CC#1–31 / 64–95 ranges
/// (avoiding 1, 7, 10, 11, 64), plus CC 102–112 for knobs.
pub fn default_entries() -> Vec<Assignment> {
    use Target::*;
    let mut v = Vec::new();
    let mut a = |msg, target| v.push(Assignment { msg, target });
    // pads 1–4 REC/PLAY 1–4, 5–8 STOP 1–4, 9–10 REC/PLAY 5–6, 11 TAP,
    // 12 RHYTHM, 13–14 STOP 5–6, 15 UNDO/REDO, 16 ALL START/STOP
    for k in 0..4u8 {
        a(Msg::Note(60 + k), RecPlay(k));
        a(Msg::Note(64 + k), Stop(k));
    }
    a(Msg::Note(68), RecPlay(4));
    a(Msg::Note(69), RecPlay(5));
    a(Msg::Note(70), TapTempo);
    a(Msg::Note(71), RhythmStartStop);
    a(Msg::Note(72), Stop(4));
    a(Msg::Note(73), Stop(5));
    a(Msg::Note(74), UndoRedo);
    a(Msg::Note(75), AllStartStop);
    for k in 0..NUM_TRACKS as u8 {
        a(Msg::Cc(20 + k), RecPlay(k));
        a(Msg::Cc(26 + k), Stop(k));
        a(Msg::Cc(80 + k), Clear(k));
        a(Msg::Cc(102 + k), Level(k));
    }
    for (cc, t) in [
        (86, AllStartStop),
        (87, UndoRedo),
        (88, TapTempo),
        (89, RhythmStartStop),
        (90, CurRecPlay),
        (91, CurStop),
        (92, CurInc),
        (93, CurDec),
        (94, InputFx),
        (95, CurTrackFx),
        (108, InFxAmount),
        (109, TrFxAmount),
        (110, RhyLevel),
        (111, InLevel),
        (112, OutLevel),
    ] {
        a(Msg::Cc(cc), t);
    }
    v
}

impl MidiMap {
    /// Assigns `msg` to `target` (a source drives one target; a target may
    /// have several sources).
    pub fn assign(&mut self, msg: Msg, target: Target) {
        self.entries.retain(|e| e.msg != msg);
        if target != Target::None {
            self.entries.push(Assignment { msg, target });
            self.entries.sort_by_key(|e| e.msg);
        }
    }

    pub fn remove(&mut self, msg: Msg) {
        self.entries.retain(|e| e.msg != msg);
    }

    /// Sources assigned to `target`.
    pub fn sources(&self, target: Target) -> Vec<Msg> {
        self.entries
            .iter()
            .filter(|e| e.target == target)
            .map(|e| e.msg)
            .collect()
    }

    pub fn sorted(&self) -> Vec<Assignment> {
        let mut v = self.entries.clone();
        v.sort_by_key(|e| e.msg);
        v
    }

    pub fn table(&self) -> MapTable {
        let mut t = MapTable {
            channel: self.channel,
            note: [Target::None; 128],
            cc: [Target::None; 128],
        };
        for e in &self.entries {
            match e.msg {
                Msg::Note(n) => t.note[n as usize & 127] = e.target,
                Msg::Cc(c) => t.cc[c as usize & 127] = e.target,
            }
        }
        t
    }
}

/// The map as lookup tables, for the audio thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapTable {
    pub channel: u8,
    pub note: [Target; 128],
    pub cc: [Target; 128],
}

impl Default for MapTable {
    fn default() -> Self {
        MidiMap::default().table()
    }
}

/// One incoming MIDI event (already decoded by the host wrapper).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MidiIn {
    /// Sample offset in the block.
    pub offset: u32,
    /// 0–15.
    pub channel: u8,
    pub msg: Msg,
    /// Note velocity (0 = note off) or CC value, 0–127.
    pub value: u8,
}

/// Reported to the GUI for every event on the receive channel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub msg: Msg,
    pub value: u8,
    pub target: Target,
    /// For targets backed by a host parameter (continuous ones, MONITOR):
    /// the value the engine now has, which the editor copies into the
    /// parameter (0–1, or BPM for TEMPO).
    pub param_value: Option<f32>,
}

/// Hold time for STOP → CLEAR.
pub const HOLD_TO_CLEAR_S: f64 = 1.0;

/// Audio-thread MIDI handler. No allocation: commands go into a vector with
/// preallocated capacity (extra ones are dropped).
pub struct Mapper {
    pub table: MapTable,
    /// Per track: frame at which a STOP press (held) started.
    held: [Option<i64>; NUM_TRACKS],
    /// Which source holds each STOP (so its release ends the hold).
    held_by: [Option<Msg>; NUM_TRACKS],
    /// Buttons are edge-triggered: CC value last seen ≥ 64.
    cc_down: [bool; 128],
}

impl Default for Mapper {
    fn default() -> Self {
        Self {
            table: MapTable::default(),
            held: [None; NUM_TRACKS],
            held_by: [None; NUM_TRACKS],
            cc_down: [false; 128],
        }
    }
}

/// What the engine looks like right now (for toggles and CUR.TRK).
pub struct EngineView<'a> {
    pub settings: &'a Settings,
    /// Frame at the start of the block.
    pub frame: i64,
    pub sample_rate: f64,
}

impl Mapper {
    fn push(out: &mut Vec<TimedCommand>, offset: u32, command: Command) {
        if out.len() < out.capacity() {
            out.push(TimedCommand { offset, command });
        }
    }

    /// Handles one event. `sel` is the selected (current) track, shared with
    /// the GUI. Returns what to report to the GUI, if the event was on the
    /// receive channel.
    pub fn event(
        &mut self,
        ev: MidiIn,
        view: &EngineView,
        sel: &mut usize,
        out: &mut Vec<TimedCommand>,
    ) -> Option<Seen> {
        let ch = self.table.channel;
        if ch != 0 && ev.channel + 1 != ch {
            return None;
        }
        let target = match ev.msg {
            Msg::Note(n) => self.table.note[n as usize & 127],
            Msg::Cc(c) => self.table.cc[c as usize & 127],
        };
        let mut seen = Seen {
            msg: ev.msg,
            value: ev.value,
            target,
            param_value: None,
        };
        let o = ev.offset;
        if target.is_continuous() {
            let v = ev.value as f32 / 127.0;
            let (cmd, pv) = match target {
                Target::Level(k) => (Command::SetTrackLevel(k, v), v),
                Target::Pan(k) => (Command::SetTrackPan(k, v), v),
                Target::InFxAmount => (Command::SetInputFxAmount(v), v),
                Target::TrFxAmount => (Command::SetTrackFxAmount(v), v),
                Target::RhyLevel => (Command::SetRhythmLevel(v), v),
                Target::InLevel => (Command::SetInputLevel(v), v),
                Target::OutLevel => (Command::SetOutputLevel(v), v),
                Target::Tempo => {
                    let bpm = (40.0 + v as f64 * 210.0).round();
                    (Command::SetTempo(bpm), bpm as f32)
                }
                _ => unreachable!(),
            };
            Self::push(out, o, cmd);
            seen.param_value = Some(pv);
            return Some(seen);
        }
        // buttons: press = note-on / CC rising through 64; release = note-off / CC falling
        let (press, release) = match ev.msg {
            Msg::Note(_) => (ev.value > 0, ev.value == 0),
            Msg::Cc(c) => {
                let down = ev.value >= 64;
                let was = std::mem::replace(&mut self.cc_down[c as usize & 127], down);
                (down && !was, !down && was)
            }
        };
        if release {
            for k in 0..NUM_TRACKS {
                if self.held_by[k] == Some(ev.msg) {
                    self.held[k] = None;
                    self.held_by[k] = None;
                }
            }
            return Some(seen);
        }
        if !press {
            return Some(seen);
        }
        let s = view.settings;
        let cur = (*sel).min(NUM_TRACKS - 1);
        let stop = |m: &mut Self, out: &mut Vec<TimedCommand>, k: usize| {
            Self::push(out, o, Command::Stop(k as u8));
            m.held[k] = Some(view.frame + o as i64);
            m.held_by[k] = Some(ev.msg);
        };
        match target {
            Target::None => {}
            Target::RecPlay(k) => {
                *sel = k as usize % NUM_TRACKS;
                Self::push(out, o, Command::Press(k));
            }
            Target::Stop(k) => stop(self, out, k as usize % NUM_TRACKS),
            Target::Clear(k) => Self::push(out, o, Command::Clear(k)),
            Target::AllStartStop => Self::push(out, o, Command::AllStartStop),
            Target::UndoRedo => Self::push(out, o, Command::UndoRedo),
            Target::TapTempo => Self::push(out, o, Command::TapTempo),
            Target::RhythmStartStop => Self::push(out, o, Command::RhythmToggle),
            Target::RhythmEdit => Self::push(out, o, Command::NextPattern),
            Target::CurRecPlay => Self::push(out, o, Command::Press(cur as u8)),
            Target::CurStop => stop(self, out, cur),
            Target::CurInc => *sel = (cur + 1) % NUM_TRACKS,
            Target::CurDec => *sel = (cur + NUM_TRACKS - 1) % NUM_TRACKS,
            Target::InFxBank(b) => Self::push(out, o, Command::InputFxBankButton(b)),
            Target::TrFxBank(b) => Self::push(out, o, Command::TrackFxBank(b)),
            Target::InFxType => Self::push(out, o, Command::InputFxNextType),
            Target::TrFxType => Self::push(out, o, Command::TrackFxNextType),
            // the lit bank's button switches input FX off, any bank's button on
            Target::InputFx => Self::push(out, o, Command::InputFxBankButton(s.input_fx.bank)),
            Target::TrackFx(k) => {
                let k = k as usize % NUM_TRACKS;
                Self::push(out, o, Command::SetTrackFx(k as u8, !s.tracks[k].fx));
            }
            Target::CurTrackFx => {
                Self::push(out, o, Command::SetTrackFx(cur as u8, !s.tracks[cur].fx))
            }
            Target::Reverse(k) => {
                let k = k as usize % NUM_TRACKS;
                Self::push(
                    out,
                    o,
                    Command::SetTrackReverse(k as u8, !s.tracks[k].reverse),
                );
            }
            Target::Monitor => {
                let on = !s.monitor;
                Self::push(out, o, Command::SetMonitor(on));
                seen.param_value = Some(on as u8 as f32);
            }
            _ => {}
        }
        Some(seen)
    }

    /// Once per block, after the events: a STOP held long enough clears.
    pub fn tick(
        &mut self,
        view: &EngineView,
        block: u32,
        out: &mut Vec<TimedCommand>,
    ) -> [bool; NUM_TRACKS] {
        let mut cleared = [false; NUM_TRACKS];
        let hold = (HOLD_TO_CLEAR_S * view.sample_rate) as i64;
        let end = view.frame + block as i64;
        for (k, c) in cleared.iter_mut().enumerate() {
            if let Some(t0) = self.held[k] {
                if end - t0 >= hold {
                    let off =
                        (t0 + hold - view.frame).clamp(0, block.saturating_sub(1) as i64) as u32;
                    Self::push(out, off, Command::Clear(k as u8));
                    self.held[k] = None;
                    self.held_by[k] = None;
                    *c = true;
                }
            }
        }
        cleared
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        Settings::default()
    }

    fn view(s: &Settings, frame: i64) -> EngineView<'_> {
        EngineView {
            settings: s,
            frame,
            sample_rate: 48_000.0,
        }
    }

    fn note(n: u8, vel: u8) -> MidiIn {
        MidiIn {
            offset: 10,
            channel: 0,
            msg: Msg::Note(n),
            value: vel,
        }
    }

    fn cmds(v: &[TimedCommand]) -> Vec<Command> {
        v.iter().map(|t| t.command).collect()
    }

    #[test]
    fn owners_pad_layout() {
        let t = MidiMap::default().table();
        let pad = |p: u8| t.note[(59 + p) as usize];
        use Target::*;
        let want = [
            RecPlay(0),
            RecPlay(1),
            RecPlay(2),
            RecPlay(3),
            Stop(0),
            Stop(1),
            Stop(2),
            Stop(3),
            RecPlay(4),
            RecPlay(5),
            TapTempo,
            RhythmStartStop,
            Stop(4),
            Stop(5),
            UndoRedo,
            AllStartStop,
        ];
        for (i, w) in want.iter().enumerate() {
            assert_eq!(pad(i as u8 + 1), *w, "pad {}", i + 1);
        }
        assert_eq!(t.cc[20], RecPlay(0));
        assert_eq!(t.cc[1], None, "mod wheel left free");
        assert_eq!(t.cc[64], None, "sustain left free");
    }

    #[test]
    fn pads_press_and_hold_stop_clears() {
        let s = settings();
        let mut m = Mapper::default();
        let mut out = Vec::with_capacity(16);
        let mut sel = 0;
        m.event(note(62, 100), &view(&s, 0), &mut sel, &mut out);
        assert_eq!(cmds(&out), vec![Command::Press(2)]);
        assert_eq!(sel, 2, "REC/PLAY selects the track");
        out.clear();
        // STOP on pad 5 (track 1), held for over a second → CLEAR once
        m.event(note(64, 90), &view(&s, 1000), &mut sel, &mut out);
        assert_eq!(cmds(&out), vec![Command::Stop(0)]);
        out.clear();
        m.tick(&view(&s, 1000), 256, &mut out);
        assert!(out.is_empty());
        let c = m.tick(&view(&s, 48_900), 256, &mut out);
        assert!(c[0]);
        assert_eq!(cmds(&out), vec![Command::Clear(0)]);
        out.clear();
        m.tick(&view(&s, 60_000), 256, &mut out);
        assert!(out.is_empty(), "clears once");
        // a short press does not clear
        m.event(note(65, 90), &view(&s, 100_000), &mut sel, &mut out);
        m.event(note(65, 0), &view(&s, 101_000), &mut sel, &mut out);
        out.clear();
        m.tick(&view(&s, 200_000), 256, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn cc_buttons_are_edge_triggered_and_channel_filtered() {
        let s = settings();
        let mut m = Mapper::default();
        let mut out = Vec::with_capacity(16);
        let mut sel = 0;
        let cc = |c: u8, v: u8, ch: u8| MidiIn {
            offset: 0,
            channel: ch,
            msg: Msg::Cc(c),
            value: v,
        };
        m.event(cc(86, 127, 0), &view(&s, 0), &mut sel, &mut out);
        m.event(cc(86, 127, 0), &view(&s, 0), &mut sel, &mut out); // still down
        m.event(cc(86, 0, 0), &view(&s, 0), &mut sel, &mut out);
        m.event(cc(86, 100, 0), &view(&s, 0), &mut sel, &mut out);
        assert_eq!(
            cmds(&out),
            vec![Command::AllStartStop, Command::AllStartStop]
        );
        out.clear();
        let map = MidiMap {
            channel: 2,
            ..MidiMap::default()
        };
        m.table = map.table();
        assert!(m
            .event(cc(87, 127, 0), &view(&s, 0), &mut sel, &mut out)
            .is_none());
        assert!(m
            .event(cc(87, 127, 1), &view(&s, 0), &mut sel, &mut out)
            .is_some());
        assert_eq!(cmds(&out), vec![Command::UndoRedo]);
    }

    #[test]
    fn continuous_and_toggles() {
        let mut s = settings();
        let mut m = Mapper::default();
        let mut out = Vec::with_capacity(16);
        let mut sel = 3;
        let seen = m
            .event(
                MidiIn {
                    offset: 5,
                    channel: 0,
                    msg: Msg::Cc(102),
                    value: 127,
                },
                &view(&s, 0),
                &mut sel,
                &mut out,
            )
            .unwrap();
        assert_eq!(cmds(&out), vec![Command::SetTrackLevel(0, 1.0)]);
        assert_eq!(seen.param_value, Some(1.0));
        assert_eq!(out[0].offset, 5, "sample accurate");
        out.clear();
        s.tracks[3].fx = true;
        let cc = |c: u8| MidiIn {
            offset: 0,
            channel: 0,
            msg: Msg::Cc(c),
            value: 127,
        };
        m.event(cc(95), &view(&s, 0), &mut sel, &mut out); // CUR.TRK FX
        m.event(cc(92), &view(&s, 0), &mut sel, &mut out); // CUR.TRK INC
        assert_eq!(cmds(&out), vec![Command::SetTrackFx(3, false)]);
        assert_eq!(sel, 4);
    }

    #[test]
    fn learn_style_edits() {
        let mut map = MidiMap::default();
        map.assign(Msg::Note(60), Target::TapTempo);
        assert_eq!(map.table().note[60], Target::TapTempo);
        assert_eq!(map.sources(Target::RecPlay(0)), vec![Msg::Cc(20)]);
        map.remove(Msg::Cc(20));
        assert!(map.sources(Target::RecPlay(0)).is_empty());
        assert_eq!(note_name(60), "C3");
        assert_eq!(Msg::Note(61).label(), "NOTE 61 (C#3)");
        // round trip through the saved form
        let j = serde_json::to_string(&map).unwrap();
        assert_eq!(serde_json::from_str::<MidiMap>(&j).unwrap(), map);
    }

    #[test]
    fn full_command_buffer_drops_instead_of_allocating() {
        let s = settings();
        let mut m = Mapper::default();
        let mut out = Vec::with_capacity(2);
        let mut sel = 0;
        for _ in 0..5 {
            m.event(note(60, 100), &view(&s, 0), &mut sel, &mut out);
        }
        assert_eq!((out.len(), out.capacity()), (2, 2));
    }
}
