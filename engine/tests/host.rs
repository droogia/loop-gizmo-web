//! The worklet module's host, driven as the worklet drives it: blocks of
//! 128 frames, commands in the `loop-gizmo-proto` layout, statuses read back.
//! Also checks that nothing allocates after `Host::new`.

use loop_gizmo_core::{Command, TrackState};
use loop_gizmo_engine::Host;
use loop_gizmo_proto as proto;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Counting;
static ALLOCS: AtomicUsize = AtomicUsize::new(0);
thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if ARMED.with(|a| a.get()) {
            ALLOCS.fetch_add(1, Ordering::SeqCst);
        }
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if ARMED.with(|a| a.get()) {
            ALLOCS.fetch_add(1, Ordering::SeqCst);
        }
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        if ARMED.with(|a| a.get()) {
            ALLOCS.fetch_add(1, Ordering::SeqCst);
        }
        System.realloc(p, l, n)
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

const SR: f64 = 48_000.0;
const N: usize = 128;

struct Rig {
    h: Host,
    phase: f64,
}

impl Rig {
    fn new() -> Rig {
        Rig {
            h: Host::new(SR, 8.0),
            phase: 0.0,
        }
    }
    fn cmd(&mut self, c: Command) {
        assert!(self.h.command(proto::encode_command(c)));
    }
    /// `secs` of a 220 Hz tone (or silence); returns the output peak.
    fn run(&mut self, secs: f64, tone: bool) -> f32 {
        let blocks = (secs * SR / N as f64) as usize;
        let mut peak = 0.0f32;
        for _ in 0..blocks {
            for i in 0..N {
                let v = if tone {
                    (self.phase * std::f64::consts::TAU).sin() as f32 * 0.5
                } else {
                    0.0
                };
                self.phase = (self.phase + 220.0 / SR).fract();
                self.h.input(0)[i] = v;
                self.h.input(1)[i] = v;
            }
            self.h.process(N);
            for i in 0..N {
                peak = peak.max(self.h.output(0)[i].abs());
            }
        }
        peak
    }
    fn status(&mut self) -> loop_gizmo_core::Status {
        proto::decode_status(self.h.status().expect("status"))
    }
}

#[test]
fn record_overdub_undo_through_the_protocol() {
    let mut r = Rig::new();
    r.run(0.1, false);
    let s = r.status();
    assert_eq!(s.sample_rate, SR);
    assert_eq!(s.tracks[0].state, TrackState::Empty);

    r.cmd(Command::Press(0)); // REC
    r.run(2.0, true);
    let s = r.status();
    assert_eq!(s.tracks[0].state, TrackState::Rec);
    assert!(s.in_peak > 0.3, "input peak reported ({})", s.in_peak);
    assert_eq!(r.status().in_peak, 0.0, "peaks restart after each status");
    r.cmd(Command::Press(0)); // → DUB
    r.run(0.05, false);
    let s = r.status();
    assert_eq!(s.tracks[0].state, TrackState::Dub);
    assert!(s.master.len > 0);
    r.cmd(Command::Press(0)); // → PLAY
    let peak = r.run(1.0, false);
    assert_eq!(r.status().tracks[0].state, TrackState::Play);
    assert!(peak > 0.1, "the loop plays back ({peak})");

    // an overview came back for track 1
    let mut seen = false;
    while let Some(o) = r.h.next_overview() {
        seen |= proto::decode_overview(o).track == 0;
    }
    assert!(seen);

    r.cmd(Command::UndoRedo);
    r.run(0.05, false);
    let mut events = vec![];
    loop {
        let e = r.h.next_event();
        if e < 0 {
            break;
        }
        events.push(proto::decode_event([(e / 256) as u8, (e % 256) as u8]).unwrap());
    }
    assert!(!events.is_empty(), "undo reported an event");

    r.cmd(Command::Clear(0));
    r.run(0.05, false);
    assert_eq!(r.status().tracks[0].state, TrackState::Empty);
}

#[test]
fn restores_saved_settings() {
    let mut h = Host::new(SR, 2.0);
    let mut s = loop_gizmo_core::Settings::default();
    s.tracks[3].level = 0.25;
    s.pattern = 4;
    s.tempo = 99.0;
    proto::encode_settings(&s, h.settings_buffer());
    h.restore();
    h.process(N);
    let st = proto::decode_status(h.status().unwrap());
    assert_eq!(st.settings.tracks[3].level, 0.25);
    assert_eq!(st.settings.pattern, 4);
    assert_eq!(st.tempo, 99.0);
}

#[test]
fn bad_commands_are_refused() {
    let mut r = Rig::new();
    assert!(!r.h.command([proto::op::PRESS as f64, 9.0, 0.0, 0.0]));
    assert!(!r.h.command([250.0, 0.0, 0.0, 0.0]));
    assert!(r.h.status().is_none(), "no status before the first block");
}

#[test]
fn nothing_allocates_after_init() {
    let mut r = Rig::new();
    r.run(0.05, false);
    ARMED.with(|a| a.set(true));
    r.cmd(Command::RhythmToggle);
    r.cmd(Command::SetInputFx { on: true, bank: 0 });
    r.run(0.5, true);
    r.cmd(Command::Press(1));
    r.run(1.0, true);
    r.cmd(Command::Press(1));
    r.run(1.0, true);
    r.cmd(Command::Press(1));
    r.run(0.5, false);
    let _ = r.h.status();
    while r.h.next_overview().is_some() {}
    while r.h.next_event() >= 0 {}
    r.h.process(1000); // odd block size, split internally
    ARMED.with(|a| a.set(false));
    assert_eq!(ALLOCS.load(Ordering::SeqCst), 0);
}
