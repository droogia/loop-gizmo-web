# Loop Gizmo Web — notes for future work

## Repository rules

- Work only on `main`: no branches, no pull requests. One clear commit per milestone (small fix-up commits are fine).
- At the end of each milestone: commit, push, wait for the CI run, report to the owner with a short manual test checklist, and **wait for approval** before the next milestone.
- `README.md` (English only) carries the **Live** link (`https://droogia.github.io/loop-gizmo-web/`), the version (`**Version X.Y**`) and a version history (`- **X.Y** — …`).
- From milestone 7: `MANUAL.md` (English) and `MANUAL.it.md` (Italian), always aligned (same sections, numbering, version; changed in the same commit). Panel/control names stay in English in both. They are adapted from loop-gizmo-app's manuals. Screenshots in `docs/`.
- Versioning: `0.<milestone>` for milestones 1–6, `1.0` at milestone 7, then `1.x`. Bump `Cargo.toml` (workspace; the panel shows `CARGO_PKG_VERSION`), README, `VERSION` in `web/main.js` (cache-busting query of the worklet and the wasm files), the title and the POWER ON box in `web/loop-gizmo.html`, and the manuals once they exist.
- Ask the owner before decisions that are costly to reverse (formats, frameworks, licence).
- Answers to the owner: end every long message with **"What changes for you"** (build commands, URLs, settings, or "nothing changes"). Option lists as a), b), c) with b.1), b.2). If a message looks truncated, ask before acting.
- Owner: two 28" 4K monitors at Windows scale 150 % (base text ≥ 14 px, prefer larger), a weaker test PC (Lenovo all-in-one, Intel graphics, 2560×1440), and an **Android tablet** (main target). Give the owner a test checklist per milestone (real audio, latency, touch, MIDI can only be judged there).
- Licence GPL-3.0-or-later (as the app).

## Goals (agreed with the owner, 2026-12-05)

- A web edition used **on its own**, without a DAW: on the owner's Android tablet, and for friends who try it from a link (and later download the VST3 / standalone if they want more).
- UI as close as possible to the app's panel; features that make no sense in this use can be dropped.
- Dropped: host SYNC, MIDI clock (never), Program Change, VIEW FIX and the size squares (the panel fits the screen), multi-out, MK3 knob pages, DAW state, ASIO.
- Kept: the whole looper, LCD menus, IMPORT / EXPORT, MEMORY (browser storage), keyboard shortcuts, MIDI control by notes and CCs with MIDI LEARN and MIDI MAP (Web MIDI: Chrome / Edge / Firefox desktop, Chrome Android; tablet is Android only).
- Decisions: MAX LOOP LENGTH 30 s – 5 min, default 1 min, LCD warning above 2 min; GUI ↔ engine by `postMessage` (engine + controller both in the worklet, stable Rust, no cross-origin isolation); last session saved automatically and restored; EXPORT / IMPORT MEMORY as `.zip` with the app's slot layout (`settings.json` + `trackK.wav`); multi-touch on the tablet.
- Old prototype repo `droogia/loop-gizmo` stays as it is (not touched from here).

## Milestones

1. ✅ 0.1 — workspace, engine in an AudioWorklet, protocol, CI + Pages, temporary HTML test page.
2. ✅ 0.2 — port of the app's egui panel (`panel.rs`, `lcd.rs`, `widgets.rs`) to the browser (eframe, WebGL), mouse + keyboard; settings kept in browser storage.
3. 0.3 — LATENCY COMP AUTO from browser latencies, AUDIO SETTINGS (input device, mono/stereo, output where supported), MAX LOOP LENGTH, IMPORT (decodeAudioData) / EXPORT WAV (download), Screen Wake Lock.
4. 0.4 — PWA (manifest, service worker, offline), fit to screen (landscape; portrait hint), long-press = right-click, drag = wheel, multi-touch (egui `Event::Touch`).
5. 0.5 — MEMORY (99 slots, IndexedDB, `navigator.storage.persist()`), autosave / restore of the last session, EXPORT / IMPORT MEMORY zip.
6. 0.6 — Web MIDI input, the app's `Mapper` in the worklet, MIDI LEARN, MIDI MAP.
7. 1.0 — manuals EN / IT, screenshots, README. Pending question for then: a GitHub Release with the app's Windows files for friends (loop-gizmo-app is private, so a Release would go in this repo).

## Shared engine

- `loop-gizmo-core` comes from **droogia/loop-gizmo-app** (private) as a cargo git dependency at a fixed `rev` (workspace `Cargo.toml`); currently app **1.0**, commit `8a65d837`. Never copy it here. To pick up engine fixes, move `rev` forward and run the tests. The owner's rule: the app's code stays put (no refactors there for the web).
- CI reads the private repo with a read-only **deploy key**: secret `APP_DEPLOY_KEY` here, public key in loop-gizmo-app → Deploy keys; `webfactory/ssh-agent` + `url.insteadOf` rewrite https → ssh, `CARGO_NET_GIT_FETCH_WITH_CLI=true`. This session reads it over https through its own git access.
- From milestone 2 the GUI files are **ported** (copied and adapted) from loop-gizmo-app's `plugin/src/` because they depend on nih-plug there. Keep them easy to compare (same names, structure, order); carry fixes over in both directions (owner accepted this). Each file's header says where it came from.

### Ported files (from loop-gizmo-app commit `8a65d837`, app 1.0)

| Web file | App file | Changes |
|---|---|---|
| `proto/src/midi.rs` | `plugin/src/midi.rs` | none (Mapper unused until 0.6) |
| `gui/src/widgets.rs` | `plugin/src/widgets.rs` | imports only (`crate::params` stand-ins) |
| `gui/src/lcd.rs` | `plugin/src/lcd.rs` | LOOP → SYNC removed (LOOP page has 4 items); `AudioInfo { mic, mono_in }`; `Ctx` without `sync` / `standalone_input`; MICROPHONE = browser input, opens AUDIO SETTINGS; `not_yet()` table greys out items of later milestones (remove entries as features land); `max_loop_text`; MEMORY hints say browser / .zip |
| `gui/src/panel.rs` | `plugin/src/panel.rs` | engine = `st.remote`; no DAW params for pattern / FX type / tempo (so `sync_engine_params` only reloads bank amounts); no host-tempo popup; IMPORT / EXPORT, MEMORY tasks, MIDI LEARN menu / feedback / mirror removed for now (bring back from the app in 0.3 / 0.5 / 0.6); `message()` instead of `waiting()` |
| `gui/src/params.rs` | `plugin/src/params.rs` | rewritten: nih-plug stand-ins (`FloatParam`, `BoolParam`, `ParamSetter`) + `ParamSync` (the plugin's `sync_params`) + `apply_settings`; MAX LOOP choices 30 s – 5 min, default 1 min |
| `gui/src/editor.rs` | `plugin/src/editor.rs` | rewritten: `App` (fit + centre zoom, hidden utility strip kept in the design so positions match, settings persistence), same `GuiState` names, same style |

## Architecture

- Workspace: `proto/` (crate `loop-gizmo-proto`), `engine/` (crate `loop-gizmo-engine`, `cdylib` + `rlib`) and `gui/` (crate `loop-gizmo-gui`, `cdylib` + `rlib`; egui 0.31 as the app; eframe 0.31 only on wasm32, so native builds / tests need no windowing libraries). Release profile: `opt-level 3`, LTO, `panic = "abort"`.
- Page start-up: `web/loop-gizmo.html` → `main.js` (ES module) loads `pkg/loop_gizmo_gui.js` (wasm-bindgen output) and calls `start(canvas)`; the POWER ON box (HTML, so the click is a real user gesture) creates the AudioContext, asks for the mic, adds `worklet.js` and the node with `processorOptions { wasm, maxLoopSeconds, settings: lg_saved_settings() }`. Worklet messages go to the panel through `lg_status / lg_event / lg_overview / lg_ready / lg_error`; panel commands come back through `window.lgBridge.send(op, a, b, c)`.
- `gui/src/web.rs` (wasm32 only) — exports above, thread-local inbox drained at each frame into `Remote`, `LocalStorage`, `eframe::WebRunner`. `gui/src/remote.rs` — `Remote`: the controller's methods (`poll`, `next_event`, `next_overview`, `send`) for the ported panel + `push_*` / `take_outgoing` for the platform layer; `AudioReady`. `gui/src/editor.rs` — `App::frame`: zoom = fit (BASE_W − STRIP_W) × BASE_H, centred (origin may be negative), panel, `ParamSync`, settings saved to localStorage key `loop-gizmo-web/settings` (JSON of core `Settings`, ≤ 1/s); `App::new` applies the saved settings to the params and records them (dry sync); the worklet starts the engine from the same settings (`lg_restore`), so nothing is sent at start.
- `engine/src/lib.rs` — `Host` (engine + controller + preallocated I/O, status and overview buffers) and the exported `lg_*` functions: `lg_init(sr, max_loop_s)` (allocates; out of memory traps, the worklet reports `START: …`), `lg_in_ptr/lg_out_ptr(ch)` (`MAX_BLOCK` = 4096 floats each), `lg_process(n)` (splits into ≤ 128-frame engine calls, drains the status queue every call and keeps the in/out peak maxima), `lg_cmd(op, a, b, c)` (1 = queued), `lg_status()` (pointer to `STATUS_LEN` f64, peaks = maxima since the previous call), `lg_next_event()` (`code*256 + track`, -1 none), `lg_next_overview()` (pointer to `OVERVIEW_LEN` f32 or 0), `lg_settings_ptr/len()` + `lg_restore()` (start from saved settings). Global state in a `Sync` `UnsafeCell` (single-threaded module). Tests: `engine/tests/host.rs` (record / overdub / undo through the protocol, bad commands, **no allocation after init** with a counting allocator).
- `proto/src/lib.rs` — command codec (`op::*` codes, never renumber; decoding validates ranges and drops bad messages, levels are clamped), flat status / settings layout (`STATUS_LEN` 134, `SETTINGS_LEN` 58, `ST_*` indices), events (`[code, track]`), overviews (`[track, len, content×256, live×256]` f32). Round-trip tests. JavaScript does not decode anything: it passes the arrays between worklet and panel.
- `web/worklet.js` — `AudioWorkletProcessor` `loop-gizmo`: gets the wasm bytes in `processorOptions`, instantiates them (async; silence until ready), copies input (mono → both sides) in / output out through `Float32Array` views (recreated if the memory buffer changes), posts `{type:'status', status, events, overviews}` every `round(sr/128/60)` blocks (newest overview per track, buffers transferred), `{type:'ready', …}`, `{type:'error', message}`.
- `web/loop-gizmo.html` is the page; `web/index.html` is only a helper that forwards to it (owner's convention for GitHub Pages: the main HTML file keeps its own name).
- `web/main.js` — POWER ON (AudioContext `latencyHint: 'interactive'`, getUserMedia with echo cancellation / noise suppression / AGC off, node with `channelCountMode: 'explicit'` so a mono mic feeds both sides), auto latency = track `latency` setting + `baseLatency` + `outputLatency` (refined in 0.3), canvas focus after start (keyboard). Touch devices (`pointer: coarse`): `requestFullscreen` + `screen.orientation.lock('landscape')` at POWER ON and at any later tap on the canvas while not full screen.
- CI (`.github/workflows/ci.yml`): fmt, clippy `-D warnings`, tests, wasm-bindgen-cli at the Cargo.lock version (taiki-e/install-action), `tools/build-site.sh` (engine + gui wasm, wasm-bindgen `--target web` into `site/pkg`, `web/` files), `upload-pages-artifact` + `deploy-pages` (Pages source: GitHub Actions). `workflow_dispatch` for manual re-runs.

## Testing in this session (works, use it)

- The sandbox cannot download the wasm32 target, but it can build it from source: the Rust `library/` of the installed rustc (1.97.0, commit 2d8144b) is sparse-cloned from GitHub to `/tmp/rustsrc/rust/library` (plus the `library/backtrace` submodule at its pinned commit) and linked as `$(rustc --print sysroot)/lib/rustlib/src/rust/library`. Then `RUSTC_BOOTSTRAP=1 CARGO_FLAGS="-Zbuild-std=std,panic_abort" ./tools/build-site.sh` (clippy for wasm32: `RUSTC_BOOTSTRAP=1 cargo clippy --release --target wasm32-unknown-unknown -Zbuild-std=std,panic_abort -p loop-gizmo-gui -- -D warnings`). wasm-bindgen-cli: `cargo install wasm-bindgen-cli --version <Cargo.lock>`. Redo the clone after a new session (/tmp is not kept).
- Browser tests: `/usr/bin/google-chrome` + Python Playwright, serving `site/` with `python3 -m http.server`. Chrome flags: `--use-fake-ui-for-media-stream --use-fake-device-for-media-stream --autoplay-policy=no-user-gesture-required --enable-unsafe-swiftshader`. For a pixel ratio ≠ 1 use `--force-device-scale-factor=1.5 --window-size=W,H` and `new_page(no_viewport=True)`: Playwright's `device_scale_factor` emulation does not update `devicePixelContentBoxSize`, so eframe sizes the canvas wrong and clicks land 1.5× off (a test artefact, not a bug). Clicks: move the mouse first, then down / wait ~60 ms / up (an instant `mouse.click` without a prior move is not seen by egui). Software GL draws a 2.5K canvas slowly (hundreds of ms per frame): wait generously before screenshots. Design → CSS coordinates: `z = min(w/1476, h/932)`, `ox = (w/z − 1476)/2 − 24`, CSS = ((x + ox)·z, y·z) for the window's `innerWidth/innerHeight`.

## Status (2026-12-05)

- Milestone 1 (0.1) approved by the owner (deploy key + Pages set up, everything tested OK).
- Milestone 2 (0.2) tested OK by the owner on Windows Chrome and an Android phone; 0.2.1 added full screen + landscape on touch devices (owner's request). No tablet at hand yet. Owner: plan nothing phone-specific (the tablet is the target).
- Loops are not kept across reloads until 0.5 (owner noticed; expected).
