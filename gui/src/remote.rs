//! The engine as the panel sees it in the browser.
//!
//! In the app the panel holds the engine's `Controller` (same process). Here
//! the engine and its controller run in the AudioWorklet, so [`Remote`] has
//! the same methods the ported panel calls (`poll`, `next_event`,
//! `next_overview`, `send`) and is fed by the worklet's messages: the
//! platform layer (`web.rs` in the browser, the native preview in tests)
//! calls the `push_*` methods and drains [`Remote::take_outgoing`].

use loop_gizmo_core::{Command, Event, Overview, Status};
use loop_gizmo_proto as proto;
use std::collections::VecDeque;

/// What the page knows about the audio side once POWER ON succeeded.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioReady {
    pub sample_rate: f64,
    pub max_loop_s: f64,
    pub memory_mb: f64,
    /// A microphone is connected.
    pub mic: bool,
    pub mono_in: bool,
}

#[derive(Default)]
pub struct Remote {
    status: Option<Status>,
    events: VecDeque<Event>,
    overviews: VecDeque<Overview>,
    outgoing: Vec<[f64; 4]>,
    pub ready: Option<AudioReady>,
    /// Engine / audio error text (shown instead of the panel).
    pub error: Option<String>,
}

impl Remote {
    // ---------------------------------------------------- the Controller side

    /// The newest status, if the engine runs.
    pub fn poll(&mut self) -> Option<&Status> {
        self.status.as_ref()
    }

    pub fn next_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    pub fn next_overview(&mut self) -> Option<Overview> {
        self.overviews.pop_front()
    }

    /// Queues a command for the worklet. Always succeeds (the worklet's own
    /// queue may still drop it when full, as the app's controller would).
    pub fn send(&mut self, c: Command) -> bool {
        self.outgoing.push(proto::encode_command(c));
        true
    }

    // ---------------------------------------------------- the platform side

    pub fn take_outgoing(&mut self) -> Vec<[f64; 4]> {
        std::mem::take(&mut self.outgoing)
    }

    /// An encoded status from the worklet (wrong lengths are ignored).
    pub fn push_status(&mut self, v: &[f64]) {
        if v.len() == proto::STATUS_LEN {
            self.status = Some(proto::decode_status(v));
        }
    }

    /// An event as the worklet sends it: `code * 256 + track`.
    pub fn push_event(&mut self, e: i32) {
        if e >= 0 {
            if let Some(ev) = proto::decode_event([(e >> 8) as u8, (e & 255) as u8]) {
                self.events.push_back(ev);
            }
        }
    }

    pub fn push_overview(&mut self, v: &[f32]) {
        if v.len() == proto::OVERVIEW_LEN {
            // keep only the newest of each track
            let o = proto::decode_overview(v);
            self.overviews.retain(|x| x.track != o.track);
            self.overviews.push_back(o);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_in_and_out() {
        let mut r = Remote::default();
        assert!(r.poll().is_none());
        r.send(Command::Press(2));
        assert_eq!(r.take_outgoing(), vec![[1.0, 2.0, 0.0, 0.0]]);
        assert!(r.take_outgoing().is_empty());
        r.push_event(3 * 256 + 1);
        r.push_event(-1);
        assert_eq!(r.next_event(), Some(Event::Undo(1)));
        assert_eq!(r.next_event(), None);
        r.push_status(&[0.0; 3]);
        assert!(r.poll().is_none(), "wrong length ignored");
        let mut v = vec![0.0; proto::OVERVIEW_LEN];
        v[0] = 2.0;
        r.push_overview(&v);
        v[1] = 100.0;
        r.push_overview(&v);
        let o = r.next_overview().unwrap();
        assert_eq!((o.track, o.len), (2, 100));
        assert!(r.next_overview().is_none());
    }
}
