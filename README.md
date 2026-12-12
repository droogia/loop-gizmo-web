# Loop Gizmo Web

**Version 0.4** · 6-track loop station in the browser

▶ **Live: [https://droogia.github.io/loop-gizmo-web/](https://droogia.github.io/loop-gizmo-web/)**

The web edition of **Loop Gizmo**, a 6-track loop station modelled on the workflow of a hardware tabletop looper (RC-505mkII style). Open the link and play: no install. It runs the **same audio engine** as the Loop Gizmo app (Windows standalone and VST3 / CLAP plugin), compiled to WebAssembly and running in the browser's audio thread (AudioWorklet).

It is meant for playing on its own, on a computer or an **Android tablet**: the DAW features of the plugin (host sync, multi-out, saving with the project) stay in the VST3. For those, use the app.

## Status

Version 0.4 is **milestone 4**: the tablet edition. It installs as an app and works offline; several fingers can play at once; a drag on the LCD works like the mouse wheel; press and hold on the LCD works like a right-click. Since 0.3: IMPORT / EXPORT, AUDIO SETTINGS, MAX LOOP LENGTH, LATENCY COMP (AUTO or measured with LATENCY TEST), TRIM, and the screen kept on while playing. Menu items that later versions bring are shown dark grey (tooltip: which version).

| # | Milestone | State |
|---|---|---|
| 1 | Engine in an AudioWorklet, GitHub Pages, test page | ✅ v0.1 |
| 2 | The app's panel (LCD, knobs, faders, pads) in the browser, mouse and keyboard | ✅ v0.2 |
| 3 | Browser audio: LATENCY COMP AUTO, AUDIO SETTINGS, MAX LOOP LENGTH, IMPORT / EXPORT, screen wake lock | ✅ v0.3 |
| 4 | Tablet: installable app (PWA), fit to the screen, long-press and drag, multi-touch | ✅ v0.4 |
| 5 | MEMORY in the browser, last session restored, EXPORT / IMPORT MEMORY (.zip, same layout as the app) | |
| 6 | MIDI control (notes and CCs), MIDI LEARN, MIDI MAP | |
| 7 | Manual (EN / IT), screenshots | v1.0 |

## Browsers

Chrome or Edge (Windows, Linux, macOS), Firefox, and **Chrome on Android**. MIDI control (milestone 6) works in Chrome, Edge and Firefox on computers and in Chrome on Android, not on iPhone / iPad. Use headphones when recording from a microphone; the browser asks for microphone access when you press POWER ON.

## Using it (0.4)

a) Open the link and press **POWER ON**; allow the microphone. On a tablet or phone the page also goes full screen in landscape (back leaves it; tap the panel to return). The screen stays on while the page is open.

b) The panel works as in the app (see the app's manual until this edition has its own, at 1.0): the big pad of each track records → overdubs → plays, ■ stops (hold 1 s: clear, a red ring counts down), MENU / LOOP / TRACK open the LCD pages (click an item to change it, Shift-click or right-click for the previous value, ◀ ▶ and ENTER work too), knobs turn with a vertical drag or the mouse wheel (double-click: default), faders follow the pointer.

c) Keyboard: `1`–`6` pads, `Q` `W` `E` `R` `T` `Y` stop (hold: clear), `Space` ALL START/STOP, `Z` UNDO/REDO, `B` RHYTHM, `G` TAP TEMPO, arrows ◀ ▶, `Enter` ENTER, `Esc` EXIT.

d) **TRACK → IMPORT AUDIO…** loads an audio file the browser can read (WAV, MP3, FLAC, OGG, M4A…) onto the track; **EXPORT WAV** downloads the track as a 24-bit stereo WAV (`loop-gizmo-trackN.wav`, in the browser's download folder).

e) **SYSTEM MENU → AUDIO SETTINGS…** (or MICROPHONE): microphone (or none), mono / stereo input, output device (where the browser allows it: Chrome / Edge on computers). The browser chooses the sample rate. The choices are kept for the next visit.

f) **SYSTEM MENU → MAX LOOP LENGTH**: 30 s, 1, 2, 3, 4 or 5 minutes per track (default 1 minute), only while all tracks are empty. Memory: about 280 MB per minute at 48 kHz; above 2 minutes the LCD shows how much, and a tablet may refuse (the LCD says so and nothing changes).

g) **LOOP → LATENCY COMP AUTO** uses the input + output latency the browser reports (checked every 2 s; shown in AUDIO SETTINGS).

h) The panel fits the window (landscape works best). Click the version text next to the logo for diagnostics (window size, pixel ratio, audio).

i) **Install as an app**: press **INSTALL AS APP** in the POWER ON box when the browser offers it (Chrome / Edge), or use the browser menu (Chrome on Android: ⋮ → *Add to home screen* / *Install app*). The installed app opens full screen in landscape and works **offline**. A new version is picked up the next time the page or app is opened while online.

j) **Touch** (tablet):
  - j.1) the first finger works like the mouse (pads, buttons, knobs, faders, LCD);
  - j.2) **more fingers at once**: pads (tap), ■ (touch = STOP, hold 1 s = CLEAR), FX, the bank buttons, ALL START/STOP, UNDO/REDO, TAP TEMPO, RHYTHM START/STOP (tap) and the faders (drag), e.g. hold a fader while tapping a pad;
  - j.3) **drag up / down on an LCD item** = mouse wheel on that item (next / previous value; scrolls the MIDI MAP list later);
  - j.4) **press and hold an LCD item** (0.6 s) = right-click (previous value);
  - j.5) held upright, the tablet asks to be turned sideways.

k) Not yet: MEMORY, and keeping the loops across visits (0.5); MIDI (0.6).

## Repository layout

| Path | Content |
|---|---|
| `engine/` | `loop-gizmo-engine`: the engine as a WebAssembly module for the AudioWorklet (`lg_*` functions, no JavaScript glue) |
| `gui/` | `loop-gizmo-gui`: the panel (egui / eframe), ported from the app's plugin editor (`panel.rs`, `lcd.rs`, `widgets.rs`) |
| `proto/` | `loop-gizmo-proto`: the messages between the page and the worklet (commands, status, events, waveform overviews as plain numbers); the MIDI map |
| `tools/build-site.sh` | Builds the site (`site/`): both WebAssembly modules, wasm-bindgen, the files of `web/` |
| `web/` | The page: `loop-gizmo.html` (`index.html` only forwards to it), `main.js`, `style.css`, `worklet.js` (the AudioWorklet processor), `sw.js` (service worker: offline, install), `manifest.webmanifest` and the icons |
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

- **0.4** — Milestone 4, tablet: installable app (web manifest, icons, service worker; INSTALL AS APP button where the browser offers it; opens full screen in landscape) that works offline; several fingers at once (pads, ■ with hold-to-clear, FX, banks, ALL START/STOP, UNDO/REDO, TAP TEMPO, RHYTHM, faders), and a held finger is no longer released when another one lifts; drag on an LCD item = mouse wheel; press and hold on an LCD item = right-click; a hint to turn the tablet when it is upright. The master track's M sits higher (app 1.4.1).
- **0.3.5** — From loop-gizmo-app 1.4: grey **M** on the master track's strip; LATENCY COMP choices up to 300 ms (a measured 112 ms now steps to 120 instead of AUTO).
- **0.3.4** — LOOP → LATENCY TEST (from loop-gizmo-app 1.3): six short beeps through the speaker, the microphone listens, LATENCY COMP is set to the measured round trip (for the tablet's late recordings).
- **0.3.3** — From loop-gizmo-app 1.2: TRIM in whole bars (strips show bars instead of beats); clearing the master track promotes the shortest untrimmed track that all other loops fit (leftmost if tied); a late REC press waits for the next loop start unless it is within about half a beat (12 % of a bar instead of 12 % of the master).
- **0.3.2** — TRIM per track (from loop-gizmo-app 1.1): START / END ◀ ▶ at the bottom right of each strip choose the beats that play (whole multiples or even divisions of the master loop, kept in step with it; trimmed-out parts dimmed in the waveform; not on the master track, no undo step). EXPORT WAV keeps only the part that plays.
- **0.3.1** — IMPORT AUDIO: the file picker lists only audio types, so Android no longer offers the camera.
- **0.3** — Milestone 3: IMPORT AUDIO (browser decoding, any rate) and EXPORT WAV (24-bit download), moved between page and engine in chunks; AUDIO SETTINGS window (microphone or none, mono / stereo input, output device where supported; kept for the next visit); MAX LOOP LENGTH 30 s – 5 min (default 1 min, kept; a new engine is built while the old one plays on, and a refusal for lack of memory changes nothing); LATENCY COMP AUTO from the browser's input + output latency, followed while it changes; screen wake lock; Esc / EXIT also close AUDIO SETTINGS; the panel's windows always dark.
- **0.2.1** — On touch devices (tablet, phone) POWER ON switches the page to full screen in landscape; a tap on the panel goes back to full screen after leaving it.
- **0.2** — Milestone 2: the app's panel in the browser (egui / eframe, ported from loop-gizmo-app 1.0): LCD with MAIN, LOOP, SYSTEM MENU and TRACK pages, knobs, faders, pads with progress rings, waveforms, pan meters, hold-to-clear, pop-ups, keyboard shortcuts; the panel fits the window; engine settings kept in the browser and restored at the next visit (the engine starts from them); items of later versions shown dark grey; LOOP → SYNC dropped (no DAW). The temporary test page is gone.
- **0.1** — Milestone 1: the Loop Gizmo engine (from loop-gizmo-app 1.0) compiled to WebAssembly and running in an AudioWorklet; message protocol between the page and the engine; temporary test page (POWER ON, six tracks with REC/PLAY and STOP / hold to clear, UNDO/REDO, ALL START/STOP, rhythm, tap tempo, pattern, input monitor, IN/OUT meters, reported latency); automatic build and publishing on GitHub Pages.

*Loop Gizmo is an independent project and is not affiliated with any hardware manufacturer.*
