# Loop Gizmo Web — notes for future work

## Repository rules

- Work only on `main`: no branches, no pull requests. One clear commit per milestone (small fix-up commits are fine).
- At the end of each milestone: commit, push, wait for the CI run, report to the owner with a short manual test checklist, and **wait for approval** before the next milestone.
- `README.md` (English only) carries the **Live** link (`https://droogia.github.io/loop-gizmo-web/`), the version (`**Version X.Y**`) and a version history (`- **X.Y** — …`).
- From milestone 7: `MANUAL.md` (English) and `MANUAL.it.md` (Italian), always aligned (same sections, numbering, version; changed in the same commit). Panel/control names stay in English in both. They are adapted from loop-gizmo-app's manuals. Screenshots in `docs/`.
- Versioning: `0.<milestone>` for milestones 1–6, `1.0` at milestone 7, then `1.x`. Bump `Cargo.toml` (workspace), README, `VERSION` in `web/main.js` (cache-busting query of the worklet and the wasm) and the page title / header, and the manuals once they exist.
- Ask the owner before decisions that are costly to reverse (formats, frameworks, licence).
- Answers to the owner: end every long message with **"What changes for you"** (build commands, URLs, settings, or "nothing changes"). Option lists as a), b), c) with b.1), b.2). If a message looks truncated, ask before acting.
- Owner: two 28" 4K monitors at Windows scale 150 % (base text ≥ 14 px, prefer larger), a weaker test PC (Lenovo all-in-one, Intel graphics, 2560×1440), and an **Android tablet** (main target). This session cannot run a browser, audio or the wasm32 target: test natively, let CI build the wasm, give the owner checklists.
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
2. 0.2 — port of the app's egui panel (`panel.rs`, `lcd.rs`, `widgets.rs`) to the browser (eframe, WebGL), mouse + keyboard; settings kept in browser storage.
3. 0.3 — LATENCY COMP AUTO from browser latencies, AUDIO SETTINGS (input device, mono/stereo, output where supported), MAX LOOP LENGTH, IMPORT (decodeAudioData) / EXPORT WAV (download), Screen Wake Lock.
4. 0.4 — PWA (manifest, service worker, offline), fit to screen (landscape; portrait hint), long-press = right-click, drag = wheel, multi-touch (egui `Event::Touch`).
5. 0.5 — MEMORY (99 slots, IndexedDB, `navigator.storage.persist()`), autosave / restore of the last session, EXPORT / IMPORT MEMORY zip.
6. 0.6 — Web MIDI input, the app's `Mapper` in the worklet, MIDI LEARN, MIDI MAP.
7. 1.0 — manuals EN / IT, screenshots, README. Pending question for then: a GitHub Release with the app's Windows files for friends (loop-gizmo-app is private, so a Release would go in this repo).

## Shared engine

- `loop-gizmo-core` comes from **droogia/loop-gizmo-app** (private) as a cargo git dependency at a fixed `rev` (workspace `Cargo.toml`); currently app **1.0**, commit `8a65d837`. Never copy it here. To pick up engine fixes, move `rev` forward and run the tests. The owner's rule: the app's code stays put (no refactors there for the web).
- CI reads the private repo with a read-only **deploy key**: secret `APP_DEPLOY_KEY` here, public key in loop-gizmo-app → Deploy keys; `webfactory/ssh-agent` + `url.insteadOf` rewrite https → ssh, `CARGO_NET_GIT_FETCH_WITH_CLI=true`. This session reads it over https through its own git access.
- From milestone 2 the GUI files are **ported** (copied and adapted) from loop-gizmo-app's `plugin/src/` because they depend on nih-plug there. Record here, per file, the app commit it was ported from, so later fixes can be carried over in both directions (owner accepted this; keep files easy to compare: same names, same structure).

## Architecture

- Workspace: `proto/` (crate `loop-gizmo-proto`) and `engine/` (crate `loop-gizmo-engine`, `cdylib` + `rlib`). Release profile: `opt-level 3`, LTO, `panic = "abort"`.
- `engine/src/lib.rs` — `Host` (engine + controller + preallocated I/O, status and overview buffers) and the exported `lg_*` functions: `lg_init(sr, max_loop_s)` (allocates; out of memory traps, the worklet reports `START: …`), `lg_in_ptr/lg_out_ptr(ch)` (`MAX_BLOCK` = 4096 floats each), `lg_process(n)` (splits into ≤ 128-frame engine calls, drains the status queue every call and keeps the in/out peak maxima), `lg_cmd(op, a, b, c)` (1 = queued), `lg_status()` (pointer to `STATUS_LEN` f64, peaks = maxima since the previous call), `lg_next_event()` (`code*256 + track`, -1 none), `lg_next_overview()` (pointer to `OVERVIEW_LEN` f32 or 0). Global state in a `Sync` `UnsafeCell` (single-threaded module). Tests: `engine/tests/host.rs` (record / overdub / undo through the protocol, bad commands, **no allocation after init** with a counting allocator).
- `proto/src/lib.rs` — command codec (`op::*` codes, never renumber; decoding validates ranges and drops bad messages, levels are clamped), flat status / settings layout (`STATUS_LEN` 134, `SETTINGS_LEN` 58, `ST_*` indices), events (`[code, track]`), overviews (`[track, len, content×256, live×256]` f32). Round-trip tests; `js_constants` checks that `web/main.js` uses the same numbers.
- `web/worklet.js` — `AudioWorkletProcessor` `loop-gizmo`: gets the wasm bytes in `processorOptions`, instantiates them (async; silence until ready), copies input (mono → both sides) in / output out through `Float32Array` views (recreated if the memory buffer changes), posts `{type:'status', status, events, overviews}` every `round(sr/128/60)` blocks (newest overview per track, buffers transferred), `{type:'ready', …}`, `{type:'error', message}`.
- `web/loop-gizmo.html` is the page; `web/index.html` is only a helper that forwards to it (owner's convention for GitHub Pages: the main HTML file keeps its own name).
- `web/main.js` (milestone 1 only) — POWER ON (AudioContext `latencyHint: 'interactive'`, getUserMedia with echo cancellation / noise suppression / AGC off, node with `channelCountMode: 'explicit'` so a mono mic feeds both sides), auto latency = track `latency` setting + `baseLatency` + `outputLatency`, pointer-event buttons (multi-touch), hold-to-clear (1 s, Stop on press, Clear at 1 s as in the app), keyboard shortcuts as in the app.
- CI (`.github/workflows/ci.yml`): fmt, clippy `-D warnings`, tests, wasm build, `site/` = `web/` + `engine.wasm`, `upload-pages-artifact` + `deploy-pages` (Pages source: GitHub Actions). `workflow_dispatch` for manual re-runs.

## Status (2026-12-05)

- Milestone 1 (0.1) pushed; waiting for the owner's deploy-key / Pages setup and test.
