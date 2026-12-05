//! # Loop Gizmo engine module for the AudioWorklet
//!
//! Built as a plain `wasm32-unknown-unknown` module without any JavaScript
//! glue: `web/worklet.js` instantiates it inside the AudioWorklet and calls
//! the `lg_*` functions below. The [`Engine`] *and* its [`Controller`] live
//! here, on the audio thread: the page sends commands with `postMessage`, the
//! worklet passes them to [`lg_cmd`], and statuses, events and waveform
//! overviews go back the same way (layouts in `loop-gizmo-proto`).
//!
//! Real-time rules as in the app: after [`lg_init`] nothing here allocates.
//! All exported functions run on the audio thread, one at a time.

use loop_gizmo_core::{AudioIo, Clip, Controller, Engine, EngineConfig, Job, Returned};
use loop_gizmo_proto as proto;
use std::cell::UnsafeCell;

/// Largest block handled in one engine call; longer blocks are split.
pub const MAX_BLOCK: usize = 4096;

/// Notices waiting for the page (more are dropped).
const NOTICES: usize = 16;

/// An exported track being handed to the page in chunks.
struct Export {
    track: u8,
    clip: Box<Clip>,
    frames: usize,
    reverse: bool,
    sent: usize,
}

/// A zeroed clip, or None if the memory cannot grow (instead of aborting).
fn try_clip(frames: usize) -> Option<Box<Clip>> {
    let mut l: Vec<f32> = Vec::new();
    let mut r: Vec<f32> = Vec::new();
    l.try_reserve_exact(frames).ok()?;
    r.try_reserve_exact(frames).ok()?;
    l.resize(frames, 0.0);
    r.resize(frames, 0.0);
    Some(Box::new(Clip { l, r }))
}

/// Everything the module owns once initialised.
pub struct Host {
    engine: Box<Engine>,
    ctl: Controller,
    in_l: Box<[f32]>,
    in_r: Box<[f32]>,
    out_l: Box<[f32]>,
    out_r: Box<[f32]>,
    status: Box<[f64]>,
    overview: Box<[f32]>,
    settings: Box<[f64]>,
    have_status: bool,
    in_peak: f32,
    out_peak: f32,
    /// IMPORT: the clip the page is filling.
    import: Option<(u8, Box<Clip>)>,
    export: Option<Export>,
    notices: [[u8; 2]; NOTICES],
    n_notices: usize,
}

impl Host {
    pub fn new(sample_rate: f64, max_loop_seconds: f64) -> Host {
        let (engine, ctl) = Engine::new(EngineConfig {
            sample_rate,
            max_loop_seconds,
            ..Default::default()
        });
        let z = || vec![0.0f32; MAX_BLOCK].into_boxed_slice();
        Host {
            engine: Box::new(engine),
            ctl,
            in_l: z(),
            in_r: z(),
            out_l: z(),
            out_r: z(),
            status: vec![0.0; proto::STATUS_LEN].into_boxed_slice(),
            overview: vec![0.0; proto::OVERVIEW_LEN].into_boxed_slice(),
            settings: vec![0.0; proto::SETTINGS_LEN].into_boxed_slice(),
            have_status: false,
            in_peak: 0.0,
            out_peak: 0.0,
            import: None,
            export: None,
            notices: [[0; 2]; NOTICES],
            n_notices: 0,
        }
    }

    fn notice(&mut self, n: proto::Notice) {
        if self.n_notices < NOTICES {
            self.notices[self.n_notices] = proto::encode_notice(n);
            self.n_notices += 1;
        }
    }

    // ---------------------------------------------------- IMPORT / EXPORT
    //
    // These run on the audio thread when the page asks (user actions); the
    // clip allocation is the one exception to "no allocation after init".

    /// Prepares a clip of `frames` for track `track`; the page then writes
    /// into `import_buffer` and calls `import_commit`.
    pub fn import_begin(&mut self, track: u8, frames: usize) -> bool {
        if track as usize >= loop_gizmo_core::NUM_TRACKS || frames == 0 {
            return false;
        }
        if self.import.is_some() {
            self.notice(proto::Notice::Busy(track));
            return false;
        }
        match try_clip(frames) {
            Some(c) => {
                self.import = Some((track, c));
                true
            }
            None => {
                self.notice(proto::Notice::NoMemory(track));
                false
            }
        }
    }

    pub fn import_buffer(&mut self, ch: u32) -> Option<&mut [f32]> {
        let (_, c) = self.import.as_mut()?;
        Some(if ch == 0 { &mut c.l } else { &mut c.r })
    }

    /// Hands the filled clip to the engine.
    pub fn import_commit(&mut self) -> bool {
        let Some((track, clip)) = self.import.take() else {
            return false;
        };
        if self.ctl.send_job(Job::Import { track, clip }).is_err() {
            self.notice(proto::Notice::Busy(track));
            return false;
        }
        true
    }

    /// Asks the engine for track `track` (its current length `frames`).
    pub fn export_request(&mut self, track: u8, frames: usize) -> bool {
        if track as usize >= loop_gizmo_core::NUM_TRACKS {
            return false;
        }
        if frames == 0 {
            self.notice(proto::Notice::ExportEmpty(track));
            return false;
        }
        if self.export.is_some() {
            self.notice(proto::Notice::Busy(track));
            return false;
        }
        let Some(clip) = try_clip(frames) else {
            self.notice(proto::Notice::NoMemory(track));
            return false;
        };
        if self.ctl.send_job(Job::Export { track, clip }).is_err() {
            self.notice(proto::Notice::Busy(track));
            return false;
        }
        true
    }

    /// The export being handed over: (track, frames, reverse, frames sent).
    pub fn export_state(&self) -> Option<(u8, usize, bool, usize)> {
        self.export
            .as_ref()
            .map(|e| (e.track, e.frames, e.reverse, e.sent))
    }

    /// Channel `ch` of the export from the first frame not sent yet.
    pub fn export_rest(&self, ch: u32) -> &[f32] {
        match &self.export {
            Some(e) => {
                let c = if ch == 0 { &e.clip.l } else { &e.clip.r };
                &c[e.sent..e.frames]
            }
            None => &[],
        }
    }

    /// `n` more frames were copied out; frees the clip at the end.
    pub fn export_advance(&mut self, n: usize) {
        if let Some(e) = self.export.as_mut() {
            e.sent = (e.sent + n).min(e.frames);
            if e.sent >= e.frames {
                self.export = None;
            }
        }
    }

    fn returned(&mut self) {
        while let Some(r) = self.ctl.next_returned() {
            match r {
                Returned::Imported { track, ok, .. } => {
                    self.notice(proto::Notice::Imported { track, ok })
                }
                Returned::Exported {
                    track, frames: 0, ..
                } => self.notice(proto::Notice::ExportEmpty(track)),
                Returned::Exported {
                    track,
                    clip,
                    frames,
                    reverse,
                } => {
                    let frames = frames.min(clip.frames());
                    self.export = Some(Export {
                        track,
                        clip,
                        frames,
                        reverse,
                        sent: 0,
                    })
                }
                Returned::Snapshot { .. } => {}
            }
        }
    }

    pub fn input(&mut self, ch: u32) -> &mut [f32] {
        if ch == 0 {
            &mut self.in_l
        } else {
            &mut self.in_r
        }
    }

    pub fn output(&self, ch: u32) -> &[f32] {
        if ch == 0 {
            &self.out_l
        } else {
            &self.out_r
        }
    }

    /// Buffer for [`Host::restore`] (`SETTINGS_LEN` numbers).
    pub fn settings_buffer(&mut self) -> &mut [f64] {
        &mut self.settings
    }

    /// Starts the engine from the settings in the settings buffer (saved by
    /// the page). Call before the first block.
    pub fn restore(&mut self) {
        let s = proto::decode_settings(&self.settings);
        self.engine.restore(&s, 0);
    }

    /// Runs the engine on the first `n` frames of the input buffers.
    pub fn process(&mut self, n: usize) {
        let n = n.min(MAX_BLOCK);
        let mut pos = 0;
        while pos < n {
            // the engine pushes one status per call: keep calls ≤ 128 frames
            // apart so the peaks and the timing look like a 128-frame host
            let end = (pos + 128).min(n);
            let mut io = AudioIo {
                in_l: &self.in_l[pos..end],
                in_r: &self.in_r[pos..end],
                out_l: &mut self.out_l[pos..end],
                out_r: &mut self.out_r[pos..end],
                aux: None,
            };
            self.engine.process(&mut io, &[]);
            pos = end;
            // drain the status queue every block and keep the peak maxima,
            // which the engine resets with each status
            if let Some(s) = self.ctl.poll() {
                self.in_peak = self.in_peak.max(s.in_peak);
                self.out_peak = self.out_peak.max(s.out_peak);
                self.have_status = true;
            }
        }
        self.returned();
    }

    pub fn command(&mut self, m: [f64; 4]) -> bool {
        match proto::decode_command(m) {
            Some(c) => self.ctl.send(c),
            None => false,
        }
    }

    /// Encodes the newest status (peaks = maxima since the previous call).
    pub fn status(&mut self) -> Option<&[f64]> {
        if !self.have_status {
            return None;
        }
        let mut s = *self.ctl.poll()?;
        s.in_peak = self.in_peak;
        s.out_peak = self.out_peak;
        self.in_peak = 0.0;
        self.out_peak = 0.0;
        proto::encode_status(&s, &mut self.status);
        Some(&self.status)
    }

    /// `code * 256 + track` of the next engine event or host notice, or -1.
    pub fn next_event(&mut self) -> i32 {
        if let Some(e) = self.ctl.next_event() {
            let [c, k] = proto::encode_event(e);
            return c as i32 * 256 + k as i32;
        }
        if self.n_notices > 0 {
            let [c, k] = self.notices[0];
            self.notices.copy_within(1..self.n_notices, 0);
            self.n_notices -= 1;
            return c as i32 * 256 + k as i32;
        }
        -1
    }

    pub fn next_overview(&mut self) -> Option<&[f32]> {
        let o = self.ctl.next_overview()?;
        proto::encode_overview(&o, &mut self.overview);
        Some(&self.overview)
    }
}

// ---------------------------------------------------------------------------
// exported functions (the worklet's interface)
// ---------------------------------------------------------------------------

struct Global(UnsafeCell<Option<Host>>);
// The module runs on one thread (the AudioWorklet's); the exports are
// never re-entered.
unsafe impl Sync for Global {}
static HOST: Global = Global(UnsafeCell::new(None));

#[allow(clippy::mut_from_ref)]
fn host() -> Option<&'static mut Host> {
    // SAFETY: single-threaded module, no re-entrancy (see `Global`).
    unsafe { (*HOST.0.get()).as_mut() }
}

/// Allocates the engine: about 2 × 2 × 4 bytes × rate × seconds per track.
/// Returns 1. Out of memory aborts the module (the worklet reports it).
#[no_mangle]
pub extern "C" fn lg_init(sample_rate: f64, max_loop_seconds: f64) -> i32 {
    let h = Host::new(sample_rate, max_loop_seconds);
    // SAFETY: as in `host`.
    unsafe { *HOST.0.get() = Some(h) };
    1
}

/// Address of the settings buffer (`SETTINGS_LEN` doubles) for `lg_restore`.
#[no_mangle]
pub extern "C" fn lg_settings_ptr() -> *mut f64 {
    host().map_or(std::ptr::null_mut(), |h| h.settings_buffer().as_mut_ptr())
}

#[no_mangle]
pub extern "C" fn lg_settings_len() -> u32 {
    proto::SETTINGS_LEN as u32
}

/// Starts the engine from the settings written to `lg_settings_ptr`.
#[no_mangle]
pub extern "C" fn lg_restore() {
    if let Some(h) = host() {
        h.restore();
    }
}

/// Address of the input buffer of channel 0 (L) or 1 (R), `MAX_BLOCK` floats.
#[no_mangle]
pub extern "C" fn lg_in_ptr(ch: u32) -> *mut f32 {
    host().map_or(std::ptr::null_mut(), |h| h.input(ch).as_mut_ptr())
}

/// Address of the output buffer of channel 0 (L) or 1 (R), `MAX_BLOCK` floats.
#[no_mangle]
pub extern "C" fn lg_out_ptr(ch: u32) -> *const f32 {
    host().map_or(std::ptr::null(), |h| h.output(ch).as_ptr())
}

#[no_mangle]
pub extern "C" fn lg_max_block() -> u32 {
    MAX_BLOCK as u32
}

#[no_mangle]
pub extern "C" fn lg_process(n: u32) {
    if let Some(h) = host() {
        h.process(n as usize);
    }
}

/// Queues a command (`loop-gizmo-proto` layout). 1 = queued, 0 = refused.
#[no_mangle]
pub extern "C" fn lg_cmd(op: f64, a: f64, b: f64, c: f64) -> i32 {
    host().is_some_and(|h| h.command([op, a, b, c])) as i32
}

/// Address of the newest encoded status (`lg_status_len` doubles), or 0.
#[no_mangle]
pub extern "C" fn lg_status() -> *const f64 {
    host()
        .and_then(|h| h.status())
        .map_or(std::ptr::null(), |s| s.as_ptr())
}

/// IMPORT: prepares `frames` for `track`. 1 = ready (write the channels at
/// `lg_import_ptr`, then `lg_import_commit`), 0 = refused (a notice says why).
#[no_mangle]
pub extern "C" fn lg_import_begin(track: u32, frames: u32) -> i32 {
    host().is_some_and(|h| h.import_begin(track.min(255) as u8, frames as usize)) as i32
}

#[no_mangle]
pub extern "C" fn lg_import_ptr(ch: u32) -> *mut f32 {
    host()
        .and_then(|h| h.import_buffer(ch))
        .map_or(std::ptr::null_mut(), |b| b.as_mut_ptr())
}

#[no_mangle]
pub extern "C" fn lg_import_commit() -> i32 {
    host().is_some_and(|h| h.import_commit()) as i32
}

/// EXPORT: asks the engine for `track` (`frames` = its current length).
#[no_mangle]
pub extern "C" fn lg_export_request(track: u32, frames: u32) -> i32 {
    host().is_some_and(|h| h.export_request(track.min(255) as u8, frames as usize)) as i32
}

/// Track being exported, or -1.
#[no_mangle]
pub extern "C" fn lg_export_track() -> i32 {
    host()
        .and_then(|h| h.export_state())
        .map_or(-1, |(t, ..)| t as i32)
}

#[no_mangle]
pub extern "C" fn lg_export_frames() -> u32 {
    host()
        .and_then(|h| h.export_state())
        .map_or(0, |(_, f, ..)| f as u32)
}

#[no_mangle]
pub extern "C" fn lg_export_reverse() -> i32 {
    host()
        .and_then(|h| h.export_state())
        .is_some_and(|(_, _, r, _)| r) as i32
}

/// Frames already copied out.
#[no_mangle]
pub extern "C" fn lg_export_sent() -> u32 {
    host()
        .and_then(|h| h.export_state())
        .map_or(0, |(.., s)| s as u32)
}

/// Channel `ch` from the first frame not copied out yet.
#[no_mangle]
pub extern "C" fn lg_export_ptr(ch: u32) -> *const f32 {
    host().map_or(std::ptr::null(), |h| h.export_rest(ch).as_ptr())
}

#[no_mangle]
pub extern "C" fn lg_export_advance(n: u32) {
    if let Some(h) = host() {
        h.export_advance(n as usize);
    }
}

#[no_mangle]
pub extern "C" fn lg_status_len() -> u32 {
    proto::STATUS_LEN as u32
}

#[no_mangle]
pub extern "C" fn lg_next_event() -> i32 {
    host().map_or(-1, |h| h.next_event())
}

/// Address of the next encoded overview (`lg_overview_len` floats), or 0.
#[no_mangle]
pub extern "C" fn lg_next_overview() -> *const f32 {
    host()
        .and_then(|h| h.next_overview())
        .map_or(std::ptr::null(), |o| o.as_ptr())
}

#[no_mangle]
pub extern "C" fn lg_overview_len() -> u32 {
    proto::OVERVIEW_LEN as u32
}
