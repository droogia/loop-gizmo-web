//! Touch screens (web edition only; the app has no counterpart).
//!
//! eframe turns touches into one emulated mouse pointer, and does it in a way
//! that breaks with two fingers: lifting a second finger releases the first
//! one's pointer (a held ■ or a fader stops), and a second finger's press is
//! sent again at the first finger's place. [`Touches::rewrite`] (called from
//! `raw_input_hook`, before egui sees the frame) replaces that emulation:
//!
//! a) the **first finger** drives egui's pointer, exactly like a mouse with
//!    the left button held; the other fingers never move it;
//! b) **other fingers** become [`Gesture`]s, applied by
//!    [`Touches::apply`] to the [`TouchTarget`]s the panel registered while
//!    drawing ([`target`]): a tap on a pad or button, ■ (tap = STOP, hold
//!    1 s = CLEAR) and the faders (drag), so two hands can play at once;
//! c) a vertical **drag on the LCD** acts as the mouse wheel on the item
//!    where the finger came down (one step per [`WHEEL_STEP`] points; up =
//!    next value);
//! d) **press and hold** on the LCD ([`LONG_PRESS`]) = right-click (the
//!    previous value of an item). egui's own long touch is switched off
//!    ([`no_egui_long_touch`]): it cancels a drag held still, so a fader
//!    held for a moment stopped following the finger.
//!
//! Touch positions arrive in egui points, the same units as the panel's
//! rectangles.

use egui::{Event, Id, Modifiers, PointerButton, Pos2, RawInput, Rect, TouchId, TouchPhase, Vec2};
use loop_gizmo_core::Command;
use std::time::Duration;
use web_time::Instant;

/// Points of vertical drag on the LCD per wheel step.
pub const WHEEL_STEP: f32 = 22.0;
/// Press and hold on the LCD for a right-click.
pub const LONG_PRESS: Duration = Duration::from_millis(600);
/// A finger that moved less than this is still a tap.
const TAP_SLOP: f32 = 14.0;
/// How far the pointer is moved before a release that must not click.
const NO_CLICK_MOVE: f32 = 40.0;

/// What another finger can do on a control.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TouchAct {
    /// A command on tap (pads, buttons).
    Tap(Command),
    /// ■ of track k: STOP on touch, CLEAR when held [`crate::editor::HOLD_TO_CLEAR`].
    Stop(usize),
    /// Fader of track k (its rectangle, for the position → level mapping).
    Fader(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TouchTarget {
    pub rect: Rect,
    pub act: TouchAct,
}

/// What a finger other than the first one did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture {
    Start(TouchId, Pos2),
    Move(TouchId, Pos2),
    End(TouchId, Pos2),
}

fn targets_id() -> Id {
    Id::new("touch-targets")
}
fn lcd_id() -> Id {
    Id::new("touch-lcd")
}

/// egui turns a touch held still for its click time into a right-click and
/// cancels the drag (a fader held still stops following the finger): no
/// limit on click length, so this never happens (see [`LONG_PRESS`]).
pub fn no_egui_long_touch(ctx: &egui::Context) {
    ctx.options_mut(|o| o.input_options.max_click_duration = f64::INFINITY);
}

/// Registers a control for the other fingers (called by the panel while it
/// draws; the list is rebuilt every frame).
pub fn target(ui: &egui::Ui, rect: Rect, act: TouchAct) {
    ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<Vec<TouchTarget>>(targets_id())
            .push(TouchTarget { rect, act })
    });
}

/// Registers the LCD glass (drag = wheel there).
pub fn lcd_area(ui: &egui::Ui, rect: Rect) {
    ui.ctx().data_mut(|d| d.insert_temp(lcd_id(), rect));
}

/// The LCD glass registered by the panel.
pub fn lcd_rect(ctx: &egui::Context) -> Option<Rect> {
    ctx.data(|d| d.get_temp::<Rect>(lcd_id()))
}

/// The targets registered in the frame just drawn (and forgets them).
pub fn take_targets(ctx: &egui::Context) -> Vec<TouchTarget> {
    ctx.data_mut(|d| std::mem::take(d.get_temp_mut_or_default::<Vec<TouchTarget>>(targets_id())))
}

#[derive(Clone, Copy, Debug)]
struct Primary {
    id: TouchId,
    start: Pos2,
    /// Came down on the LCD: vertical drags become wheel steps.
    lcd: bool,
    /// The LCD drag started (moved beyond the tap slop).
    dragging: bool,
    steps: i32,
    t0: Instant,
    /// The LCD long press fired (its right-click was sent).
    long: bool,
}

#[derive(Clone, Copy, Debug)]
struct Active {
    id: TouchId,
    act: Option<TouchAct>,
    start: Pos2,
    t0: Instant,
    fired: bool,
}

/// Touch state of the page.
#[derive(Default)]
pub struct Touches {
    primary: Option<Primary>,
    /// Gestures with the time they arrived (slow frames must not turn a
    /// tap into a hold).
    gestures: Vec<(Gesture, Instant)>,
    active: Vec<Active>,
    targets: Vec<TouchTarget>,
}

impl Touches {
    /// Rebuilds the frame's pointer events from its touch events (see the
    /// module notes). Frames without touches (mouse, keyboard) pass through.
    pub fn rewrite(&mut self, raw: &mut RawInput, lcd: Option<Rect>) {
        self.rewrite_at(raw, lcd, Instant::now());
    }

    fn rewrite_at(&mut self, raw: &mut RawInput, lcd: Option<Rect>, now: Instant) {
        let touched = raw.events.iter().any(|e| matches!(e, Event::Touch { .. }));
        if !touched && self.primary.is_none() {
            return;
        }
        let mods = raw.modifiers;
        let mut out = Vec::with_capacity(raw.events.len() + 4);
        if let Some(p) = self.primary.as_mut() {
            if p.lcd && !p.dragging && !p.long && now.duration_since(p.t0) >= LONG_PRESS {
                // held still on the LCD: a right-click where the finger is
                p.long = true;
                for pressed in [true, false] {
                    out.push(Event::PointerButton {
                        pos: p.start,
                        button: PointerButton::Secondary,
                        pressed,
                        modifiers: mods,
                    });
                }
            }
        }
        for e in std::mem::take(&mut raw.events) {
            match e {
                // eframe's emulated pointer: rebuilt below
                Event::PointerButton {
                    button: PointerButton::Primary,
                    ..
                }
                | Event::PointerMoved(_)
                | Event::PointerGone => {}
                Event::Touch { id, phase, pos, .. } => {
                    out.push(e.clone());
                    self.touch(id, phase, pos, lcd, mods, now, &mut out);
                }
                e => out.push(e),
            }
        }
        raw.events = out;
    }

    #[allow(clippy::too_many_arguments)]
    fn touch(
        &mut self,
        id: TouchId,
        phase: TouchPhase,
        pos: Pos2,
        lcd: Option<Rect>,
        mods: Modifiers,
        now: Instant,
        out: &mut Vec<Event>,
    ) {
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: mods,
        };
        match (self.primary, phase) {
            (None, TouchPhase::Start) => {
                self.primary = Some(Primary {
                    id,
                    start: pos,
                    lcd: lcd.is_some_and(|r| r.contains(pos)),
                    dragging: false,
                    steps: 0,
                    t0: now,
                    long: false,
                });
                out.push(Event::PointerMoved(pos));
                out.push(button(pos, true));
            }
            (Some(mut p), TouchPhase::Move) if p.id == id => {
                if p.lcd {
                    if !p.dragging && (pos.y - p.start.y).abs() > TAP_SLOP {
                        // the pointer stays still: egui hovers (and the wheel
                        // reaches) only a widget pressed and not moved off
                        p.dragging = true;
                    }
                    if p.dragging {
                        let want = ((p.start.y - pos.y) / WHEEL_STEP).trunc() as i32;
                        while p.steps != want {
                            let s = (want - p.steps).signum();
                            p.steps += s;
                            out.push(Event::MouseWheel {
                                unit: egui::MouseWheelUnit::Line,
                                delta: Vec2::new(0.0, s as f32),
                                modifiers: Modifiers::NONE,
                            });
                        }
                    }
                    // the pointer stays on the item where the finger came down
                } else {
                    out.push(Event::PointerMoved(pos));
                }
                self.primary = Some(p);
            }
            (Some(p), TouchPhase::End | TouchPhase::Cancel) if p.id == id => {
                let at = if p.lcd && (p.dragging || p.long) {
                    // move off before releasing, so the drag is not a click
                    let away = p.start + Vec2::new(0.0, NO_CLICK_MOVE);
                    out.push(Event::PointerMoved(away));
                    away
                } else if p.lcd {
                    p.start
                } else {
                    pos
                };
                out.push(button(at, false));
                out.push(Event::PointerGone);
                self.primary = None;
            }
            (Some(p), _) if p.id == id => {}
            (_, TouchPhase::Start) => self.gestures.push((Gesture::Start(id, pos), now)),
            (_, TouchPhase::Move) => self.gestures.push((Gesture::Move(id, pos), now)),
            (_, TouchPhase::End | TouchPhase::Cancel) => {
                self.gestures.push((Gesture::End(id, pos), now))
            }
        }
    }

    /// Keeps the targets of the frame just drawn for the next gestures.
    pub fn set_targets(&mut self, t: Vec<TouchTarget>) {
        self.targets = t;
    }

    /// Applies the other fingers' gestures: commands to send, and fader
    /// levels to set as (track, level 0–1).
    pub fn apply(&mut self, now: Instant, cmds: &mut Vec<Command>, levels: &mut Vec<(usize, f32)>) {
        for (g, at) in std::mem::take(&mut self.gestures) {
            match g {
                Gesture::Start(id, pos) => {
                    let act = self.targets.iter().rev().find(|t| t.rect.contains(pos));
                    let mut a = Active {
                        id,
                        act: act.map(|t| t.act),
                        start: pos,
                        t0: at,
                        fired: false,
                    };
                    match a.act {
                        Some(TouchAct::Stop(k)) => cmds.push(Command::Stop(k as u8)),
                        Some(TouchAct::Fader(k)) => {
                            if let Some(v) = self.fader_level(k, pos) {
                                levels.push((k, v));
                            }
                            a.fired = true;
                        }
                        _ => {}
                    }
                    self.active.push(a);
                }
                Gesture::Move(id, pos) => {
                    if let Some(a) = self.active.iter().find(|a| a.id == id) {
                        if let Some(TouchAct::Fader(k)) = a.act {
                            if let Some(v) = self.fader_level(k, pos) {
                                levels.push((k, v));
                            }
                        }
                    }
                }
                Gesture::End(id, pos) => {
                    if let Some(i) = self.active.iter().position(|a| a.id == id) {
                        let a = self.active.remove(i);
                        // like the first finger's clicks: no time limit
                        let tap = (pos - a.start).length() < TAP_SLOP;
                        if let (Some(TouchAct::Tap(c)), true) = (a.act, tap) {
                            cmds.push(c);
                        }
                    }
                }
            }
        }
        // ■ held by another finger: CLEAR after the hold time
        for a in self.active.iter_mut() {
            if let (Some(TouchAct::Stop(k)), false) = (a.act, a.fired) {
                if now.duration_since(a.t0) >= crate::editor::HOLD_TO_CLEAR {
                    a.fired = true;
                    cmds.push(Command::Clear(k as u8));
                }
            }
        }
    }

    /// Other fingers on controls (keep repainting while they are down).
    pub fn busy(&self) -> bool {
        self.primary.is_some() || !self.active.is_empty()
    }

    /// The fader mapping of `widgets::fader`.
    fn fader_level(&self, k: usize, pos: Pos2) -> Option<f32> {
        let r = self
            .targets
            .iter()
            .find(|t| t.act == TouchAct::Fader(k))?
            .rect;
        let top = r.top() + r.height() * 0.08;
        let span = r.height() * 0.84;
        Some((1.0 - (pos.y - top) / span).clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(id: u64, phase: TouchPhase, x: f32, y: f32) -> Event {
        Event::Touch {
            device_id: egui::TouchDeviceId(0),
            id: TouchId(id),
            phase,
            pos: Pos2::new(x, y),
            force: None,
        }
    }

    /// eframe's events for a touch: its emulated pointer events, then the touch.
    fn frame(t: &mut Touches, events: Vec<Event>, lcd: Option<Rect>) -> Vec<Event> {
        let mut raw = RawInput {
            events,
            ..Default::default()
        };
        t.rewrite(&mut raw, lcd);
        raw.events
    }

    fn pointer(evs: &[Event]) -> Vec<String> {
        evs.iter()
            .filter_map(|e| match e {
                Event::PointerMoved(p) => Some(format!("move {:.0},{:.0}", p.x, p.y)),
                Event::PointerButton { pos, pressed, .. } => Some(format!(
                    "{} {:.0},{:.0}",
                    if *pressed { "down" } else { "up" },
                    pos.x,
                    pos.y
                )),
                Event::PointerGone => Some("gone".into()),
                Event::MouseWheel { delta, .. } => Some(format!("wheel {:.0}", delta.y)),
                _ => None,
            })
            .collect()
    }

    fn emulated_down(x: f32, y: f32) -> Event {
        Event::PointerButton {
            pos: Pos2::new(x, y),
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        }
    }
    fn emulated_up(x: f32, y: f32) -> Event {
        Event::PointerButton {
            pos: Pos2::new(x, y),
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn second_finger_never_moves_or_releases_the_first() {
        let mut t = Touches::default();
        let e = frame(
            &mut t,
            vec![
                emulated_down(10.0, 10.0),
                touch(1, TouchPhase::Start, 10.0, 10.0),
            ],
            None,
        );
        assert_eq!(pointer(&e), ["move 10,10", "down 10,10"]);
        // second finger: eframe repeats the first finger's press, then on its
        // release lets the first finger's pointer go
        let e = frame(
            &mut t,
            vec![
                emulated_down(10.0, 10.0),
                touch(2, TouchPhase::Start, 300.0, 50.0),
            ],
            None,
        );
        assert!(pointer(&e).is_empty());
        let e = frame(
            &mut t,
            vec![
                emulated_up(10.0, 10.0),
                Event::PointerGone,
                touch(2, TouchPhase::End, 300.0, 50.0),
            ],
            None,
        );
        assert!(pointer(&e).is_empty(), "the first finger is still down");
        let g: Vec<Gesture> = t.gestures.iter().map(|g| g.0).collect();
        assert_eq!(
            g,
            [
                Gesture::Start(TouchId(2), Pos2::new(300.0, 50.0)),
                Gesture::End(TouchId(2), Pos2::new(300.0, 50.0))
            ]
        );
        let e = frame(
            &mut t,
            vec![
                emulated_up(10.0, 10.0),
                Event::PointerGone,
                touch(1, TouchPhase::End, 12.0, 11.0),
            ],
            None,
        );
        assert_eq!(pointer(&e), ["up 12,11", "gone"]);
        // the mouse passes through untouched
        let e = frame(&mut t, vec![Event::PointerMoved(Pos2::new(5.0, 5.0))], None);
        assert_eq!(pointer(&e), ["move 5,5"]);
    }

    #[test]
    fn lcd_drag_is_the_wheel_without_a_click() {
        let lcd = Some(Rect::from_min_size(
            Pos2::new(0.0, 0.0),
            Vec2::new(400.0, 200.0),
        ));
        let mut t = Touches::default();
        let e = frame(&mut t, vec![touch(1, TouchPhase::Start, 100.0, 150.0)], lcd);
        assert_eq!(pointer(&e), ["move 100,150", "down 100,150"]);
        let e = frame(&mut t, vec![touch(1, TouchPhase::Move, 100.0, 100.0)], lcd);
        assert_eq!(
            pointer(&e),
            ["wheel 1", "wheel 1"],
            "50 points up = 2 steps"
        );
        let e = frame(&mut t, vec![touch(1, TouchPhase::Move, 101.0, 125.0)], lcd);
        assert_eq!(pointer(&e), ["wheel -1"]);
        let e = frame(&mut t, vec![touch(1, TouchPhase::End, 101.0, 125.0)], lcd);
        assert_eq!(pointer(&e), ["move 100,190", "up 100,190", "gone"]);
        // a tap on the LCD stays a click where the finger came down
        frame(&mut t, vec![touch(2, TouchPhase::Start, 50.0, 50.0)], lcd);
        frame(&mut t, vec![touch(2, TouchPhase::Move, 53.0, 55.0)], lcd);
        let e = frame(&mut t, vec![touch(2, TouchPhase::End, 53.0, 55.0)], lcd);
        assert_eq!(pointer(&e), ["up 50,50", "gone"]);
    }

    #[test]
    fn long_press_on_the_lcd_is_a_right_click() {
        let lcd = Some(Rect::from_min_size(
            Pos2::new(0.0, 0.0),
            Vec2::new(400.0, 200.0),
        ));
        let mut t = Touches::default();
        frame(&mut t, vec![touch(1, TouchPhase::Start, 100.0, 50.0)], lcd);
        let later = Instant::now() + Duration::from_millis(700);
        let mut raw = RawInput::default();
        t.rewrite_at(&mut raw, lcd, later);
        let right: Vec<bool> = raw
            .events
            .iter()
            .filter_map(|e| match e {
                Event::PointerButton {
                    button: PointerButton::Secondary,
                    pressed,
                    ..
                } => Some(*pressed),
                _ => None,
            })
            .collect();
        assert_eq!(right, [true, false]);
        let e = frame(&mut t, vec![touch(1, TouchPhase::End, 100.0, 50.0)], lcd);
        assert_eq!(
            pointer(&e),
            ["move 100,90", "up 100,90", "gone"],
            "no click after it"
        );
    }

    #[test]
    fn other_fingers_play_pads_stop_and_faders() {
        let mut t = Touches::default();
        let rect =
            |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
        t.set_targets(vec![
            TouchTarget {
                rect: rect(0.0, 0.0, 100.0, 100.0),
                act: TouchAct::Tap(Command::Press(2)),
            },
            TouchTarget {
                rect: rect(200.0, 0.0, 50.0, 50.0),
                act: TouchAct::Stop(3),
            },
            TouchTarget {
                rect: rect(300.0, 0.0, 40.0, 100.0),
                act: TouchAct::Fader(1),
            },
        ]);
        frame(
            &mut t,
            vec![touch(9, TouchPhase::Start, 900.0, 900.0)],
            None,
        ); // first finger elsewhere
        let t0 = Instant::now();
        let (mut c, mut l) = (vec![], vec![]);
        frame(
            &mut t,
            vec![
                touch(1, TouchPhase::Start, 50.0, 50.0),
                touch(2, TouchPhase::Start, 220.0, 20.0),
            ],
            None,
        );
        t.apply(t0, &mut c, &mut l);
        assert_eq!(c, [Command::Stop(3)], "■ acts on touch; the pad on release");
        frame(&mut t, vec![touch(1, TouchPhase::End, 52.0, 51.0)], None);
        t.apply(t0 + Duration::from_millis(200), &mut c, &mut l);
        assert_eq!(c, [Command::Stop(3), Command::Press(2)]);
        t.apply(t0 + Duration::from_millis(1100), &mut c, &mut l);
        assert_eq!(c.last(), Some(&Command::Clear(3)), "■ held 1 s");
        frame(&mut t, vec![touch(2, TouchPhase::End, 220.0, 20.0)], None);
        frame(
            &mut t,
            vec![
                touch(3, TouchPhase::Start, 320.0, 8.0),
                touch(3, TouchPhase::Move, 320.0, 50.0),
            ],
            None,
        );
        t.apply(t0, &mut c, &mut l);
        assert_eq!(l.len(), 2);
        assert!(
            (l[0].1 - 1.0).abs() < 1e-6 && (l[1].1 - 0.5).abs() < 1e-6,
            "{l:?}"
        );
        // a drag that started on a pad is not a tap
        let n = c.len();
        frame(
            &mut t,
            vec![
                touch(4, TouchPhase::Start, 10.0, 10.0),
                touch(4, TouchPhase::End, 80.0, 80.0),
            ],
            None,
        );
        t.apply(t0, &mut c, &mut l);
        assert_eq!(c.len(), n);
    }
}
