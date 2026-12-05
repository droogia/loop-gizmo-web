# Loop Gizmo Web

**Version 0.1** · 6-track loop station in the browser

▶ **Live: [https://droogia.github.io/loop-gizmo-web/](https://droogia.github.io/loop-gizmo-web/)**

The web edition of **Loop Gizmo**, a 6-track loop station modelled on the workflow of a hardware tabletop looper (RC-505mkII style). Open the link and play: no install. It runs the **same audio engine** as the Loop Gizmo app (Windows standalone and VST3 / CLAP plugin), compiled to WebAssembly and running in the browser's audio thread (AudioWorklet).

It is meant for playing on its own, on a computer or an **Android tablet**: the DAW features of the plugin (host sync, multi-out, saving with the project) stay in the VST3. For those, use the app.

## Status

Version 0.1 is **milestone 1**: the engine runs in the browser, published on GitHub Pages. The page is a **temporary test page** with plain buttons (record / overdub / play, stop and clear, undo, rhythm, tap tempo, input monitor, meters) to check audio and latency on a computer and on a tablet. The real panel, the same as the app's, arrives in 0.2.

| # | Milestone | State |
|---|---|---|
| 1 | Engine in an AudioWorklet, GitHub Pages, test page | ✅ v0.1 |
| 2 | The app's panel (LCD, knobs, faders, pads) in the browser, mouse and keyboard | next |
| 3 | Browser audio: LATENCY COMP AUTO, AUDIO SETTINGS, MAX LOOP LENGTH, IMPORT / EXPORT, screen wake lock | |
| 4 | Tablet: installable app (PWA), fit to the screen, long-press and drag, multi-touch | |
| 5 | MEMORY in the browser, last session restored, EXPORT / IMPORT MEMORY (.zip, same layout as the app) | |
| 6 | MIDI control (notes and CCs), MIDI LEARN, MIDI MAP | |
| 7 | Manual (EN / IT), screenshots | v1.0 |

## Browsers

Chrome or Edge (Windows, Linux, macOS), Firefox, and **Chrome on Android**. MIDI control (milestone 6) works in Chrome, Edge and Firefox on computers and in Chrome on Android, not on iPhone / iPad. Use headphones when recording from a microphone; the browser asks for microphone access when you press POWER ON.

## Using the test page (0.1)

a) Press **POWER ON** and allow the microphone.

b) Each track has a big **REC / PLAY** button (record → overdub → play; a stopped track plays) and **STOP** (hold 1 s to clear: the button fills up red). Keyboard: `1`–`6` and `Q` `W` `E` `R` `T` `Y`, `Space` ALL START/STOP, `Z` UNDO/REDO, `B` RHYTHM, `G` TAP TEMPO.

c) The top box shows the sample rate, the latency the browser reports (used by LATENCY COMP AUTO), the master loop, IN / OUT meters and the last engine message.

d) MAX LOOP LENGTH is fixed at 60 seconds per track in this version (about 276 MB of memory at 48 kHz).

## Repository layout

| Path | Content |
|---|---|
| `engine/` | `loop-gizmo-engine`: the engine as a WebAssembly module for the AudioWorklet (`lg_*` functions, no JavaScript glue) |
| `proto/` | `loop-gizmo-proto`: the messages between the page and the worklet (commands, status, events, waveform overviews as plain numbers) |
| `web/` | The page: `loop-gizmo.html` (`index.html` only forwards to it), `main.js`, `style.css`, `worklet.js` (the AudioWorklet processor) |
| `.github/workflows/ci.yml` | Tests, builds the WebAssembly engine and publishes the site on GitHub Pages |
| `CLAUDE.md` | Rules and architecture notes for future work |

The engine itself (`loop-gizmo-core`) is not copied here: the build takes it from [droogia/loop-gizmo-app](https://github.com/droogia/loop-gizmo-app) at a fixed commit (see `Cargo.toml`).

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
cargo test --workspace
cargo build --release --target wasm32-unknown-unknown -p loop-gizmo-engine
```

Then copy `web/` to a folder, add `target/wasm32-unknown-unknown/release/loop_gizmo_engine.wasm` to it as `engine.wasm`, and serve the folder over HTTP (for example `python -m http.server`): the microphone and AudioWorklet need `http://localhost` or HTTPS, not a `file://` page.

## Licence

GPL-3.0-or-later (see `LICENSE`), as the Loop Gizmo app.

## Version history

- **0.1** — Milestone 1: the Loop Gizmo engine (from loop-gizmo-app 1.0) compiled to WebAssembly and running in an AudioWorklet; message protocol between the page and the engine; temporary test page (POWER ON, six tracks with REC/PLAY and STOP / hold to clear, UNDO/REDO, ALL START/STOP, rhythm, tap tempo, pattern, input monitor, IN/OUT meters, reported latency); automatic build and publishing on GitHub Pages.

*Loop Gizmo is an independent project and is not affiliated with any hardware manufacturer.*
