# Loop Gizmo Web

**Version 0.2.1** · 6-track loop station in the browser

▶ **Live: [https://droogia.github.io/loop-gizmo-web/](https://droogia.github.io/loop-gizmo-web/)**

The web edition of **Loop Gizmo**, a 6-track loop station modelled on the workflow of a hardware tabletop looper (RC-505mkII style). Open the link and play: no install. It runs the **same audio engine** as the Loop Gizmo app (Windows standalone and VST3 / CLAP plugin), compiled to WebAssembly and running in the browser's audio thread (AudioWorklet).

It is meant for playing on its own, on a computer or an **Android tablet**: the DAW features of the plugin (host sync, multi-out, saving with the project) stay in the VST3. For those, use the app.

## Status

Version 0.2 is **milestone 2**: the app's panel (LCD with its menus, knobs, faders, the six track strips with waveforms and progress rings) runs in the browser, drawn with the same code as the app, and plays with the mouse and the computer keyboard. The engine settings are kept in the browser and come back at the next visit. Menu items that later versions bring are shown dark grey (tooltip: which version).

| # | Milestone | State |
|---|---|---|
| 1 | Engine in an AudioWorklet, GitHub Pages, test page | ✅ v0.1 |
| 2 | The app's panel (LCD, knobs, faders, pads) in the browser, mouse and keyboard | ✅ v0.2 |
| 3 | Browser audio: LATENCY COMP AUTO, AUDIO SETTINGS, MAX LOOP LENGTH, IMPORT / EXPORT, screen wake lock | |
| 4 | Tablet: installable app (PWA), fit to the screen, long-press and drag, multi-touch | |
| 5 | MEMORY in the browser, last session restored, EXPORT / IMPORT MEMORY (.zip, same layout as the app) | |
| 6 | MIDI control (notes and CCs), MIDI LEARN, MIDI MAP | |
| 7 | Manual (EN / IT), screenshots | v1.0 |

## Browsers

Chrome or Edge (Windows, Linux, macOS), Firefox, and **Chrome on Android**. MIDI control (milestone 6) works in Chrome, Edge and Firefox on computers and in Chrome on Android, not on iPhone / iPad. Use headphones when recording from a microphone; the browser asks for microphone access when you press POWER ON.

## Using it (0.2)

a) Open the link and press **POWER ON**; allow the microphone.

b) The panel works as in the app (see the app's manual until this edition has its own, at 1.0): the big pad of each track records → overdubs → plays, ■ stops (hold 1 s: clear, a red ring counts down), MENU / LOOP / TRACK open the LCD pages (click an item to change it, Shift-click or right-click for the previous value, ◀ ▶ and ENTER work too), knobs turn with a vertical drag or the mouse wheel (double-click: default), faders follow the pointer.

c) Keyboard: `1`–`6` pads, `Q` `W` `E` `R` `T` `Y` stop (hold: clear), `Space` ALL START/STOP, `Z` UNDO/REDO, `B` RHYTHM, `G` TAP TEMPO, arrows ◀ ▶, `Enter` ENTER, `Esc` EXIT.

d) The panel fits the window (landscape works best). On a tablet or phone, POWER ON also switches to full screen in landscape (back leaves it; tap the panel to return). Click the version text next to the logo for diagnostics (window size, pixel ratio, audio).

e) Not yet: AUDIO SETTINGS, MAX LOOP LENGTH (fixed at 1 minute per track, about 280 MB of memory at 48 kHz), IMPORT / EXPORT (0.3); tablet touch extras (0.4); MEMORY (0.5); MIDI (0.6).

## Repository layout

| Path | Content |
|---|---|
| `engine/` | `loop-gizmo-engine`: the engine as a WebAssembly module for the AudioWorklet (`lg_*` functions, no JavaScript glue) |
| `gui/` | `loop-gizmo-gui`: the panel (egui / eframe), ported from the app's plugin editor (`panel.rs`, `lcd.rs`, `widgets.rs`) |
| `proto/` | `loop-gizmo-proto`: the messages between the page and the worklet (commands, status, events, waveform overviews as plain numbers); the MIDI map |
| `tools/build-site.sh` | Builds the site (`site/`): both WebAssembly modules, wasm-bindgen, the files of `web/` |
| `web/` | The page: `loop-gizmo.html` (`index.html` only forwards to it), `main.js`, `style.css`, `worklet.js` (the AudioWorklet processor) |
| `.github/workflows/ci.yml` | Tests, builds the WebAssembly engine and publishes the site on GitHub Pages |
| `CLAUDE.md` | Rules and architecture notes for future work |

The engine itself (`loop-gizmo-core`) is not copied here: the build takes it from [droogia/loop-gizmo-app](https://github.com/droogia/loop-gizmo-app) at a fixed commit (see `Cargo.toml`). The panel files are ported from the app (they depend on the plugin framework there); `CLAUDE.md` records from which app version.

## Building

### On GitHub (normal way)

Every push to `main` runs the tests, builds the engine and publishes the site. One-time setup, already needed because loop-gizmo-app is private:

a) Create a key pair (Git Bash or PowerShell): `ssh-keygen -t ed25519 -f loop-gizmo-key -N ""`.

b) **loop-gizmo-app** → Settings → Deploy keys → Add deploy key: paste `loop-gizmo-key.pub`, leave "Allow write access" off.

c) **loop-gizmo-web** → Settings → Secrets and variables → Actions → New repository secret: name `APP_DEPLOY_KEY`, value: the contents of `loop-gizmo-key`. Then delete both files.

d) **loop-gizmo-web** → Settings → Pages → Source: **GitHub Actions**.

To run the build again by hand: Actions → CI → Run workflow.

### Locally (optional)

With Rust installed and read access to loop-gizmo-app:

```
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version <the wasm-bindgen version in Cargo.lock>
cargo test --workspace
./tools/build-site.sh
```

Then serve the `site/` folder over HTTP (for example `cd site` and `python -m http.server`) and open `http://localhost:8000/`: the microphone and AudioWorklet need `http://localhost` or HTTPS, not a `file://` page. On Windows run the script from Git Bash.

## Licence

GPL-3.0-or-later (see `LICENSE`), as the Loop Gizmo app.

## Version history

- **0.2.1** — On touch devices (tablet, phone) POWER ON switches the page to full screen in landscape; a tap on the panel goes back to full screen after leaving it.
- **0.2** — Milestone 2: the app's panel in the browser (egui / eframe, ported from loop-gizmo-app 1.0): LCD with MAIN, LOOP, SYSTEM MENU and TRACK pages, knobs, faders, pads with progress rings, waveforms, pan meters, hold-to-clear, pop-ups, keyboard shortcuts; the panel fits the window; engine settings kept in the browser and restored at the next visit (the engine starts from them); items of later versions shown dark grey; LOOP → SYNC dropped (no DAW). The temporary test page is gone.
- **0.1** — Milestone 1: the Loop Gizmo engine (from loop-gizmo-app 1.0) compiled to WebAssembly and running in an AudioWorklet; message protocol between the page and the engine; temporary test page (POWER ON, six tracks with REC/PLAY and STOP / hold to clear, UNDO/REDO, ALL START/STOP, rhythm, tap tempo, pattern, input monitor, IN/OUT meters, reported latency); automatic build and publishing on GitHub Pages.

*Loop Gizmo is an independent project and is not affiliated with any hardware manufacturer.*
