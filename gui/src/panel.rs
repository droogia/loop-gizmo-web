//! Ported from loop-gizmo-app `plugin/src/panel.rs` at commit fa6fdddd (app 1.4.1); touch targets (web only) marked `touch::`.
//! Web changes: the engine is `st.remote` (AudioWorklet) instead of the
//! plugin's shared controller; no DAW parameters for pattern / FX type /
//! tempo, no host SYNC; IMPORT / EXPORT, MAX LOOP LENGTH and AUDIO SETTINGS
//! go to the page (`PageRequest`); MEMORY arrives in 0.5, MIDI (LEARN menu,
//! feedback) in 0.6.
//!
//! The front panel (milestone 3): the hardware-style layout of the web
//! version's panel, painted at fixed positions in the design space.
//!
//! Top to bottom: brand bar; INPUT FX, MENU/LOOP, LCD, EXIT/ENTER/◀▶, OUTPUT
//! LEVEL + RHYTHM EDIT, TRACK FX; the middle row (FX banks, ALL START/STOP,
//! UNDO/REDO, the four assignable knobs, TAP TEMPO, RHYTHM START/STOP); the six
//! track strips. The thin utility strip on the far left belongs to `editor`.

use crate::touch::{self, TouchAct};
use egui::{self, Color32, FontId, Key, Pos2, Rect, Stroke, Vec2};
use loop_gizmo_core::engine::{TEMPO_MAX, TEMPO_MIN};
use loop_gizmo_core::rhythm::PATTERNS;
use loop_gizmo_core::{
    emod, Command, Event, LatencyMode, Overview, Status, TrackState, TrackStatus, LATENCY_BUSY,
    LATENCY_DONE, LATENCY_NOT_HEARD, LATENCY_STARTED, LATENCY_UNSTEADY, NUM_TRACKS, OVERVIEW_BINS,
};
use loop_gizmo_proto::midi::MidiMap;
use loop_gizmo_proto::{self as proto, Notice};
use web_time::Instant;

use crate::editor::{GuiState, HOLD_TO_CLEAR, POPUP_TIME, STRIP_W};
use crate::lcd::{self, Action, Ctx, Page, View};
use crate::params::{FloatParam, LoopGizmoParams, ParamSetter};
use crate::remote::PageRequest;
use crate::widgets::*;
use std::sync::atomic::Ordering;

const BANKS: [&str; 4] = ["A", "B", "C", "D"];

/// Left / right edge of the panel content (design coordinates).
const X0: f32 = STRIP_W + 10.0;
const X1: f32 = crate::editor::BASE_W - 12.0;

const BIG_KNOB: f32 = 112.0;
const MID_KNOB: f32 = 62.0;
const OUT_KNOB: f32 = 64.0;

const STRIP_TOP: f32 = 404.0;
const STRIP_GAP: f32 = 12.0;

const TEMPO_DEFAULT: f64 = 120.0;

/// IMPORT / EXPORT news (the app shows the same texts).
fn notice_text(n: Notice) -> String {
    match n {
        Notice::Imported { track, ok: true } => format!("LOADED > TRACK {}", track + 1),
        Notice::Imported { track, ok: false } => format!("TRACK {}: NOT LOADED", track + 1),
        Notice::ExportEmpty(k) => format!("TRACK {} EMPTY", k + 1),
        Notice::Busy(_) => "BUSY, TRY AGAIN".into(),
        Notice::NoMemory(_) => "NOT ENOUGH MEMORY".into(),
    }
}

/// Memory the engine reserves for a maximum loop length (6 tracks × 2
/// stereo images of 32-bit samples), MB.
pub fn max_loop_mb(secs: u32, sample_rate: f64) -> u32 {
    (6.0 * 2.0 * 2.0 * 4.0 * sample_rate * secs as f64 / 1_048_576.0).round() as u32
}

fn event_text(e: Event, s: Option<&Status>) -> String {
    match e {
        Event::Trimmed(k) => match s.map(|s| s.tracks[k as usize % NUM_TRACKS].trim) {
            // TRIM is stored in beats and moves in bars
            Some(Some((a, 4))) => format!("TRACK {}: BAR {}", k + 1, a / 4 + 1),
            Some(Some((a, b))) => format!("TRACK {}: BARS {}-{}", k + 1, a / 4 + 1, (a + b) / 4),
            Some(None) => format!("TRACK {}: WHOLE LOOP", k + 1),
            None => format!("TRACK {} TRIMMED", k + 1),
        },
        Event::CannotTrim(k) => format!("TRACK {}: CANNOT TRIM MORE", k + 1),
        Event::LatencyTest(code) => match code {
            LATENCY_STARTED => "LATENCY TEST: LISTENING".into(),
            LATENCY_DONE => match s.map(|s| s.settings.latency) {
                Some(LatencyMode::Ms(v)) => format!("LATENCY COMP SET: {v} MS"),
                _ => "LATENCY MEASURED".into(),
            },
            LATENCY_NOT_HEARD => "NO BEEP HEARD: VOLUME UP".into(),
            LATENCY_UNSTEADY => "UNSTEADY: QUIET, TRY AGAIN".into(),
            LATENCY_BUSY => "STOP ALL TRACKS + RHYTHM".into(),
            _ => "LATENCY TEST STOPPED".into(),
        },
        Event::TrackCleared(k) => format!("TRACK {} CLEARED", k + 1),
        Event::TempoLocked => "TEMPO LOCKED".into(),
        Event::Undo(k) => format!("UNDO TRACK {}", k + 1),
        Event::Redo(k) => format!("REDO TRACK {}", k + 1),
        Event::NothingToUndo => "NOTHING TO UNDO".into(),
        Event::MaxLengthReached(k) => format!("TRACK {}: MAX LENGTH", k + 1),
        Event::CannotRecord(k) => format!("TRACK {}: LOOP TOO LONG", k + 1),
    }
}

pub fn state_color(s: TrackState) -> Color32 {
    match s {
        TrackState::Rec => C_REC,
        TrackState::Dub => C_DUB,
        TrackState::Play => C_PLAY,
        TrackState::Wait => C_WAIT,
        TrackState::Stop => C_STOP,
        TrackState::Empty => Color32::from_gray(0x33),
    }
}

/// Collects what the panel asks for during one frame.
struct Out {
    cmds: Vec<Command>,
    popup: Option<String>,
}

impl Out {
    fn cmd(&mut self, c: Command) {
        self.cmds.push(c);
    }
    fn popup(&mut self, t: impl Into<String>) {
        self.popup = Some(t.into());
    }
}

/// Draws the whole panel; `o` is the top-left corner of the design space.
pub fn draw(
    ui: &mut egui::Ui,
    o: Pos2,
    setter: &ParamSetter,
    params: &LoopGizmoParams,
    st: &mut GuiState,
) {
    let midi_map: MidiMap = params
        .midi_map
        .lock()
        .map(|m| m.clone())
        .unwrap_or_default();
    st.lcd.midi_entries = midi_map.entries.len();
    if let Some(e) = st.remote.error.clone() {
        message(ui, o, &format!("Loop Gizmo — audio error: {e}"));
        return;
    }
    let status: Option<Status> = st.remote.poll().copied();
    while let Some(e) = st.remote.next_event() {
        st.popup = Some((event_text(e, status.as_ref()), Instant::now()));
    }
    while let Some(n) = st.remote.next_notice() {
        st.popup = Some((notice_text(n), Instant::now()));
    }
    while let Some(t) = st.remote.next_popup() {
        st.popup = Some((t, Instant::now()));
    }
    while let Some(ov) = st.remote.next_overview() {
        st.overviews[ov.track as usize % NUM_TRACKS] = Some(Box::new(ov));
    }
    let Some(s) = status else {
        message(ui, o, "Loop Gizmo — press POWER ON to start the audio");
        ui.ctx().request_repaint();
        return;
    };
    let now = Instant::now();
    let mut out = Out {
        cmds: Vec::new(),
        popup: None,
    };
    sync_engine_params(&s, setter, params, st);

    let at = |x: f32, y: f32| o + Vec2::new(x, y);
    let rect = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(at(x, y), Vec2::new(w, h));
    let centred =
        |x: f32, y: f32, w: f32, h: f32| Rect::from_center_size(at(x, y), Vec2::new(w, h));
    let id = |s: &str| egui::Id::new(("panel", s));

    let mut actions: Vec<Action> = Vec::new();
    keyboard(ui, &s, &midi_map, params, st, &mut out, &mut actions, now);

    // ---------------------------------------------------------------- brand bar
    let p = ui.painter().clone();
    // letter-spaced brand name, each glyph at its own width + 9 px
    let mut x = at(X0, 0.0).x;
    let bfont = FontId::proportional(25.0);
    for ch in "LOOP GIZMO".chars() {
        let g = ui.fonts(|f| f.layout_no_wrap(ch.to_string(), bfont.clone(), ACCENT));
        let adv = g.size().x;
        for dx in [0.0, 0.7] {
            p.galley(
                egui::pos2(x + dx, at(0.0, 30.0).y - g.size().y / 2.0),
                g.clone(),
                ACCENT,
            );
        }
        x += adv + if ch == ' ' { 8.0 } else { 9.0 };
    }
    let x = x - o.x;
    let ver = format!("v{} web · 6-track loop station", env!("CARGO_PKG_VERSION"));
    let vr = rect(x + 16.0, 20.0, 240.0, 22.0);
    p.text(
        vr.left_center(),
        egui::Align2::LEFT_CENTER,
        &ver,
        FontId::proportional(15.0),
        LABEL,
    );
    if ui
        .interact(vr, id("version"), egui::Sense::click())
        .on_hover_text("Click: show / hide the diagnostics")
        .clicked()
    {
        st.diag = !st.diag;
    }
    let sx0 = vr.left() + 250.0;
    let sx1 = at(X1, 0.0).x;
    let stripe = Rect::from_min_max(
        egui::pos2(sx0, at(0.0, 29.0).y),
        egui::pos2(sx1, at(0.0, 32.0).y),
    );
    let mut m = egui::Mesh::default();
    let fade = ACCENT.gamma_multiply(0.15);
    for (pt, c) in [
        (stripe.left_top(), fade),
        (stripe.center_top(), ACCENT),
        (stripe.right_top(), fade),
        (stripe.left_bottom(), fade),
        (stripe.center_bottom(), ACCENT),
        (stripe.right_bottom(), fade),
    ] {
        m.colored_vertex(pt, c);
    }
    for t in [[0, 1, 3], [1, 4, 3], [1, 2, 4], [2, 5, 4]] {
        m.add_triangle(t[0], t[1], t[2]);
    }
    p.add(egui::Shape::mesh(m));

    // ---------------------------------------------------------------- top row
    let ifx = s.settings.input_fx;
    let tfx = s.settings.track_fx;
    let ifx_type = ifx.types[ifx.bank as usize];
    let tfx_type = tfx.types[tfx.bank as usize];

    // INPUT FX: big knob, EDIT / TYPE / title
    let kx = X0 + BIG_KNOB / 2.0;
    param_knob(
        ui,
        centred(kx, 140.0, BIG_KNOB, BIG_KNOB),
        &params.input_fx_amount,
        setter,
    )
    .on_hover_text("INPUT FX: amount of the selected input bank");
    bold_text(
        &p,
        at(kx, 222.0),
        &lcd::fx_amount_text(ifx_type, params.input_fx_amount.unmodulated_plain_value()),
        18.0,
        TXT,
    );
    let cx = 212.0;
    if pill_button(
        ui,
        id("in-edit"),
        centred(cx, 104.0, 72.0, 32.0),
        "EDIT",
        15.0,
        false,
        Avail::On,
    )
    .on_hover_text("Next effect type of the selected input bank")
    .clicked()
    {
        out.cmd(Command::InputFxNextType);
        out.popup(format!(
            "INPUT FX {}: {}",
            BANKS[ifx.bank as usize],
            ifx_type.next().name()
        ));
    }
    centred_text(&p, at(cx, 140.0), "TYPE", 14.0, LABEL);
    bold_text(&p, at(cx, 172.0), "INPUT FX", 18.0, ACCENT);
    let ifx_name = if ifx.on {
        format!("{}: {}", BANKS[ifx.bank as usize], ifx_type.name())
    } else {
        "OFF".into()
    };
    centred_text(&p, at(cx, 200.0), &ifx_name, 14.0, LABEL);

    // MENU / LOOP
    for (i, (name, page)) in [("MENU", Page::Menu), ("LOOP", Page::Loop)]
        .into_iter()
        .enumerate()
    {
        let lit = st.lcd.page == page;
        if pill_button(
            ui,
            id(name),
            centred(330.0, 112.0 + 56.0 * i as f32, 100.0, 38.0),
            name,
            16.0,
            lit,
            Avail::On,
        )
        .clicked()
        {
            st.lcd.open(page);
        }
    }

    // LCD
    let popup = st
        .popup
        .as_ref()
        .filter(|(_, t)| now.duration_since(*t) < POPUP_TIME)
        .map(|(p, _)| p.clone());
    let audio = audio_info(st);
    let ctx = lcd_ctx(&midi_map, &s, params, st, audio);
    // web: drag = wheel on the LCD (touch.rs)
    touch::lcd_area(ui, rect(392.0, 56.0, 604.0, 236.0));
    actions.extend(lcd::draw(
        ui,
        rect(392.0, 56.0, 604.0, 236.0),
        &mut st.lcd,
        View {
            ctx,
            popup,
            meters: &mut st.meters,
            rhy_level: params.rhythm_level.unmodulated_plain_value(),
            in_level: params.input_level.unmodulated_plain_value(),
        },
    ));

    // EXIT / ENTER / ◀ ▶
    let (nx0, nx1) = (1040.0, 1102.0);
    centred_text(&p, at(nx0, 84.0), "EXIT", 14.0, LABEL);
    centred_text(&p, at(nx1, 84.0), "ENTER", 14.0, LABEL);
    if round_button(
        ui,
        id("exit"),
        centred(nx0, 124.0, 50.0, 50.0),
        Icon::Cross,
        false,
        Avail::On,
    )
    .clicked()
    {
        if st.audio_dialog.take().is_some() {
            // EXIT closes AUDIO SETTINGS first (web)
        } else if st.learn.take().is_some() {
            out.popup("MIDI LEARN CANCELLED");
        } else {
            st.lcd.exit();
        }
    }
    if round_button(
        ui,
        id("enter"),
        centred(nx1, 124.0, 50.0, 50.0),
        Icon::Dot,
        false,
        Avail::On,
    )
    .clicked()
    {
        let ctx = lcd_ctx(&midi_map, &s, params, st, audio);
        let a = st.lcd.enter(1, &ctx);
        actions.extend(a);
    }
    if round_button(
        ui,
        id("left"),
        centred(nx0, 188.0, 50.0, 50.0),
        Icon::Left,
        false,
        Avail::On,
    )
    .clicked()
    {
        st.lcd.nav(-1, &mut st.sel);
    }
    if round_button(
        ui,
        id("right"),
        centred(nx1, 188.0, 50.0, 50.0),
        Icon::Right,
        false,
        Avail::On,
    )
    .clicked()
    {
        st.lcd.nav(1, &mut st.sel);
    }

    // OUTPUT LEVEL + RHYTHM EDIT
    let ox = 1196.0;
    centred_text(&p, at(ox, 84.0), "OUTPUT LEVEL", 14.0, LABEL);
    param_knob(
        ui,
        centred(ox, 134.0, OUT_KNOB, OUT_KNOB),
        &params.output_level,
        setter,
    );
    bold_text(
        &p,
        at(ox, 184.0),
        &format!(
            "{}",
            (params.output_level.unmodulated_plain_value() * 100.0).round() as i32
        ),
        18.0,
        TXT,
    );
    if pill_button(
        ui,
        id("rhy-edit"),
        centred(ox, 226.0, 136.0, 32.0),
        "RHYTHM EDIT",
        15.0,
        false,
        Avail::On,
    )
    .on_hover_text("Next rhythm pattern")
    .clicked()
    {
        out.cmd(Command::NextPattern);
        let n = (s.settings.pattern as usize + 1) % PATTERNS.len();
        out.popup(format!("RHYTHM: {}", PATTERNS[n].name));
    }

    // TRACK FX: EDIT / TYPE / title, big knob
    let tx = 1316.0;
    if pill_button(
        ui,
        id("tr-edit"),
        centred(tx, 104.0, 72.0, 32.0),
        "EDIT",
        15.0,
        false,
        Avail::On,
    )
    .on_hover_text("Next effect type of the selected track bank")
    .clicked()
    {
        out.cmd(Command::TrackFxNextType);
        out.popup(format!(
            "TRACK FX {}: {}",
            BANKS[tfx.bank as usize],
            tfx_type.next().name()
        ));
    }
    centred_text(&p, at(tx, 140.0), "TYPE", 14.0, LABEL);
    bold_text(&p, at(tx, 172.0), "TRACK FX", 18.0, ACCENT);
    centred_text(
        &p,
        at(tx, 200.0),
        &format!("{}: {}", BANKS[tfx.bank as usize], tfx_type.name()),
        14.0,
        LABEL,
    );
    let kx = X1 - BIG_KNOB / 2.0;
    param_knob(
        ui,
        centred(kx, 140.0, BIG_KNOB, BIG_KNOB),
        &params.track_fx_amount,
        setter,
    )
    .on_hover_text("TRACK FX: amount of the selected track bank");
    bold_text(
        &p,
        at(kx, 222.0),
        &lcd::fx_amount_text(tfx_type, params.track_fx_amount.unmodulated_plain_value()),
        18.0,
        TXT,
    );

    // ---------------------------------------------------------------- middle row
    let my = 340.0;
    for (i, b) in BANKS.iter().enumerate() {
        let lit = ifx.on && ifx.bank as usize == i;
        let br = centred(X0 + 23.0 + 56.0 * i as f32, my, 46.0, 46.0);
        touch::target(ui, br, TouchAct::Tap(Command::InputFxBankButton(i as u8)));
        if round_button(
            ui,
            id(&format!("in-bank{i}")),
            br,
            Icon::Text(b),
            lit,
            Avail::On,
        )
        .clicked()
        {
            out.cmd(Command::InputFxBankButton(i as u8));
            out.popup(if lit {
                "INPUT FX OFF".to_string()
            } else {
                format!("INPUT FX {b}: {}", ifx.types[i].name())
            });
        }
    }
    touch::target(
        ui,
        centred(338.0, my, 142.0, 58.0),
        TouchAct::Tap(Command::AllStartStop),
    );
    if pill_button(
        ui,
        id("all"),
        centred(338.0, my, 142.0, 58.0),
        "ALL\nSTART/STOP",
        16.0,
        false,
        Avail::On,
    )
    .clicked()
    {
        out.cmd(Command::AllStartStop);
    }
    let last = s.last_track.map(|k| s.tracks[k as usize]);
    let undo_lit = last.is_some_and(|t| t.can_undo || t.can_redo);
    touch::target(
        ui,
        centred(480.0, my, 112.0, 58.0),
        TouchAct::Tap(Command::UndoRedo),
    );
    if pill_button(
        ui,
        id("undo"),
        centred(480.0, my, 112.0, 58.0),
        "UNDO/\nREDO",
        16.0,
        undo_lit,
        Avail::On,
    )
    .clicked()
    {
        out.cmd(Command::UndoRedo);
    }

    // assignable knobs: TEMPO, RHY.LV, IN.LV, PAN (selected track)
    let kxs = [574.0, 654.0, 734.0, 814.0];
    let locked = s.tempo_locked;
    let tv = ((s.tempo - TEMPO_MIN) / (TEMPO_MAX - TEMPO_MIN)) as f32;
    let td = ((TEMPO_DEFAULT - TEMPO_MIN) / (TEMPO_MAX - TEMPO_MIN)) as f32;
    let avail = if locked { Avail::Disabled } else { Avail::On };
    let (r, ch) = knob(
        ui,
        id("tempo"),
        centred(kxs[0], my - 4.0, MID_KNOB, MID_KNOB),
        tv,
        td,
        avail,
    );
    if let Some(v) = ch.value {
        let bpm = (TEMPO_MIN + v as f64 * (TEMPO_MAX - TEMPO_MIN)).round();
        if locked {
            // the engine refuses and says TEMPO LOCKED; avoid a flood of commands
            if ch.begin {
                out.cmd(Command::SetTempo(bpm));
            }
        } else if (bpm - s.settings.tempo).abs() >= 0.5 {
            out.cmd(Command::SetTempo(bpm));
        }
    }
    if locked {
        r.on_hover_text("TEMPO LOCKED: the tempo follows the loop. Clear all tracks to change it.");
    }
    param_knob(
        ui,
        centred(kxs[1], my - 4.0, MID_KNOB, MID_KNOB),
        &params.rhythm_level,
        setter,
    );
    param_knob(
        ui,
        centred(kxs[2], my - 4.0, MID_KNOB, MID_KNOB),
        &params.input_level,
        setter,
    );
    param_knob(
        ui,
        centred(kxs[3], my - 4.0, MID_KNOB, MID_KNOB),
        params.pan(st.sel),
        setter,
    );
    let tempo_label = if locked { TXT_DISABLED } else { LABEL };
    for (i, l) in [
        "TEMPO".to_string(),
        "RHY.LV".into(),
        "IN.LV".into(),
        format!("PAN {}", st.sel + 1),
    ]
    .iter()
    .enumerate()
    {
        centred_text(
            &p,
            at(kxs[i], my + 42.0),
            l,
            14.0,
            if i == 0 { tempo_label } else { LABEL },
        );
    }

    // TAP TEMPO (LED on the beat), RHYTHM START/STOP
    let beat_led = lcd::beat_phase(&s) < 0.15;
    let tap_avail = if locked { Avail::Disabled } else { Avail::On };
    touch::target(
        ui,
        centred(914.0, my, 122.0, 58.0),
        TouchAct::Tap(Command::TapTempo),
    );
    let r = pill_button(
        ui,
        id("tap"),
        centred(914.0, my, 122.0, 58.0),
        "TAP\nTEMPO",
        16.0,
        beat_led && !locked,
        tap_avail,
    );
    let r = if locked {
        r.on_hover_text("TEMPO LOCKED: the tempo follows the loop. Clear all tracks to change it.")
    } else {
        r
    };
    if r.clicked() {
        out.cmd(Command::TapTempo);
    }
    touch::target(
        ui,
        centred(1066.0, my, 152.0, 58.0),
        TouchAct::Tap(Command::RhythmToggle),
    );
    if pill_button(
        ui,
        id("rhythm"),
        centred(1066.0, my, 152.0, 58.0),
        "RHYTHM\nSTART/STOP",
        16.0,
        s.rhythm_on,
        Avail::On,
    )
    .clicked()
    {
        out.cmd(Command::RhythmToggle);
    }
    for (i, b) in BANKS.iter().enumerate() {
        let lit = tfx.bank as usize == i;
        let x = X1 - 23.0 - 56.0 * (3 - i) as f32;
        touch::target(
            ui,
            centred(x, my, 46.0, 46.0),
            TouchAct::Tap(Command::TrackFxBank(i as u8)),
        );
        if round_button(
            ui,
            id(&format!("tr-bank{i}")),
            centred(x, my, 46.0, 46.0),
            Icon::Text(b),
            lit,
            Avail::On,
        )
        .clicked()
        {
            out.cmd(Command::TrackFxBank(i as u8));
            out.popup(format!("TRACK FX {b}: {}", tfx.types[i].name()));
        }
    }

    // ---------------------------------------------------------------- strips
    let sw = (X1 - X0 - STRIP_GAP * (NUM_TRACKS as f32 - 1.0)) / NUM_TRACKS as f32;
    let sh = crate::editor::BASE_H - 10.0 - STRIP_TOP;
    for k in 0..NUM_TRACKS {
        let r = rect(X0 + k as f32 * (sw + STRIP_GAP), STRIP_TOP, sw, sh);
        strip(ui, r, k, &s, setter, params, st, &mut out, now);
    }

    // ---------------------------------------------------------------- MIDI LEARN
    if let Some(t) = st.learn {
        out.popup(format!("MIDI LEARN: {}", t.label()));
    }

    // ---------------------------------------------------------------- apply
    // actions that replace something need a second press within 3 s
    let confirms: Vec<Option<String>> = {
        let c = lcd_ctx(&midi_map, &s, params, st, audio);
        actions.iter().map(|a| a.needs_confirm(&c)).collect()
    };
    for (a, ask) in actions.into_iter().zip(confirms) {
        if let Some(q) = ask {
            let again = st
                .confirm
                .as_ref()
                .is_some_and(|(b, t)| *b == a && now.duration_since(*t).as_secs_f32() < 3.0);
            if again {
                st.confirm = None;
            } else {
                st.confirm = Some((a, now));
                out.popup(q);
                continue;
            }
        }
        match a {
            Action::Cmd(c) => out.cmd(c),
            Action::Popup(t) => out.popup(t),
            Action::Monitor(on) => {
                setter.begin_set_parameter(&params.monitor);
                setter.set_parameter(&params.monitor, on);
                setter.end_set_parameter(&params.monitor);
            }
            Action::Pan(k, v) => {
                let pp = params.pan(k);
                setter.begin_set_parameter(pp);
                setter.set_parameter(pp, v);
                setter.end_set_parameter(pp);
            }
            Action::Import(k) => st.remote.request(PageRequest::Import(k as u8)),
            Action::Export(k) => st
                .remote
                .request(PageRequest::Export(k as u8, s.tracks[k].len)),
            Action::MaxLoop(secs) => {
                // a new engine in the worklet; the LCD follows once it runs
                let mut v = vec![0.0; proto::SETTINGS_LEN];
                proto::encode_settings(&s.settings, &mut v);
                st.remote.request(PageRequest::MaxLoop(secs, v));
                let t = lcd::max_loop_text(secs);
                out.popup(if secs > 120 {
                    format!("MAX LOOP {t}: {} MB!", max_loop_mb(secs, s.sample_rate))
                } else {
                    format!("MAX LOOP LENGTH {t}")
                });
            }
            Action::AudioSettings => {
                st.audio_dialog = Some(
                    st.remote
                        .devices
                        .as_ref()
                        .map(|d| d.config.clone())
                        .unwrap_or_default(),
                );
                st.remote.request(PageRequest::ListDevices);
            }
            Action::Open(p) => {
                st.lcd.page = p;
                st.lcd.cursor = 0;
            }
            Action::MidiChannel(c) => update_map(params, |m| m.channel = c),
            Action::MidiReset => {
                update_map(params, |m| *m = MidiMap::default());
                out.popup("MIDI MAP: DEFAULT");
            }
            Action::MidiClearAll => {
                update_map(params, |m| m.entries.clear());
                out.popup("MIDI MAP CLEARED");
            }
            Action::MidiRemove(msg) => {
                update_map(params, |m| m.remove(msg));
                out.popup(format!("REMOVED {}", msg.label()));
            }
            Action::MemorySelect(n) => params.memory.store(n, Ordering::Relaxed),
            Action::MemoryLoad(_)
            | Action::MemorySave(_)
            | Action::MemoryClear(_)
            | Action::MemoryExport(_)
            | Action::MemoryImport(_) => out.popup("COMING IN 0.5"),
        }
    }
    for c in out.cmds {
        st.remote.send(c);
    }
    if let Some(t) = out.popup {
        st.popup = Some((t, now));
    }
    ui.ctx().request_repaint();
}

/// Changes the MIDI map (milestone 6 also sends it to the worklet).
pub fn update_map(params: &LoopGizmoParams, f: impl FnOnce(&mut MidiMap)) {
    let mut m = params.midi_map.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut m);
}

fn message(ui: &mut egui::Ui, o: Pos2, text: &str) {
    ui.painter().text(
        o + Vec2::new(X0, 40.0),
        egui::Align2::LEFT_CENTER,
        text,
        FontId::proportional(22.0),
        TXT,
    );
}

/// The microphone facts the LCD shows.
fn audio_info(st: &GuiState) -> lcd::AudioInfo {
    st.remote
        .ready
        .as_ref()
        .map_or(lcd::AudioInfo::default(), |a| lcd::AudioInfo {
            mic: a.mic,
            mono_in: a.mono_in,
        })
}

fn lcd_ctx<'a>(
    midi: &'a MidiMap,
    s: &'a Status,
    params: &LoopGizmoParams,
    st: &GuiState,
    audio: lcd::AudioInfo,
) -> Ctx<'a> {
    Ctx {
        s,
        sel: st.sel,
        monitor: params.monitor.value(),
        pan: params.pan(st.sel).unmodulated_plain_value(),
        audio,
        max_loop_s: params.max_loop_seconds() as u32,
        midi,
        memory: params
            .memory
            .load(Ordering::Relaxed)
            .clamp(1, lcd::MEMORIES),
        memory_in_use: false,
        memory_busy: false,
    }
}

/// Engine values the editor last saw (see `sync_engine_params`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EngineSeen {
    in_bank: u8,
    tr_bank: u8,
}

fn set_float(setter: &ParamSetter, p: &FloatParam, v: f32) {
    if (p.unmodulated_plain_value() - v).abs() > 1e-6 {
        setter.begin_set_parameter(p);
        setter.set_parameter(p, v);
        setter.end_set_parameter(p);
    }
}

/// The big FX knobs mean "amount of the selected bank": when the engine
/// reports a new bank, load that bank's stored amount (only after the engine
/// switched, so the change lands on the new bank). (The app also mirrors the
/// pattern, FX types and tempo into DAW parameters here; the browser has none.)
fn sync_engine_params(
    s: &Status,
    setter: &ParamSetter,
    params: &LoopGizmoParams,
    st: &mut GuiState,
) {
    let ifx = s.settings.input_fx;
    let tfx = s.settings.track_fx;
    let now = EngineSeen {
        in_bank: ifx.bank,
        tr_bank: tfx.bank,
    };
    if let Some(prev) = st.engine_seen {
        if prev.in_bank != now.in_bank {
            set_float(
                setter,
                &params.input_fx_amount,
                ifx.amount[ifx.bank as usize],
            );
        }
        if prev.tr_bank != now.tr_bank {
            set_float(
                setter,
                &params.track_fx_amount,
                tfx.amount[tfx.bank as usize],
            );
        }
    }
    st.engine_seen = Some(now);
}

/// Loop position 0..1 of a track (None = free recording: the ring blinks).
fn track_phase(t: &TrackStatus, s: &Status, one_shot: bool) -> Option<f32> {
    let f = s.frame;
    if t.state == TrackState::Rec {
        let m = s.master.len as i64;
        return (m > 0).then(|| emod(f - t.rec_origin, m) as f32 / m as f32);
    }
    if t.full_len == 0 {
        return Some(0.0);
    }
    let len = played_frames(t, s);
    if one_shot {
        return Some((t.one_shot_pos as f64 / len).clamp(0.0, 1.0) as f32);
    }
    Some(((f - t.origin) as f64).rem_euclid(len) as f32 / len as f32)
}

/// Frames of the part of a track that plays (TRIM aware; may be fractional).
pub fn played_frames(t: &TrackStatus, s: &Status) -> f64 {
    match t.trim {
        Some((_, b)) if s.master.len > 0 => {
            s.master.len as f64 * b as f64 / (4.0 * s.bars.max(1) as f64)
        }
        _ => t.full_len.max(1) as f64,
    }
}

/// The played part as fractions (start, end) of the recorded loop.
fn trim_span(t: &TrackStatus, s: &Status) -> (f32, f32) {
    match t.trim {
        Some((a, b)) if s.master.len > 0 && t.full_len > 0 => {
            let beat = s.master.len as f64 / (4.0 * s.bars.max(1) as f64);
            let full = t.full_len as f64;
            (
                (a as f64 * beat / full) as f32,
                ((a + b) as f64 * beat / full).min(1.0) as f32,
            )
        }
        _ => (0.0, 1.0),
    }
}

/// TRIM, bottom right of a strip: the first and last beat that play, each
/// with tiny ◀ ▶ (grey on the master track, which cannot be trimmed).
#[allow(clippy::too_many_arguments)]
fn trim_controls(
    ui: &mut egui::Ui,
    r: Rect,
    pr: Rect,
    k: usize,
    t: &TrackStatus,
    s: &Status,
    out: &mut Out,
) {
    let Some(n) = bars(t, s) else { return };
    let (first, last) = t
        .trim
        .map_or((1, n), |(a, b)| (a as i64 / 4 + 1, (a + b) as i64 / 4));
    let avail = if t.trimmable {
        Avail::On
    } else {
        Avail::Disabled
    };
    let col = if !t.trimmable {
        Color32::from_gray(0x44)
    } else if t.trim.is_some() {
        Color32::from_gray(0xa8)
    } else {
        Color32::from_gray(0x66)
    };
    let x1 = r.right() - 8.0;
    let rows = [
        (
            false,
            first,
            pr.bottom() - 2.0,
            "TRIM START: first bar that plays (1 = the beginning).",
        ),
        (
            true,
            last,
            pr.bottom() + 18.0,
            "TRIM END: last bar that plays (the recorded bars = the end).",
        ),
    ];
    for (end, val, y, tip) in rows {
        let tip = if t.trimmable {
            format!(
                "{tip} The part that plays always fits the master loop: \
                 a whole multiple or an even division of it. Nothing is deleted."
            )
        } else {
            "The master track cannot be trimmed.".to_string()
        };
        let right = Rect::from_center_size(egui::pos2(x1 - 10.0, y), Vec2::new(20.0, 20.0));
        let left = Rect::from_center_size(egui::pos2(x1 - 54.0, y), Vec2::new(20.0, 20.0));
        for (step, rect) in [(-1i8, left), (1i8, right)] {
            let id = egui::Id::new(("trim", k, end, step));
            if mini_arrow(ui, id, rect, step < 0, avail)
                .on_hover_text(&tip)
                .clicked()
            {
                if t.trimmable {
                    out.cmd(Command::TrimStep {
                        track: k as u8,
                        end,
                        step,
                    });
                } else if matches!(t.state, TrackState::Rec | TrackState::Wait) {
                    out.popup(format!("TRACK {}: RECORDING", k + 1));
                } else {
                    out.popup(format!("TRACK {}: MASTER, NO TRIM", k + 1));
                }
            }
        }
        ui.painter().text(
            egui::pos2(x1 - 32.0, y),
            egui::Align2::CENTER_CENTER,
            val.to_string(),
            FontId::proportional(15.0),
            col,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn strip(
    ui: &mut egui::Ui,
    r: Rect,
    k: usize,
    s: &Status,
    setter: &ParamSetter,
    params: &LoopGizmoParams,
    st: &mut GuiState,
    out: &mut Out,
    now: Instant,
) {
    let t = s.tracks[k];
    let ts = s.settings.tracks[k];
    let p = ui.painter().clone();
    p.add(raised_shapes(
        r,
        8.0,
        Color32::from_rgb(0x2a, 0x2c, 0x32),
        Color32::from_rgb(0x1d, 0x1f, 0x23),
    ));
    let frame = if st.sel == k {
        Stroke::new(2.0f32, ACCENT)
    } else {
        Stroke::new(1.0f32, Color32::from_gray(0x33))
    };
    p.rect_stroke(r, 8.0, frame, egui::StrokeKind::Inside);
    let at = |x: f32, y: f32| r.min + Vec2::new(x, y);
    let id = |n: &str| egui::Id::new(("strip", k, n));
    let w = r.width();

    // FX / TRACK
    let fx_r = Rect::from_min_size(at(14.0, 16.0), Vec2::new(58.0, 32.0));
    touch::target(
        ui,
        fx_r,
        TouchAct::Tap(Command::SetTrackFx(k as u8, !ts.fx)),
    );
    if pill_button(ui, id("fx"), fx_r, "FX", 15.0, ts.fx, Avail::On)
        .on_hover_text("Route this track through the active TRACK FX bank")
        .clicked()
    {
        out.cmd(Command::SetTrackFx(k as u8, !ts.fx));
    }
    let tr_on = st.sel == k && st.lcd.page == Page::Track;
    let tr_r = Rect::from_min_size(at(14.0, 58.0), Vec2::new(88.0, 32.0));
    if pill_button(ui, id("track"), tr_r, "TRACK", 15.0, tr_on, Avail::On)
        .on_hover_text("Track settings on the LCD: reverse, one shot, pan, import / export")
        .clicked()
    {
        if tr_on {
            st.lcd.exit();
        } else {
            st.sel = k;
            st.lcd.open(Page::Track);
        }
    }
    p.text(
        at(14.0, 112.0),
        egui::Align2::LEFT_CENTER,
        "CLEAR: HOLD",
        FontId::proportional(14.0),
        LABEL,
    );

    // ■ STOP, hold to clear
    let stop_r = Rect::from_center_size(at(42.0, 158.0), Vec2::splat(54.0));
    touch::target(ui, stop_r, TouchAct::Stop(k));
    let stop = round_button(ui, id("stop"), stop_r, Icon::Stop, false, Avail::On);
    // egui stops reporting a press as "down on" the button after its 0.8 s
    // click timeout, so after the press we follow the mouse button (or key).
    let mouse_down = ui.input(|i| i.pointer.primary_down());
    match st.hold[k] {
        None if stop.is_pointer_button_down_on() => {
            st.hold[k] = Some((now, false));
            out.cmd(Command::Stop(k as u8));
        }
        Some((t0, fired)) if mouse_down || held_by_key(ui, k) => {
            if !fired && now.duration_since(t0) >= HOLD_TO_CLEAR {
                st.hold[k] = Some((t0, true));
                out.cmd(Command::Clear(k as u8));
            }
        }
        Some(_) => st.hold[k] = None,
        None => {}
    }
    if let Some((t0, false)) = st.hold[k] {
        // a red arc grows around the button as a countdown to CLEAR
        let f = (now.duration_since(t0).as_secs_f32() / HOLD_TO_CLEAR.as_secs_f32()).min(1.0);
        let n = 48usize;
        let end = (f * n as f32).ceil() as usize;
        let rad = stop_r.width() / 2.0 + 5.0;
        let pts: Vec<Pos2> = (0..=end)
            .map(|i| {
                let a = (i as f32 / n as f32).min(f) * std::f32::consts::TAU
                    - std::f32::consts::FRAC_PI_2;
                stop_r.center() + Vec2::new(a.cos(), a.sin()) * rad
            })
            .collect();
        if pts.len() > 1 {
            p.add(egui::Shape::line(pts, Stroke::new(4.0f32, C_REC)));
        }
    }

    // fader
    let fr = Rect::from_min_size(at(w - 58.0, 14.0), Vec2::new(42.0, 182.0));
    touch::target(ui, fr, TouchAct::Fader(k));
    param_fader(ui, fr, params.level(k), setter).on_hover_text(format!(
        "TRACK {} level: {}",
        k + 1,
        params.level(k)
    ));

    // number + length
    for dx in [0.0, 0.8] {
        p.text(
            at(14.0 + dx, 222.0),
            egui::Align2::LEFT_CENTER,
            format!("{}", k + 1),
            FontId::proportional(40.0),
            TXT,
        );
    }
    if t.full_len > 0 {
        let bars = if s.master.len > 0 {
            (t.full_len as f64 / s.master.len as f64 * s.bars as f64).round() as i64
        } else {
            0
        };
        let len = match t.trim {
            // TRIM: the length of the part that plays
            Some((_, b)) => format!(
                "{:.2}s · {}",
                played_frames(&t, s) / s.sample_rate,
                bar_text((b / 4).max(1) as i64)
            ),
            None => format!(
                "{:.2}s · {}",
                t.full_len as f64 / s.sample_rate,
                bar_text(bars)
            ),
        };
        p.text(
            at(w - 14.0, 224.0),
            egui::Align2::RIGHT_CENTER,
            len,
            FontId::proportional(15.0),
            LABEL,
        );
    }

    // waveform, and right under it a barely visible pan meter of the same width
    let wr = Rect::from_min_size(at(12.0, 246.0), Vec2::new(w - 24.0, 46.0));
    scope(
        &p,
        wr,
        &t,
        s,
        st.overviews[k].as_deref(),
        ts.reverse,
        ts.one_shot,
    );
    let pm = Rect::from_min_size(at(12.0, 296.0), Vec2::new(w - 24.0, 5.0));
    pan_meter(&p, pm, params.pan(k).unmodulated_plain_value());

    // big pad + state text
    let d = (w - 28.0).min(r.height() - 342.0);
    let pr = Rect::from_center_size(at(w / 2.0, 310.0 + d / 2.0), Vec2::splat(d));
    let col = state_color(t.state);
    touch::target(ui, pr, TouchAct::Tap(Command::Press(k as u8)));
    if pad(ui, id("pad"), pr, &t, s, ts.one_shot, col).clicked() {
        st.sel = k;
        out.cmd(Command::Press(k as u8));
    }
    // discreet bar count of the recorded loop, bottom left: the word
    // "bars" (14 px) with the number at double size centred over its "a"
    if let Some(n) = bars(&t, s) {
        let col = Color32::from_gray(0x66);
        let word = if n == 1 { "bar" } else { "bars" };
        let wy = pr.bottom() + 16.0;
        let wpos = egui::pos2(r.left() + 12.0, wy);
        let font = FontId::proportional(14.0);
        let wr = p.text(wpos, egui::Align2::LEFT_CENTER, word, font.clone(), col);
        let width =
            |t: &str| ui.fonts(|f| f.layout_no_wrap(t.to_string(), font.clone(), col).size().x);
        let a_x = wpos.x + width("b") + width("a") / 2.0;
        p.text(
            egui::pos2(a_x, wr.top() + 2.0),
            egui::Align2::CENTER_BOTTOM,
            n.to_string(),
            FontId::proportional(28.0),
            col,
        );
        // the master loop's track: a grey bold M in the same column, at the
        // pad's top-left corner
        if t.master {
            for dx in [0.0, 0.8] {
                p.text(
                    egui::pos2(a_x + dx, pr.top() + 14.0),
                    egui::Align2::CENTER_CENTER,
                    "M",
                    FontId::proportional(26.0),
                    col,
                );
            }
        }
    }
    if t.full_len > 0 && t.state != TrackState::Rec {
        trim_controls(ui, r, pr, k, &t, s, out);
    }
    let mut label = t.state.label().to_string();
    if let (TrackState::Rec, Some(n)) = (t.state, t.rec_next) {
        label = format!("REC > {n:?}").to_uppercase();
    }
    if !label.is_empty() {
        for dx in [0.0, 0.6] {
            p.text(
                egui::pos2(r.center().x + dx, pr.bottom() + 16.0),
                egui::Align2::CENTER_CENTER,
                &label,
                FontId::proportional(16.0),
                col,
            );
        }
    }
}

fn bar_text(n: i64) -> String {
    format!("{n} bar{}", if n == 1 { "" } else { "s" })
}

/// Bars in a track's recorded loop, rounded (TRIM does not change it).
pub fn bars(t: &TrackStatus, s: &Status) -> Option<i64> {
    if t.full_len == 0 || s.master.len == 0 {
        return None;
    }
    let bar = s.master.len as f64 / s.bars.max(1) as f64;
    Some((t.full_len as f64 / bar).round().max(1.0) as i64)
}

/// A barely visible horizontal pan meter: a dim slot with a centre tick and a
/// slightly lighter bar from the centre to the pan position.
fn pan_meter(p: &egui::Painter, r: Rect, pan: f32) {
    p.rect_filled(r, 2.0, Color32::from_gray(0x17));
    let cx = r.center().x;
    let x = r.left() + pan.clamp(0.0, 1.0) * r.width();
    let bar = Rect::from_min_max(
        egui::pos2(cx.min(x), r.top() + 1.0),
        egui::pos2(cx.max(x), r.bottom() - 1.0),
    );
    p.rect_filled(bar, 1.0, Color32::from_gray(0x3c));
    p.line_segment(
        [egui::pos2(cx, r.top()), egui::pos2(cx, r.bottom())],
        Stroke::new(1.0f32, Color32::from_gray(0x30)),
    );
    p.line_segment(
        [egui::pos2(x, r.top()), egui::pos2(x, r.bottom())],
        Stroke::new(2.0f32, Color32::from_gray(0x5a)),
    );
}

/// The big REC/PLAY pad with its progress ring (state colours as in the web version).
fn pad(
    ui: &mut egui::Ui,
    id: egui::Id,
    rect: Rect,
    t: &TrackStatus,
    s: &Status,
    one_shot: bool,
    col: Color32,
) -> egui::Response {
    let resp = ui.interact(rect, id, egui::Sense::click());
    let p = ui.painter_at(rect.expand(4.0));
    let c = rect.center();
    let r = rect.width() / 2.0;
    let blink = (ui.input(|i| i.time) * 2.0).fract() < 0.5;
    p.circle_filled(c, r, Color32::from_rgb(0x0c, 0x0c, 0x0d));
    let ring_w = (rect.width() * 0.08).round();
    let rr = r - ring_w / 2.0 - 2.0;
    match (t.state, track_phase(t, s, one_shot)) {
        (TrackState::Empty, _) => {}
        (_, None) | (TrackState::Wait, _) => {
            let c2 = if blink { col } else { col.gamma_multiply(0.3) };
            p.circle_stroke(c, rr, Stroke::new(ring_w, c2));
        }
        (TrackState::Stop, _) => {
            p.circle_stroke(c, rr, Stroke::new(ring_w, Color32::from_gray(0x55)));
        }
        (_, Some(ph)) => {
            p.circle_stroke(c, rr, Stroke::new(ring_w, Color32::from_gray(0x2a)));
            let n = 120usize;
            let end = (ph.clamp(0.0, 1.0) * n as f32).ceil() as usize;
            let pts: Vec<Pos2> = (0..=end)
                .map(|i| {
                    let a = (i as f32 / n as f32).min(ph) * std::f32::consts::TAU
                        - std::f32::consts::FRAC_PI_2;
                    c + Vec2::new(a.cos(), a.sin()) * rr
                })
                .collect();
            if pts.len() > 1 {
                p.add(egui::Shape::line(pts, Stroke::new(ring_w, col)));
            }
        }
    }
    let face_r = r - ring_w - 8.0;
    let face = if resp.is_pointer_button_down_on() {
        Color32::from_gray(0x30)
    } else {
        Color32::from_gray(0x24)
    };
    p.circle_filled(c, face_r, face);
    // soft radial shading, lit from above
    for i in 1..5 {
        let f = i as f32 / 5.0;
        p.circle_filled(
            c - Vec2::new(0.0, face_r * 0.10 * f),
            face_r * (1.0 - 0.6 * f),
            Color32::from_white_alpha(2),
        );
    }
    p.circle_stroke(
        c,
        r - 1.0,
        Stroke::new(1.0f32, Color32::from_white_alpha(18)),
    );
    p.circle_stroke(
        c,
        face_r * 0.65,
        Stroke::new(3.0f32, Color32::from_gray(0xdd)),
    );
    // "▶/●" painted, independent of fonts
    let u = face_r * 0.16;
    let fg = Color32::from_gray(0xee);
    let tri = vec![
        c + Vec2::new(-2.6 * u, -1.1 * u),
        c + Vec2::new(-2.6 * u, 1.1 * u),
        c + Vec2::new(-0.8 * u, 0.0),
    ];
    p.add(egui::Shape::convex_polygon(tri, fg, Stroke::NONE));
    p.line_segment(
        [
            c + Vec2::new(0.6 * u, -1.3 * u),
            c + Vec2::new(-0.2 * u, 1.3 * u),
        ],
        Stroke::new(3.0f32, fg),
    );
    p.circle_filled(c + Vec2::new(1.8 * u, 0.0), 1.05 * u, fg);
    resp
}

/// Waveform of the track: the stored loop in green, the input of the current
/// recording / overdub pass on top (red / yellow), and the play position.
fn scope(
    p: &egui::Painter,
    rect: Rect,
    t: &TrackStatus,
    s: &Status,
    ov: Option<&Overview>,
    reverse: bool,
    one_shot: bool,
) {
    let p = p.with_clip_rect(rect);
    let size = rect.size();
    p.rect_filled(rect, 4.0, Color32::from_rgb(0x0e, 0x0f, 0x11));
    let mid = rect.center().y;
    p.line_segment(
        [egui::pos2(rect.left(), mid), egui::pos2(rect.right(), mid)],
        Stroke::new(1.0f32, Color32::from_gray(0x2a)),
    );
    let Some(ov) = ov.filter(|o| o.len > 0) else {
        return;
    };
    let half = size.y / 2.0 - 3.0;
    let dx = size.x / OVERVIEW_BINS as f32;
    // mild curve so quiet material stays visible
    let h = |v: f32| v.clamp(0.0, 1.0).powf(0.6) * half;
    let live_col = if t.state == TrackState::Rec {
        C_REC
    } else {
        C_DUB
    };
    for i in 0..OVERVIEW_BINS {
        let x = rect.left() + (i as f32 + 0.5) * dx;
        let w = dx.max(1.0);
        let c = h(ov.content[i]);
        if c >= 0.5 {
            p.line_segment(
                [egui::pos2(x, mid - c), egui::pos2(x, mid + c)],
                Stroke::new(w, C_PLAY.gamma_multiply(0.85)),
            );
        }
        let l = h(ov.live[i]);
        if l >= 0.5 {
            p.line_segment(
                [egui::pos2(x, mid - l), egui::pos2(x, mid + l)],
                Stroke::new(w, live_col.gamma_multiply(0.8)),
            );
        }
    }
    // TRIM: the parts that do not play are dimmed
    let (a, b) = trim_span(t, s);
    let dim = Color32::from_black_alpha(170);
    if a > 0.0 {
        let x = rect.left() + a * size.x;
        p.rect_filled(
            Rect::from_min_max(rect.min, egui::pos2(x, rect.bottom())),
            0.0,
            dim,
        );
    }
    if b < 1.0 {
        let x = rect.left() + b * size.x;
        p.rect_filled(
            Rect::from_min_max(egui::pos2(x, rect.top()), rect.max),
            0.0,
            dim,
        );
    }
    let pos = match t.state {
        TrackState::Rec => Some((s.frame - t.rec_origin) as f32 / ov.len as f32),
        TrackState::Play | TrackState::Dub => {
            let ph = track_phase(t, s, one_shot).unwrap_or(0.0);
            let ph = if reverse { 1.0 - ph } else { ph };
            Some(a + ph * (b - a))
        }
        _ => None,
    };
    if let Some(ph) = pos {
        let x = rect.left() + ph.clamp(0.0, 1.0) * size.x;
        p.line_segment(
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
            Stroke::new(2.0f32, Color32::WHITE),
        );
    }
}

const STOP_KEYS: [Key; NUM_TRACKS] = [Key::Q, Key::W, Key::E, Key::R, Key::T, Key::Y];
const PAD_KEYS: [Key; NUM_TRACKS] = [
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num4,
    Key::Num5,
    Key::Num6,
];

fn held_by_key(ui: &egui::Ui, k: usize) -> bool {
    ui.input(|i| i.key_down(STOP_KEYS[k]))
}

/// Same shortcuts as the app's standalone (and the old web prototype).
#[allow(clippy::too_many_arguments)]
fn keyboard(
    ui: &egui::Ui,
    s: &Status,
    midi: &MidiMap,
    params: &LoopGizmoParams,
    st: &mut GuiState,
    out: &mut Out,
    actions: &mut Vec<Action>,
    now: Instant,
) {
    if ui.ctx().wants_keyboard_input() {
        return;
    }
    let (mods, keys) = ui.input(|i| {
        let pressed: Vec<Key> = [
            Key::Space,
            Key::Z,
            Key::B,
            Key::G,
            Key::ArrowLeft,
            Key::ArrowUp,
            Key::ArrowRight,
            Key::ArrowDown,
            Key::Enter,
            Key::Escape,
        ]
        .into_iter()
        .chain(PAD_KEYS)
        .filter(|k| i.key_pressed(*k))
        .collect();
        (i.modifiers, pressed)
    });
    if mods.ctrl || mods.alt || mods.command {
        return;
    }
    for (k, pad_key) in PAD_KEYS.iter().enumerate() {
        if keys.contains(pad_key) {
            st.sel = k;
            out.cmd(Command::Press(k as u8));
        }
        if held_by_key(ui, k) {
            match st.hold[k] {
                None => {
                    st.hold[k] = Some((now, false));
                    out.cmd(Command::Stop(k as u8));
                }
                Some((t0, false)) if now.duration_since(t0) >= HOLD_TO_CLEAR => {
                    st.hold[k] = Some((t0, true));
                    out.cmd(Command::Clear(k as u8));
                }
                _ => {}
            }
        }
    }
    let audio = audio_info(st);
    for key in keys {
        match key {
            Key::Space => out.cmd(Command::AllStartStop),
            Key::Z => out.cmd(Command::UndoRedo),
            Key::B => out.cmd(Command::RhythmToggle),
            Key::G => out.cmd(Command::TapTempo),
            Key::ArrowLeft | Key::ArrowUp => st.lcd.nav(-1, &mut st.sel),
            Key::ArrowRight | Key::ArrowDown => st.lcd.nav(1, &mut st.sel),
            Key::Enter => {
                let ctx = lcd_ctx(midi, s, params, st, audio);
                let mut l = st.lcd;
                actions.extend(l.enter(1, &ctx));
                st.lcd = l;
            }
            Key::Escape => {
                if st.audio_dialog.take().is_some() {
                    // Esc closes AUDIO SETTINGS first (web)
                } else if st.learn.take().is_some() {
                    out.popup("MIDI LEARN CANCELLED");
                } else {
                    st.lcd.exit();
                }
            }
            _ => {}
        }
    }
}
