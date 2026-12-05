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
use loop_gizmo_proto::Notice;
use std::collections::VecDeque;

use crate::audio_dialog::{AudioConfig, AudioDevices};

/// What the panel asks the page (JavaScript) to do.
#[derive(Clone, Debug, PartialEq)]
pub enum PageRequest {
    /// IMPORT AUDIO: file picker, decode, send to the worklet for this track.
    Import(u8),
    /// EXPORT WAV: track and its current length in frames.
    Export(u8, usize),
    /// New engine with this MAX LOOP LENGTH (s), started from these settings
    /// (flat `loop-gizmo-proto` layout).
    MaxLoop(u32, Vec<f64>),
    /// Refresh the device lists for AUDIO SETTINGS.
    ListDevices,
    ApplyAudio(AudioConfig),
}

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
    requests: Vec<PageRequest>,
    notices: VecDeque<Notice>,
    popups: VecDeque<String>,
    /// Devices and the current audio configuration (AUDIO SETTINGS).
    pub devices: Option<AudioDevices>,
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

    pub fn request(&mut self, r: PageRequest) {
        self.requests.push(r);
    }

    /// IMPORT / EXPORT news from the worklet host.
    pub fn next_notice(&mut self) -> Option<Notice> {
        self.notices.pop_front()
    }

    /// Messages from the page itself (file errors, saved files, …).
    pub fn next_popup(&mut self) -> Option<String> {
        self.popups.pop_front()
    }

    // ---------------------------------------------------- the platform side

    pub fn take_outgoing(&mut self) -> Vec<[f64; 4]> {
        std::mem::take(&mut self.outgoing)
    }

    pub fn take_requests(&mut self) -> Vec<PageRequest> {
        std::mem::take(&mut self.requests)
    }

    pub fn push_popup(&mut self, t: String) {
        self.popups.push_back(t);
    }

    /// An encoded status from the worklet (wrong lengths are ignored).
    pub fn push_status(&mut self, v: &[f64]) {
        if v.len() == proto::STATUS_LEN {
            self.status = Some(proto::decode_status(v));
        }
    }

    /// An event or notice as the worklet sends it: `code * 256 + track`.
    pub fn push_event(&mut self, e: i32) {
        if e >= 0 {
            let m = [(e >> 8) as u8, (e & 255) as u8];
            if let Some(ev) = proto::decode_event(m) {
                self.events.push_back(ev);
            } else if let Some(n) = proto::decode_notice(m) {
                self.notices.push_back(n);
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
        r.push_event(18 * 256 + 4);
        assert_eq!(r.next_event(), Some(Event::Undo(1)));
        assert_eq!(r.next_event(), None);
        assert_eq!(r.next_notice(), Some(Notice::ExportEmpty(4)));
        r.request(PageRequest::Import(2));
        assert_eq!(r.take_requests(), vec![PageRequest::Import(2)]);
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
