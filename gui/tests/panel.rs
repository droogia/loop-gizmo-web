//! The panel driven natively, as in the browser but without one: egui frames
//! with simulated input, the engine (`loop-gizmo-engine`'s `Host`) in the same
//! thread instead of the worklet.

use egui::{Event, Key, Modifiers, RawInput};
use loop_gizmo_core::TrackState;
use loop_gizmo_engine::Host;
use loop_gizmo_gui::editor::{setup_style, App, Storage};
use loop_gizmo_gui::remote::PageRequest;
use loop_gizmo_proto as proto;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Default, Clone)]
struct Mem(Rc<RefCell<HashMap<String, String>>>);

impl Storage for Mem {
    fn load(&self, key: &str) -> Option<String> {
        self.0.borrow().get(key).cloned()
    }
    fn save(&self, key: &str, value: &str) {
        self.0.borrow_mut().insert(key.into(), value.into());
    }
}

struct Rig {
    ctx: egui::Context,
    app: App,
    host: Host,
    t: f64,
    requests: Vec<PageRequest>,
}

const SR: f64 = 48_000.0;

impl Rig {
    fn new() -> Rig {
        let ctx = egui::Context::default();
        setup_style(&ctx);
        let mut app = App::new(Box::new(Mem::default()));
        app.st.remote.ready = Some(loop_gizmo_gui::remote::AudioReady {
            sample_rate: SR,
            max_loop_s: 60.0,
            memory_mb: 264.0,
            mic: true,
            mono_in: false,
        });
        Rig {
            ctx,
            app,
            host: Host::new(SR, 10.0),
            t: 0.0,
            requests: vec![],
        }
    }

    /// One frame of `dt` seconds with these input events.
    fn frame(&mut self, events: Vec<Event>, dt: f64) {
        // audio for the frame, a tone on the input
        let blocks = (dt * SR / 128.0).round() as usize;
        for _ in 0..blocks {
            for i in 0..128 {
                self.host.input(0)[i] = 0.3;
                self.host.input(1)[i] = 0.3;
            }
            self.host.process(128);
        }
        if let Some(s) = self.host.status() {
            let v = s.to_vec();
            self.app.st.remote.push_status(&v);
        }
        loop {
            let e = self.host.next_event();
            if e < 0 {
                break;
            }
            self.app.st.remote.push_event(e);
        }
        self.t += dt;
        let input = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1476.0, 932.0),
            )),
            time: Some(self.t),
            events,
            ..Default::default()
        };
        let _ = self.ctx.run(input, |ctx| self.app.frame(ctx));
        for m in self.app.st.remote.take_outgoing() {
            assert!(self.host.command(m));
        }
        self.requests.extend(self.app.st.remote.take_requests());
    }

    fn idle(&mut self, secs: f64) {
        let n = (secs / 0.05).ceil() as usize;
        for _ in 0..n {
            self.frame(vec![], 0.05);
        }
    }

    fn key(&mut self, k: Key) {
        let ev = |pressed| Event::Key {
            key: k,
            physical_key: Some(k),
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        // press and release within one frame, as a fast key tap often is
        self.frame(vec![ev(true), ev(false)], 0.05);
        self.idle(0.1);
    }

    fn status(&mut self) -> loop_gizmo_core::Status {
        *self.app.st.remote.poll().expect("status")
    }
}

#[test]
fn keyboard_records_and_exports_from_the_track_page() {
    let mut r = Rig::new();
    r.idle(0.2);
    r.key(Key::Num1);
    r.idle(1.0);
    assert_eq!(r.status().tracks[0].state, TrackState::Rec);
    r.key(Key::Num1);
    r.key(Key::Num1);
    r.idle(0.3);
    assert_eq!(r.status().tracks[0].state, TrackState::Play);
    let len = r.status().tracks[0].len;
    // ENTER on the main page opens TRACK 1; ▼ × 5 = EXPORT WAV; ENTER
    r.key(Key::Enter);
    for _ in 0..5 {
        r.key(Key::ArrowDown);
    }
    assert_eq!(r.app.st.lcd.cursor, 5);
    r.key(Key::Enter);
    assert_eq!(r.requests, vec![PageRequest::Export(0, len)]);
}

#[test]
fn max_loop_from_the_menu() {
    let mut r = Rig::new();
    r.idle(0.2);
    r.app.st.lcd.open(loop_gizmo_gui::lcd::Page::Menu);
    for _ in 0..4 {
        r.key(Key::ArrowDown);
    }
    r.key(Key::Enter);
    match &r.requests[..] {
        [PageRequest::MaxLoop(120, s)] => assert_eq!(s.len(), proto::SETTINGS_LEN),
        other => panic!("{other:?}"),
    }
}

#[test]
fn audio_settings_opens_and_esc_closes_it() {
    let mut r = Rig::new();
    r.idle(0.2);
    r.app.st.lcd.open(loop_gizmo_gui::lcd::Page::Menu);
    for _ in 0..5 {
        r.key(Key::ArrowDown);
    }
    r.key(Key::Enter);
    assert!(r.app.st.audio_dialog.is_some());
    assert_eq!(r.requests, vec![PageRequest::ListDevices]);
    r.key(Key::Escape);
    assert!(r.app.st.audio_dialog.is_none(), "Esc closes the dialog");
    assert_eq!(
        r.app.st.lcd.page,
        loop_gizmo_gui::lcd::Page::Menu,
        "and only the dialog"
    );
    r.key(Key::Escape);
    assert_eq!(r.app.st.lcd.page, loop_gizmo_gui::lcd::Page::Main);
    // the keyboard still drives the panel afterwards
    r.key(Key::Num2);
    r.idle(0.2);
    assert_eq!(r.status().tracks[1].state, TrackState::Rec);
}

fn touch(id: u64, phase: egui::TouchPhase, x: f32, y: f32) -> Event {
    // design coordinates → points (the native rig: zoom 1, strip hidden left)
    Event::Touch {
        device_id: egui::TouchDeviceId(0),
        id: egui::TouchId(id),
        phase,
        pos: egui::pos2(x - 24.0, y),
        force: None,
    }
}

impl Rig {
    /// A frame of touch events, rewritten as the page's input hook does.
    fn touch(&mut self, events: Vec<Event>) {
        let mut raw = RawInput {
            events,
            ..Default::default()
        };
        let lcd = loop_gizmo_gui::touch::lcd_rect(&self.ctx);
        self.app.st.touches.rewrite(&mut raw, lcd);
        self.frame(raw.events, 0.05);
        self.idle(0.15);
    }
}

#[test]
fn touch_drag_on_the_lcd_steps_the_item_under_the_finger() {
    use egui::TouchPhase::*;
    let mut r = Rig::new();
    loop_gizmo_gui::touch::no_egui_long_touch(&r.ctx);
    r.idle(0.2);
    r.app.st.lcd.open(loop_gizmo_gui::lcd::Page::Loop);
    r.idle(0.2);
    assert!(r.status().settings.quantize);
    // REC QUANTIZE row; drag up 33 points = one step
    r.touch(vec![touch(1, Start, 680.0, 145.0)]);
    r.touch(vec![touch(1, Move, 680.0, 125.0)]);
    r.touch(vec![touch(1, Move, 680.0, 112.0)]);
    r.touch(vec![touch(1, End, 680.0, 112.0)]);
    assert!(!r.status().settings.quantize, "one wheel step toggled it");
    // a plain tap toggles it back
    r.touch(vec![touch(2, Start, 680.0, 145.0)]);
    r.touch(vec![touch(2, End, 680.0, 145.0)]);
    assert!(r.status().settings.quantize);
}

#[test]
fn two_fingers_hold_a_fader_and_tap_a_pad() {
    use egui::TouchPhase::*;
    let mut r = Rig::new();
    loop_gizmo_gui::touch::no_egui_long_touch(&r.ctx);
    r.idle(0.2);
    // finger 1 on track 2's fader (level 0.5), finger 2 taps pad 1
    r.touch(vec![touch(1, Start, 473.0, 509.0)]);
    r.idle(1.0);
    r.touch(vec![touch(2, Start, 150.0, 802.0)]);
    r.touch(vec![touch(2, End, 150.0, 802.0)]);
    r.idle(0.3);
    assert_eq!(r.status().tracks[0].state, TrackState::Rec);
    // finger 1 still drags its fader after the second finger left
    r.touch(vec![touch(1, Move, 473.0, 440.0)]);
    let v = r.app.params.level(1).unmodulated_plain_value();
    assert!(v > 0.9, "fader followed the first finger: {v}");
    r.touch(vec![touch(1, End, 473.0, 440.0)]);
}
