//! # Loop Gizmo web protocol
//!
//! The engine (`loop-gizmo-core`) runs inside an AudioWorklet, in its own
//! WebAssembly module; the panel runs on the page's main thread. They share
//! no memory, so everything travels as plain numbers through `postMessage`:
//!
//! a) a [`Command`] is four `f64`s: `[op, a, b, c]` ([`encode_command`],
//!    [`decode_command`]);
//! b) a [`Status`] is a flat array of [`STATUS_LEN`] `f64`s ([`encode_status`],
//!    [`decode_status`]); frames fit exactly (below 2^53);
//! c) an [`Event`] is two numbers: `[code, track]` ([`encode_event`],
//!    [`decode_event`]);
//! d) an [`Overview`] is [`OVERVIEW_LEN`] `f32`s: `[track, len, content…, live…]`.
//!
//! Both ends use this crate (the worklet module and the panel), so the
//! layout is defined once; JavaScript only passes the arrays along.

pub mod midi;

use loop_gizmo_core::track::RecNext;
use loop_gizmo_core::{
    Command, Event, FxType, LatencyMode, Master, MasterSource, Overview, RecAction, Settings,
    Status, TrackState, TrackStatus, NUM_BANKS, NUM_TRACKS, OVERVIEW_BINS,
};

// ---------------------------------------------------------------------------
// commands
// ---------------------------------------------------------------------------

/// Operation codes of [`encode_command`]. Never renumber: the JavaScript side
/// uses them too.
pub mod op {
    pub const PRESS: u8 = 1;
    pub const STOP: u8 = 2;
    pub const CLEAR: u8 = 3;
    pub const UNDO_REDO: u8 = 4;
    pub const ALL_START_STOP: u8 = 5;
    pub const RHYTHM_TOGGLE: u8 = 6;
    pub const RHYTHM_SET: u8 = 7;
    pub const TAP_TEMPO: u8 = 8;
    pub const SET_TEMPO: u8 = 9;
    pub const NEXT_PATTERN: u8 = 10;
    pub const SET_PATTERN: u8 = 11;
    pub const SET_REC_ACTION: u8 = 12;
    pub const SET_QUANTIZE: u8 = 13;
    pub const SET_LATENCY: u8 = 14;
    pub const SET_AUTO_LATENCY: u8 = 15;
    pub const SET_MONITOR: u8 = 16;
    pub const SET_OUTPUT_LEVEL: u8 = 17;
    pub const SET_INPUT_LEVEL: u8 = 18;
    pub const SET_RHYTHM_LEVEL: u8 = 19;
    pub const SET_TRACK_LEVEL: u8 = 20;
    pub const SET_TRACK_PAN: u8 = 21;
    pub const SET_TRACK_FX: u8 = 22;
    pub const SET_TRACK_REVERSE: u8 = 23;
    pub const SET_TRACK_ONE_SHOT: u8 = 24;
    pub const INPUT_FX_BANK_BUTTON: u8 = 25;
    pub const SET_INPUT_FX: u8 = 26;
    pub const TRACK_FX_BANK: u8 = 27;
    pub const INPUT_FX_NEXT_TYPE: u8 = 28;
    pub const TRACK_FX_NEXT_TYPE: u8 = 29;
    pub const SET_FX_TYPE: u8 = 30;
    pub const SET_INPUT_FX_AMOUNT: u8 = 31;
    pub const SET_TRACK_FX_AMOUNT: u8 = 32;
    pub const SET_FX_AMOUNT: u8 = 33;
    pub const SET_HOST_TEMPO: u8 = 34;
    pub const SET_GRID: u8 = 35;
    pub const ALL_START: u8 = 36;
    pub const ALL_STOP: u8 = 37;
    pub const TRIM_STEP: u8 = 38;
    pub const LATENCY_TEST: u8 = 39;
}

fn b(v: bool) -> f64 {
    if v {
        1.0
    } else {
        0.0
    }
}

pub fn fx_index(t: FxType) -> usize {
    FxType::ALL.iter().position(|&x| x == t).unwrap_or(0)
}

fn rec_action_code(a: RecAction) -> f64 {
    match a {
        RecAction::RecDubPlay => 0.0,
        RecAction::RecPlayDub => 1.0,
    }
}

fn latency_code(l: LatencyMode) -> f64 {
    match l {
        LatencyMode::Auto => -1.0,
        LatencyMode::Ms(ms) => ms as f64,
    }
}

/// `[op, a, b, c]` for a command.
pub fn encode_command(c: Command) -> [f64; 4] {
    use Command::*;
    let (o, a, bb, cc) = match c {
        Press(k) => (op::PRESS, k as f64, 0.0, 0.0),
        Stop(k) => (op::STOP, k as f64, 0.0, 0.0),
        Clear(k) => (op::CLEAR, k as f64, 0.0, 0.0),
        UndoRedo => (op::UNDO_REDO, 0.0, 0.0, 0.0),
        AllStartStop => (op::ALL_START_STOP, 0.0, 0.0, 0.0),
        RhythmToggle => (op::RHYTHM_TOGGLE, 0.0, 0.0, 0.0),
        RhythmSet(v) => (op::RHYTHM_SET, b(v), 0.0, 0.0),
        TapTempo => (op::TAP_TEMPO, 0.0, 0.0, 0.0),
        SetTempo(t) => (op::SET_TEMPO, t, 0.0, 0.0),
        NextPattern => (op::NEXT_PATTERN, 0.0, 0.0, 0.0),
        SetPattern(p) => (op::SET_PATTERN, p as f64, 0.0, 0.0),
        SetRecAction(a) => (op::SET_REC_ACTION, rec_action_code(a), 0.0, 0.0),
        SetQuantize(v) => (op::SET_QUANTIZE, b(v), 0.0, 0.0),
        SetLatency(l) => (op::SET_LATENCY, latency_code(l), 0.0, 0.0),
        SetAutoLatencySamples(n) => (op::SET_AUTO_LATENCY, n as f64, 0.0, 0.0),
        SetMonitor(v) => (op::SET_MONITOR, b(v), 0.0, 0.0),
        SetOutputLevel(v) => (op::SET_OUTPUT_LEVEL, v as f64, 0.0, 0.0),
        SetInputLevel(v) => (op::SET_INPUT_LEVEL, v as f64, 0.0, 0.0),
        SetRhythmLevel(v) => (op::SET_RHYTHM_LEVEL, v as f64, 0.0, 0.0),
        SetTrackLevel(k, v) => (op::SET_TRACK_LEVEL, k as f64, v as f64, 0.0),
        SetTrackPan(k, v) => (op::SET_TRACK_PAN, k as f64, v as f64, 0.0),
        SetTrackFx(k, v) => (op::SET_TRACK_FX, k as f64, b(v), 0.0),
        SetTrackReverse(k, v) => (op::SET_TRACK_REVERSE, k as f64, b(v), 0.0),
        SetTrackOneShot(k, v) => (op::SET_TRACK_ONE_SHOT, k as f64, b(v), 0.0),
        InputFxBankButton(k) => (op::INPUT_FX_BANK_BUTTON, k as f64, 0.0, 0.0),
        SetInputFx { on, bank } => (op::SET_INPUT_FX, b(on), bank as f64, 0.0),
        TrackFxBank(k) => (op::TRACK_FX_BANK, k as f64, 0.0, 0.0),
        InputFxNextType => (op::INPUT_FX_NEXT_TYPE, 0.0, 0.0, 0.0),
        TrackFxNextType => (op::TRACK_FX_NEXT_TYPE, 0.0, 0.0, 0.0),
        SetFxType { input, bank, ty } => {
            (op::SET_FX_TYPE, b(input), bank as f64, fx_index(ty) as f64)
        }
        SetInputFxAmount(v) => (op::SET_INPUT_FX_AMOUNT, v as f64, 0.0, 0.0),
        SetTrackFxAmount(v) => (op::SET_TRACK_FX_AMOUNT, v as f64, 0.0, 0.0),
        SetFxAmount {
            input,
            bank,
            amount,
        } => (op::SET_FX_AMOUNT, b(input), bank as f64, amount as f64),
        SetHostTempo(t) => (op::SET_HOST_TEMPO, t, 0.0, 0.0),
        SetGrid(g) => (op::SET_GRID, g.map_or(f64::NAN, |f| f as f64), 0.0, 0.0),
        AllStart => (op::ALL_START, 0.0, 0.0, 0.0),
        AllStop => (op::ALL_STOP, 0.0, 0.0, 0.0),
        TrimStep { track, end, step } => (op::TRIM_STEP, track as f64, b(end), step as f64),
        LatencyTest => (op::LATENCY_TEST, 0.0, 0.0, 0.0),
    };
    [o as f64, a, bb, cc]
}

fn index(v: f64, n: usize) -> Option<u8> {
    (v.is_finite() && v >= 0.0 && v < n as f64 && v.fract() == 0.0).then_some(v as u8)
}

fn unit(v: f64) -> Option<f32> {
    v.is_finite().then(|| v.clamp(0.0, 1.0) as f32)
}

fn finite(v: f64) -> Option<f64> {
    v.is_finite().then_some(v)
}

/// The command for `[op, a, b, c]`, or None if anything is out of range
/// (the page is not trusted blindly: a bad message is dropped).
pub fn decode_command(m: [f64; 4]) -> Option<Command> {
    use Command::*;
    let [o, a, bb, cc] = m;
    let o = index(o, 256)?;
    let trk = |v: f64| index(v, NUM_TRACKS);
    let bank = |v: f64| index(v, NUM_BANKS);
    let on = |v: f64| v != 0.0;
    Some(match o {
        op::PRESS => Press(trk(a)?),
        op::STOP => Stop(trk(a)?),
        op::CLEAR => Clear(trk(a)?),
        op::UNDO_REDO => UndoRedo,
        op::ALL_START_STOP => AllStartStop,
        op::RHYTHM_TOGGLE => RhythmToggle,
        op::RHYTHM_SET => RhythmSet(on(a)),
        op::TAP_TEMPO => TapTempo,
        op::SET_TEMPO => SetTempo(finite(a)?),
        op::NEXT_PATTERN => NextPattern,
        op::SET_PATTERN => SetPattern(index(a, loop_gizmo_core::rhythm::PATTERNS.len())?),
        op::SET_REC_ACTION => SetRecAction(if on(a) {
            RecAction::RecPlayDub
        } else {
            RecAction::RecDubPlay
        }),
        op::SET_QUANTIZE => SetQuantize(on(a)),
        op::SET_LATENCY => SetLatency(if a < 0.0 {
            LatencyMode::Auto
        } else {
            LatencyMode::Ms(index(a, 1001).map(|_| a as u16)?)
        }),
        op::SET_AUTO_LATENCY => SetAutoLatencySamples((finite(a)?.clamp(0.0, 1_000_000.0)) as u32),
        op::SET_MONITOR => SetMonitor(on(a)),
        op::SET_OUTPUT_LEVEL => SetOutputLevel(unit(a)?),
        op::SET_INPUT_LEVEL => SetInputLevel(unit(a)?),
        op::SET_RHYTHM_LEVEL => SetRhythmLevel(unit(a)?),
        op::SET_TRACK_LEVEL => SetTrackLevel(trk(a)?, unit(bb)?),
        op::SET_TRACK_PAN => SetTrackPan(trk(a)?, unit(bb)?),
        op::SET_TRACK_FX => SetTrackFx(trk(a)?, on(bb)),
        op::SET_TRACK_REVERSE => SetTrackReverse(trk(a)?, on(bb)),
        op::SET_TRACK_ONE_SHOT => SetTrackOneShot(trk(a)?, on(bb)),
        op::INPUT_FX_BANK_BUTTON => InputFxBankButton(bank(a)?),
        op::SET_INPUT_FX => SetInputFx {
            on: on(a),
            bank: bank(bb)?,
        },
        op::TRACK_FX_BANK => TrackFxBank(bank(a)?),
        op::INPUT_FX_NEXT_TYPE => InputFxNextType,
        op::TRACK_FX_NEXT_TYPE => TrackFxNextType,
        op::SET_FX_TYPE => SetFxType {
            input: on(a),
            bank: bank(bb)?,
            ty: FxType::ALL[index(cc, FxType::ALL.len())? as usize],
        },
        op::SET_INPUT_FX_AMOUNT => SetInputFxAmount(unit(a)?),
        op::SET_TRACK_FX_AMOUNT => SetTrackFxAmount(unit(a)?),
        op::SET_FX_AMOUNT => SetFxAmount {
            input: on(a),
            bank: bank(bb)?,
            amount: unit(cc)?,
        },
        op::SET_HOST_TEMPO => SetHostTempo(finite(a)?),
        op::SET_GRID => SetGrid(if a.is_nan() {
            None
        } else {
            Some(finite(a)? as i64)
        }),
        op::ALL_START => AllStart,
        op::ALL_STOP => AllStop,
        op::LATENCY_TEST => LatencyTest,
        op::TRIM_STEP => TrimStep {
            track: trk(a)?,
            end: on(bb),
            step: match cc {
                -1.0 => -1,
                1.0 => 1,
                _ => return None,
            },
        },
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// status
// ---------------------------------------------------------------------------

/// Number of `f64`s in an encoded [`Status`].
pub const STATUS_LEN: usize = 17 + SETTINGS_LEN + NUM_TRACKS * TRACK_STATUS_LEN;
/// Number of `f64`s in encoded [`Settings`].
pub const SETTINGS_LEN: usize = 9 + (2 + 2 * NUM_BANKS) + (1 + 2 * NUM_BANKS) + NUM_TRACKS * 5;
const TRACK_STATUS_LEN: usize = 15;

// Indices of some status fields (tests, debugging).
pub const ST_FRAME: usize = 0;
pub const ST_SAMPLE_RATE: usize = 1;
pub const ST_MASTER_LEN: usize = 2;
pub const ST_BARS: usize = 5;
pub const ST_TEMPO: usize = 6;
pub const ST_RHYTHM_ON: usize = 7;
pub const ST_LATENCY: usize = 9;
pub const ST_TEMPO_LOCKED: usize = 12;
pub const ST_IN_PEAK: usize = 14;
pub const ST_OUT_PEAK: usize = 15;
pub const ST_LATENCY_TEST: usize = 16;
/// Start of the settings block (`monitor` is at `ST_SETTINGS + 3`).
pub const ST_SETTINGS: usize = 17;
/// Start of the track blocks; track k starts at `ST_TRACKS + k * 10`
/// (state, len, origin, rec_origin, rec_target, rec_next, one_shot_pos,
/// can_undo, can_redo, edits).
pub const ST_TRACKS: usize = 17 + SETTINGS_LEN;

struct W<'a> {
    o: &'a mut [f64],
    i: usize,
}

impl W<'_> {
    fn put(&mut self, v: f64) {
        self.o[self.i] = v;
        self.i += 1;
    }
}

struct R<'a> {
    s: &'a [f64],
    i: usize,
}

impl R<'_> {
    fn get(&mut self) -> f64 {
        let v = self.s[self.i];
        self.i += 1;
        v
    }
    fn on(&mut self) -> bool {
        self.get() != 0.0
    }
    fn f(&mut self) -> f32 {
        self.get() as f32
    }
    fn u(&mut self, n: usize) -> u8 {
        let v = self.get();
        if v.is_finite() && v >= 0.0 && v < n as f64 {
            v as u8
        } else {
            0
        }
    }
    fn fx(&mut self) -> FxType {
        FxType::ALL[self.u(FxType::ALL.len()) as usize]
    }
}

fn track_state_code(s: TrackState) -> f64 {
    match s {
        TrackState::Empty => 0.0,
        TrackState::Wait => 1.0,
        TrackState::Rec => 2.0,
        TrackState::Dub => 3.0,
        TrackState::Play => 4.0,
        TrackState::Stop => 5.0,
    }
}

fn track_state_from(v: u8) -> TrackState {
    match v {
        1 => TrackState::Wait,
        2 => TrackState::Rec,
        3 => TrackState::Dub,
        4 => TrackState::Play,
        5 => TrackState::Stop,
        _ => TrackState::Empty,
    }
}

fn write_settings(w: &mut W, s: &Settings) {
    w.put(rec_action_code(s.rec_action));
    w.put(b(s.quantize));
    w.put(latency_code(s.latency));
    w.put(b(s.monitor));
    w.put(s.output_level as f64);
    w.put(s.input_level as f64);
    w.put(s.rhythm_level as f64);
    w.put(s.pattern as f64);
    w.put(s.tempo);
    w.put(b(s.input_fx.on));
    w.put(s.input_fx.bank as f64);
    for t in s.input_fx.types {
        w.put(fx_index(t) as f64);
    }
    for a in s.input_fx.amount {
        w.put(a as f64);
    }
    w.put(s.track_fx.bank as f64);
    for t in s.track_fx.types {
        w.put(fx_index(t) as f64);
    }
    for a in s.track_fx.amount {
        w.put(a as f64);
    }
    for t in &s.tracks {
        w.put(t.level as f64);
        w.put(t.pan as f64);
        w.put(b(t.fx));
        w.put(b(t.reverse));
        w.put(b(t.one_shot));
    }
}

fn read_settings(r: &mut R) -> Settings {
    let mut s = Settings {
        rec_action: if r.on() {
            RecAction::RecPlayDub
        } else {
            RecAction::RecDubPlay
        },
        quantize: r.on(),
        ..Settings::default()
    };
    let l = r.get();
    s.latency = if l < 0.0 {
        LatencyMode::Auto
    } else {
        LatencyMode::Ms(l.clamp(0.0, 1000.0) as u16)
    };
    s.monitor = r.on();
    s.output_level = r.f();
    s.input_level = r.f();
    s.rhythm_level = r.f();
    s.pattern = r.u(256);
    s.tempo = r.get();
    s.input_fx.on = r.on();
    s.input_fx.bank = r.u(NUM_BANKS);
    for t in s.input_fx.types.iter_mut() {
        *t = r.fx();
    }
    for a in s.input_fx.amount.iter_mut() {
        *a = r.f();
    }
    s.track_fx.bank = r.u(NUM_BANKS);
    for t in s.track_fx.types.iter_mut() {
        *t = r.fx();
    }
    for a in s.track_fx.amount.iter_mut() {
        *a = r.f();
    }
    for t in s.tracks.iter_mut() {
        t.level = r.f();
        t.pan = r.f();
        t.fx = r.on();
        t.reverse = r.on();
        t.one_shot = r.on();
    }
    s
}

/// Writes `s` into `out[..SETTINGS_LEN]`.
pub fn encode_settings(s: &Settings, out: &mut [f64]) {
    let mut w = W { o: out, i: 0 };
    write_settings(&mut w, s);
    debug_assert_eq!(w.i, SETTINGS_LEN);
}

pub fn decode_settings(v: &[f64]) -> Settings {
    read_settings(&mut R { s: v, i: 0 })
}

/// Writes `s` into `out[..STATUS_LEN]`. `out` must hold at least `STATUS_LEN`.
pub fn encode_status(s: &Status, out: &mut [f64]) {
    let mut w = W { o: out, i: 0 };
    w.put(s.frame as f64);
    w.put(s.sample_rate);
    w.put(s.master.len as f64);
    w.put(s.master.anchor as f64);
    w.put(match s.master.source {
        MasterSource::None => 0.0,
        MasterSource::Track => 1.0,
        MasterSource::Rhythm => 2.0,
    });
    w.put(s.bars as f64);
    w.put(s.tempo);
    w.put(b(s.rhythm_on));
    w.put(s.last_track.map_or(-1.0, |k| k as f64));
    w.put(s.latency_samples as f64);
    w.put(s.auto_latency_samples as f64);
    w.put(s.max_loop_frames as f64);
    w.put(b(s.tempo_locked));
    w.put(b(s.grid));
    w.put(s.in_peak as f64);
    w.put(s.out_peak as f64);
    w.put(b(s.latency_test));
    debug_assert_eq!(w.i, ST_SETTINGS);
    write_settings(&mut w, &s.settings);
    debug_assert_eq!(w.i, ST_TRACKS);
    for t in &s.tracks {
        w.put(track_state_code(t.state));
        w.put(t.len as f64);
        w.put(t.origin as f64);
        w.put(t.rec_origin as f64);
        w.put(t.rec_target as f64);
        w.put(match t.rec_next {
            None => -1.0,
            Some(RecNext::Dub) => 0.0,
            Some(RecNext::Play) => 1.0,
            Some(RecNext::Stop) => 2.0,
        });
        w.put(t.one_shot_pos as f64);
        w.put(b(t.can_undo));
        w.put(b(t.can_redo));
        w.put(t.edits as f64);
        w.put(t.full_len as f64);
        let (a, n) = t.trim.unwrap_or((0, 0));
        w.put(if t.trim.is_some() { a as f64 } else { -1.0 });
        w.put(n as f64);
        w.put(b(t.trimmable));
        w.put(b(t.master));
    }
    debug_assert_eq!(w.i, STATUS_LEN);
}

/// The status in `v[..STATUS_LEN]`.
pub fn decode_status(v: &[f64]) -> Status {
    let mut r = R { s: v, i: 0 };
    let frame = r.get() as i64;
    let sample_rate = r.get();
    let master = Master {
        len: r.get() as usize,
        anchor: r.get() as i64,
        source: match r.u(3) {
            1 => MasterSource::Track,
            2 => MasterSource::Rhythm,
            _ => MasterSource::None,
        },
    };
    let bars = r.get() as u32;
    let tempo = r.get();
    let rhythm_on = r.on();
    let lt = r.get();
    let last_track = (lt >= 0.0).then_some(lt as u8);
    let latency_samples = r.get() as u32;
    let auto_latency_samples = r.get() as u32;
    let max_loop_frames = r.get() as usize;
    let tempo_locked = r.on();
    let grid = r.on();
    let in_peak = r.f();
    let out_peak = r.f();
    let latency_test = r.on();
    let settings = read_settings(&mut r);
    let tracks = std::array::from_fn(|_| TrackStatus {
        state: track_state_from(r.u(6)),
        len: r.get() as usize,
        origin: r.get() as i64,
        rec_origin: r.get() as i64,
        rec_target: r.get() as usize,
        rec_next: match r.get() as i32 {
            0 => Some(RecNext::Dub),
            1 => Some(RecNext::Play),
            2 => Some(RecNext::Stop),
            _ => None,
        },
        one_shot_pos: r.get() as usize,
        can_undo: r.on(),
        can_redo: r.on(),
        edits: r.get() as u32,
        full_len: r.get() as usize,
        trim: {
            let a = r.get();
            let n = r.get();
            (a >= 0.0 && n >= 1.0).then_some((a as u16, n as u16))
        },
        trimmable: r.on(),
        master: r.on(),
    });
    Status {
        frame,
        sample_rate,
        master,
        bars,
        tempo,
        rhythm_on,
        last_track,
        latency_samples,
        auto_latency_samples,
        max_loop_frames,
        tracks,
        settings,
        tempo_locked,
        grid,
        in_peak,
        out_peak,
        latency_test,
    }
}

// ---------------------------------------------------------------------------
// events
// ---------------------------------------------------------------------------

/// `[code, track]`: 1 TrackCleared, 2 TempoLocked, 3 Undo, 4 Redo,
/// 5 NothingToUndo, 6 MaxLengthReached, 7 CannotRecord.
pub fn encode_event(e: Event) -> [u8; 2] {
    match e {
        Event::TrackCleared(k) => [1, k],
        Event::TempoLocked => [2, 0],
        Event::Undo(k) => [3, k],
        Event::Redo(k) => [4, k],
        Event::NothingToUndo => [5, 0],
        Event::MaxLengthReached(k) => [6, k],
        Event::CannotRecord(k) => [7, k],
        Event::Trimmed(k) => [8, k],
        Event::CannotTrim(k) => [9, k],
        Event::LatencyTest(c) => [10, c],
    }
}

pub fn decode_event(m: [u8; 2]) -> Option<Event> {
    let k = m[1];
    Some(match m[0] {
        1 => Event::TrackCleared(k),
        2 => Event::TempoLocked,
        3 => Event::Undo(k),
        4 => Event::Redo(k),
        5 => Event::NothingToUndo,
        6 => Event::MaxLengthReached(k),
        7 => Event::CannotRecord(k),
        8 => Event::Trimmed(k),
        9 => Event::CannotTrim(k),
        10 => Event::LatencyTest(k),
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// notices (IMPORT / EXPORT, from the worklet host; same channel as events)

/// What the worklet host reports besides engine events. Sent like events,
/// `[code, track]` with codes from 16 up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    /// IMPORT finished (`ok`) or was refused by the engine.
    Imported { track: u8, ok: bool },
    /// EXPORT of an empty track.
    ExportEmpty(u8),
    /// The engine's job queue was full (or a transfer is already running).
    Busy(u8),
    /// Not enough memory for the transfer.
    NoMemory(u8),
}

pub fn encode_notice(n: Notice) -> [u8; 2] {
    match n {
        Notice::Imported { track, ok: true } => [16, track],
        Notice::Imported { track, ok: false } => [17, track],
        Notice::ExportEmpty(k) => [18, k],
        Notice::Busy(k) => [19, k],
        Notice::NoMemory(k) => [20, k],
    }
}

pub fn decode_notice(m: [u8; 2]) -> Option<Notice> {
    let k = m[1];
    Some(match m[0] {
        16 => Notice::Imported { track: k, ok: true },
        17 => Notice::Imported {
            track: k,
            ok: false,
        },
        18 => Notice::ExportEmpty(k),
        19 => Notice::Busy(k),
        20 => Notice::NoMemory(k),
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// overviews
// ---------------------------------------------------------------------------

/// Number of `f32`s in an encoded [`Overview`].
pub const OVERVIEW_LEN: usize = 2 + 2 * OVERVIEW_BINS;

pub fn encode_overview(o: &Overview, out: &mut [f32]) {
    out[0] = o.track as f32;
    out[1] = o.len as f32;
    out[2..2 + OVERVIEW_BINS].copy_from_slice(&o.content);
    out[2 + OVERVIEW_BINS..OVERVIEW_LEN].copy_from_slice(&o.live);
}

pub fn decode_overview(v: &[f32]) -> Overview {
    let mut o = Overview {
        track: (v[0].clamp(0.0, (NUM_TRACKS - 1) as f32)) as u8,
        len: v[1].max(0.0) as usize,
        content: [0.0; OVERVIEW_BINS],
        live: [0.0; OVERVIEW_BINS],
    };
    o.content.copy_from_slice(&v[2..2 + OVERVIEW_BINS]);
    o.live.copy_from_slice(&v[2 + OVERVIEW_BINS..OVERVIEW_LEN]);
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_commands() -> Vec<Command> {
        use Command::*;
        vec![
            Press(5),
            Stop(0),
            Clear(3),
            UndoRedo,
            AllStartStop,
            RhythmToggle,
            RhythmSet(true),
            RhythmSet(false),
            TapTempo,
            SetTempo(97.25),
            NextPattern,
            SetPattern(10),
            SetRecAction(RecAction::RecPlayDub),
            SetRecAction(RecAction::RecDubPlay),
            SetQuantize(false),
            SetLatency(LatencyMode::Auto),
            SetLatency(LatencyMode::Ms(40)),
            SetAutoLatencySamples(1234),
            SetMonitor(true),
            SetOutputLevel(0.25),
            SetInputLevel(0.5),
            SetRhythmLevel(0.75),
            SetTrackLevel(2, 0.125),
            SetTrackPan(4, 0.0),
            SetTrackFx(1, true),
            SetTrackReverse(5, true),
            SetTrackOneShot(0, true),
            InputFxBankButton(3),
            SetInputFx { on: true, bank: 2 },
            TrackFxBank(1),
            InputFxNextType,
            TrackFxNextType,
            SetFxType {
                input: false,
                bank: 3,
                ty: FxType::Transpose,
            },
            SetInputFxAmount(0.5),
            SetTrackFxAmount(1.0),
            SetFxAmount {
                input: true,
                bank: 0,
                amount: 0.375,
            },
            SetHostTempo(133.3),
            SetGrid(None),
            SetGrid(Some(123_456_789)),
            AllStart,
            AllStop,
            TrimStep {
                track: 2,
                end: true,
                step: -1,
            },
            TrimStep {
                track: 5,
                end: false,
                step: 1,
            },
            LatencyTest,
        ]
    }

    #[test]
    fn commands_round_trip() {
        for c in all_commands() {
            assert_eq!(decode_command(encode_command(c)), Some(c), "{c:?}");
        }
    }

    #[test]
    fn bad_commands_are_dropped() {
        assert_eq!(decode_command([0.0, 0.0, 0.0, 0.0]), None);
        assert_eq!(decode_command([99.0, 0.0, 0.0, 0.0]), None);
        assert_eq!(decode_command([op::TRIM_STEP as f64, 1.0, 1.0, 2.0]), None);
        assert_eq!(decode_command([op::PRESS as f64, 6.0, 0.0, 0.0]), None);
        assert_eq!(decode_command([op::PRESS as f64, 1.5, 0.0, 0.0]), None);
        assert_eq!(decode_command([op::PRESS as f64, f64::NAN, 0.0, 0.0]), None);
        assert_eq!(
            decode_command([op::SET_TEMPO as f64, f64::INFINITY, 0.0, 0.0]),
            None
        );
        assert_eq!(
            decode_command([op::SET_FX_TYPE as f64, 1.0, 0.0, 8.0]),
            None
        );
        assert_eq!(
            decode_command([op::SET_PATTERN as f64, 200.0, 0.0, 0.0]),
            None
        );
        // levels are clamped, not refused
        assert_eq!(
            decode_command([op::SET_OUTPUT_LEVEL as f64, 3.0, 0.0, 0.0]),
            Some(Command::SetOutputLevel(1.0))
        );
    }

    fn sample_status() -> Status {
        let mut s = Settings {
            rec_action: RecAction::RecPlayDub,
            quantize: false,
            latency: LatencyMode::Ms(25),
            monitor: true,
            output_level: 0.5,
            input_level: 0.25,
            rhythm_level: 0.125,
            pattern: 7,
            tempo: 101.5,
            ..Settings::default()
        };
        s.input_fx.on = true;
        s.input_fx.bank = 2;
        s.input_fx.types[1] = FxType::WahWah;
        s.input_fx.amount[3] = 0.875;
        s.track_fx.bank = 3;
        s.track_fx.types[0] = FxType::Flanger;
        s.track_fx.amount[2] = 0.0625;
        s.tracks[4].level = 0.375;
        s.tracks[4].pan = 0.0;
        s.tracks[4].fx = true;
        s.tracks[5].reverse = true;
        s.tracks[0].one_shot = true;
        let mut tracks = [TrackStatus::default(); NUM_TRACKS];
        tracks[1] = TrackStatus {
            state: TrackState::Dub,
            len: 96_000,
            origin: -12,
            rec_origin: 48_000,
            rec_target: 192_000,
            rec_next: Some(RecNext::Stop),
            one_shot_pos: 77,
            can_undo: true,
            can_redo: false,
            edits: 9,
            full_len: 192_000,
            trim: Some((2, 4)),
            trimmable: true,
            master: true,
        };
        tracks[3].state = TrackState::Wait;
        tracks[3].rec_next = Some(RecNext::Play);
        Status {
            frame: 9_007_199_254_740_000,
            sample_rate: 44_100.0,
            master: Master {
                len: 96_000,
                anchor: 1_000,
                source: MasterSource::Rhythm,
            },
            bars: 2,
            tempo: 98.765,
            rhythm_on: true,
            last_track: Some(1),
            latency_samples: 960,
            auto_latency_samples: 900,
            max_loop_frames: 2_880_000,
            tracks,
            settings: s,
            tempo_locked: true,
            grid: true,
            in_peak: 0.5,
            out_peak: 0.25,
            latency_test: true,
        }
    }

    #[test]
    fn status_round_trip() {
        let s = sample_status();
        let mut v = [0.0; STATUS_LEN];
        encode_status(&s, &mut v);
        assert_eq!(decode_status(&v), s);
        // the JS test page's indices
        assert_eq!(v[ST_SAMPLE_RATE], 44_100.0);
        assert_eq!(v[ST_MASTER_LEN], 96_000.0);
        assert_eq!(v[ST_BARS], 2.0);
        assert_eq!(v[ST_TEMPO], 98.765);
        assert_eq!(v[ST_RHYTHM_ON], 1.0);
        assert_eq!(v[ST_LATENCY], 960.0);
        assert_eq!(v[ST_TEMPO_LOCKED], 1.0);
        assert_eq!(v[ST_IN_PEAK], 0.5);
        assert_eq!(v[ST_OUT_PEAK], 0.25);
        assert_eq!(v[ST_SETTINGS + 3], 1.0); // monitor
        assert_eq!(v[ST_TRACKS + TRACK_STATUS_LEN], 3.0); // track 2 state = DUB
        assert_eq!(v[ST_TRACKS + TRACK_STATUS_LEN + 1], 96_000.0);
        assert_eq!(v[ST_TRACKS + TRACK_STATUS_LEN + 7], 1.0); // can_undo
        let mut none = s;
        none.last_track = None;
        none.master.source = MasterSource::None;
        encode_status(&none, &mut v);
        assert_eq!(decode_status(&v), none);
    }

    #[test]
    fn default_status_round_trip() {
        let (e, _c) = loop_gizmo_core::Engine::new(loop_gizmo_core::EngineConfig {
            max_loop_seconds: 1.0,
            ..Default::default()
        });
        let s = e.status();
        let mut v = [0.0; STATUS_LEN];
        encode_status(&s, &mut v);
        assert_eq!(decode_status(&v), s);
    }

    #[test]
    fn settings_round_trip() {
        let s = sample_status().settings;
        let mut v = [0.0; SETTINGS_LEN];
        encode_settings(&s, &mut v);
        assert_eq!(decode_settings(&v), s);
        assert_eq!(STATUS_LEN, 165);
    }

    #[test]
    fn events_round_trip() {
        for e in [
            Event::TrackCleared(4),
            Event::TempoLocked,
            Event::Undo(1),
            Event::Redo(2),
            Event::NothingToUndo,
            Event::MaxLengthReached(5),
            Event::CannotRecord(0),
            Event::Trimmed(3),
            Event::CannotTrim(5),
            Event::LatencyTest(3),
        ] {
            assert_eq!(decode_event(encode_event(e)), Some(e));
        }
        assert_eq!(decode_event([0, 0]), None);
    }

    #[test]
    fn notices_round_trip() {
        for n in [
            Notice::Imported { track: 2, ok: true },
            Notice::Imported {
                track: 5,
                ok: false,
            },
            Notice::ExportEmpty(1),
            Notice::Busy(0),
            Notice::NoMemory(3),
        ] {
            let m = encode_notice(n);
            assert_eq!(decode_notice(m), Some(n));
            assert_eq!(decode_event(m), None, "codes do not overlap events");
        }
    }

    #[test]
    fn overview_round_trip() {
        let mut o = Overview {
            track: 3,
            len: 123_456,
            content: [0.0; OVERVIEW_BINS],
            live: [0.0; OVERVIEW_BINS],
        };
        o.content[10] = 0.5;
        o.live[255] = 1.0;
        let mut v = [0.0f32; OVERVIEW_LEN];
        encode_overview(&o, &mut v);
        assert_eq!(decode_overview(&v), o);
    }
}
