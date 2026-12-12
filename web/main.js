// Loop Gizmo Web — the page.
//
// a) Loads the panel (Rust + egui, pkg/loop_gizmo_gui.js) onto the canvas.
// b) POWER ON: AudioContext, microphone, the AudioWorklet with the engine
//    (engine.wasm), started from the settings and MAX LOOP LENGTH the panel
//    saved; screen wake lock; full screen on touch devices.
// c) Carries messages: panel commands → worklet (lgBridge.send), worklet
//    statuses / events / overviews → panel (lg_status, lg_event, …).
// d) Does what needs browser APIs, when the panel asks (lgBridge.*): IMPORT
//    (file picker, decoding), EXPORT (24-bit WAV download), a new engine for
//    MAX LOOP LENGTH, AUDIO SETTINGS (devices, mono input, output device),
//    LATENCY COMP AUTO from the latencies the browser reports.
import init, {
  start, lg_status, lg_event, lg_overview, lg_ready, lg_error, lg_popup, lg_devices,
  lg_saved_settings, lg_saved_max_loop,
} from './pkg/loop_gizmo_gui.js';

const VERSION = '0.4';
const MAX_LOOP_DEFAULT = 60; // seconds (the panel's MAX LOOP LENGTH choices: 30 s – 5 min)
const OP_SET_AUTO_LATENCY = 15; // loop-gizmo-proto op::SET_AUTO_LATENCY
const AUDIO_KEY = 'loop-gizmo-web/audio';
const IMPORT_CHUNK = 262144; // frames per message to the worklet

const $ = (id) => document.getElementById(id);
let ctx = null;     // AudioContext
let node = null;    // AudioWorkletNode
let stream = null;  // microphone
let source = null;  // MediaStreamAudioSourceNode
let maxLoopSeconds = MAX_LOOP_DEFAULT;
let latencySent = -1;
const exports = new Map(); // track → {frames, reverse, l, r, got}

function loadAudioConfig() {
  try {
    return { input: '', mono: false, output: '', ...JSON.parse(localStorage.getItem(AUDIO_KEY) || '{}') };
  } catch {
    return { input: '', mono: false, output: '' };
  }
}
let audio = loadAudioConfig();

const post = (m, t) => node && node.port.postMessage(m, t || []);

window.lgBridge = {
  send(op, a, b, c) { post({ type: 'cmd', m: [op, a, b, c] }); },
  importFile,
  exportTrack(track, frames) { post({ type: 'export', track, frames }); },
  maxLoop(seconds, settings) {
    post({ type: 'restart', maxLoopSeconds: seconds, settings: new Float64Array(settings) });
  },
  listDevices,
  applyAudio(json) { applyAudio(JSON.parse(json)); },
};

// Installable app + offline (sw.js); INSTALL AS APP where the browser offers it.
if ('serviceWorker' in navigator) {
  navigator.serviceWorker.register('sw.js').catch(() => {});
}
let installPrompt = null;
addEventListener('beforeinstallprompt', (e) => {
  e.preventDefault();
  installPrompt = e;
  $('install').hidden = false;
});
$('install').addEventListener('click', async () => {
  if (!installPrompt) return;
  installPrompt.prompt();
  await installPrompt.userChoice.catch(() => {});
  installPrompt = null;
  $('install').hidden = true;
});
addEventListener('appinstalled', () => { $('install').hidden = true; });

const canvas = $('panel');
await init({ module_or_path: 'pkg/loop_gizmo_gui_bg.wasm?v=' + VERSION });
start(canvas);

$('powerOn').addEventListener('click', powerOn);

// Touch devices (tablet, phone): full screen + landscape, asked for during a
// tap (browsers allow it only then). Back / swipe leaves full screen; the next
// tap on the panel asks again.
const TOUCH = matchMedia('(pointer: coarse)').matches;

function goFullscreen() {
  const el = document.documentElement;
  if (!TOUCH || document.fullscreenElement || !el.requestFullscreen) return;
  if (matchMedia('(display-mode: fullscreen)').matches) return; // installed app
  el.requestFullscreen({ navigationUI: 'hide' })
    .then(() => screen.orientation?.lock?.('landscape'))
    .catch(() => {}); // not allowed / not supported: stay as is
}

canvas.addEventListener('pointerdown', () => { if (node) goFullscreen(); });

// ------------------------------------------------------------------ start-up

async function powerOn() {
  goFullscreen(); // first, while the tap still counts as a user gesture
  const btn = $('powerOn');
  btn.disabled = true;
  const say = (t) => { $('powerMsg').textContent = t; };
  try {
    say('Starting audio…');
    ctx = new AudioContext({ latencyHint: 'interactive' });
    await setOutput(audio.output);
    const wasm = await (await fetch('engine.wasm?v=' + VERSION)).arrayBuffer();
    await ctx.audioWorklet.addModule('worklet.js?v=' + VERSION);
    maxLoopSeconds = lg_saved_max_loop() || MAX_LOOP_DEFAULT;
    node = new AudioWorkletNode(ctx, 'loop-gizmo', {
      numberOfInputs: 1,
      numberOfOutputs: 1,
      outputChannelCount: [2],
      channelCount: 2,
      channelCountMode: 'explicit', // a mono microphone feeds both sides
      channelInterpretation: 'speakers',
      processorOptions: { wasm, maxLoopSeconds, settings: lg_saved_settings(), mono: audio.mono },
    });
    node.port.onmessage = (e) => onMessage(e.data);
    node.connect(ctx.destination);
    if (!(await openMic(audio.input))) say('No microphone: running without input.');
    await ctx.resume();
    wakeLock();
    setInterval(sendAutoLatency, 2000); // output latency can change (Bluetooth, …)
  } catch (e) {
    say('Could not start: ' + e);
    btn.disabled = false;
  }
}

function onMessage(d) {
  if (d.type === 'status') {
    if (d.status) lg_status(d.status);
    for (const e of d.events) lg_event(e);
    for (const o of d.overviews) lg_overview(o);
    if (d.export) exportChunk(d.export);
  } else if (d.type === 'ready') {
    maxLoopSeconds = d.maxLoopSeconds;
    reportAudio(d.memoryMB);
    latencySent = -1;
    sendAutoLatency();
    if (!$('power').hidden) {
      $('power').hidden = true;
      canvas.focus(); // keyboard shortcuts go to the panel
    }
  } else if (d.type === 'restartFailed') {
    const s = d.maxLoopSeconds;
    lg_popup('NOT ENOUGH MEMORY FOR ' + (s % 60 === 0 ? s / 60 + ' MIN' : s + ' S'));
  } else if (d.type === 'error') {
    lg_error(d.message);
    $('power').hidden = false;
    $('powerMsg').textContent = 'Engine error: ' + d.message;
  }
}

let memoryMB = 0;
// Audio facts for the LCD (MICROPHONE) and the diagnostics.
function reportAudio(mb) {
  if (mb) memoryMB = mb;
  const ch = stream ? (stream.getAudioTracks()[0].getSettings().channelCount || 2) : 0;
  lg_ready(ctx.sampleRate, maxLoopSeconds, memoryMB, !!stream, audio.mono || ch === 1);
}

// ------------------------------------------------------------------ audio devices

// Opens the microphone ('' default, 'off' none, else a device id). True if open.
async function openMic(input) {
  if (stream) stream.getTracks().forEach((t) => t.stop());
  if (source) source.disconnect();
  stream = null;
  source = null;
  if (input === 'off') return false;
  const constraints = {
    echoCancellation: false,
    noiseSuppression: false,
    autoGainControl: false,
    channelCount: { ideal: 2 },
  };
  if (input) constraints.deviceId = { exact: input };
  try {
    stream = await navigator.mediaDevices.getUserMedia({ audio: constraints });
  } catch {
    if (!input) return false;
    // the saved device is gone: fall back to the default one
    try {
      delete constraints.deviceId;
      stream = await navigator.mediaDevices.getUserMedia({ audio: constraints });
    } catch {
      return false;
    }
  }
  source = ctx.createMediaStreamSource(stream);
  source.connect(node);
  return true;
}

async function setOutput(id) {
  if (!ctx.setSinkId) return;
  try {
    await ctx.setSinkId(id || '');
  } catch {
    // device gone: keep the current output
  }
}

function inputLatency() {
  if (!stream) return 0;
  const s = stream.getAudioTracks()[0].getSettings();
  return typeof s.latency === 'number' ? s.latency : 0;
}

function outputLatency() {
  return (ctx.baseLatency || 0) + (ctx.outputLatency || 0);
}

// LATENCY COMP AUTO: input + output latency as reported by the browser.
function sendAutoLatency() {
  if (!ctx) return;
  const samples = Math.round((inputLatency() + outputLatency()) * ctx.sampleRate);
  if (Math.abs(samples - latencySent) > ctx.sampleRate / 1000) {
    latencySent = samples;
    window.lgBridge.send(OP_SET_AUTO_LATENCY, samples, 0, 0);
  }
}

async function listDevices() {
  let list = [];
  try {
    list = await navigator.mediaDevices.enumerateDevices();
  } catch {
    // no device access: empty lists
  }
  const pick = (kind) => list
    .filter((d) => d.kind === kind && d.deviceId && d.deviceId !== 'default' && d.deviceId !== 'communications')
    .map((d) => ({ id: d.deviceId, label: d.label }));
  lg_devices(JSON.stringify({
    inputs: pick('audioinput'),
    outputs: pick('audiooutput'),
    sink: !!(ctx && ctx.setSinkId),
    config: audio,
    sample_rate: ctx ? ctx.sampleRate : 0,
    in_latency_ms: inputLatency() * 1000,
    out_latency_ms: ctx ? outputLatency() * 1000 : 0,
  }));
}

async function applyAudio(cfg) {
  const old = audio;
  audio = { input: cfg.input || '', mono: !!cfg.mono, output: cfg.output || '' };
  localStorage.setItem(AUDIO_KEY, JSON.stringify(audio));
  post({ type: 'mono', on: audio.mono });
  if (audio.output !== old.output) await setOutput(audio.output);
  let ok = !!stream;
  if (audio.input !== old.input || !stream) ok = await openMic(audio.input);
  reportAudio();
  latencySent = -1;
  sendAutoLatency();
  listDevices();
  lg_popup(audio.input === 'off' ? 'MICROPHONE OFF' : ok ? 'AUDIO SETTINGS APPLIED' : 'NO MICROPHONE');
}

// Screen wake lock: the screen stays on while the page is visible.
async function wakeLock() {
  try {
    if (navigator.wakeLock && document.visibilityState === 'visible') {
      await navigator.wakeLock.request('screen');
    }
  } catch {
    // not supported / refused (battery saver): the screen may sleep
  }
}
document.addEventListener('visibilitychange', () => { if (node) wakeLock(); });

// ------------------------------------------------------------------ IMPORT / EXPORT

function importFile(track) {
  const input = document.createElement('input');
  input.type = 'file';
  // audio types only: on Android, "audio/*" or video-capable types (.webm,
  // .opus) make Chrome offer the camera / recorder instead of the files
  input.accept = '.wav,.mp3,.flac,.ogg,.oga,.m4a,.aac,audio/wav,audio/x-wav,audio/mpeg,audio/flac,audio/ogg,audio/mp4,audio/aac';
  input.style.display = 'none';
  document.body.appendChild(input); // some browsers want it in the page
  input.onchange = async () => {
    input.remove();
    const f = input.files && input.files[0];
    if (!f) return;
    lg_popup(`LOADING > TRACK ${track + 1}`);
    let buf;
    try {
      // decodeAudioData also converts to the context's sample rate
      buf = await ctx.decodeAudioData(await f.arrayBuffer());
    } catch {
      lg_popup('CANNOT READ THIS FILE');
      return;
    }
    const maxFrames = Math.floor(maxLoopSeconds * ctx.sampleRate);
    const frames = Math.min(buf.length, maxFrames);
    if (frames === 0) {
      lg_popup('EMPTY FILE');
      return;
    }
    const l = buf.getChannelData(0);
    const r = buf.numberOfChannels > 1 ? buf.getChannelData(1) : l;
    post({ type: 'importBegin', track, frames });
    for (let off = 0; off < frames; off += IMPORT_CHUNK) {
      const n = Math.min(IMPORT_CHUNK, frames - off);
      const cl = l.slice(off, off + n);
      const cr = r.slice(off, off + n);
      post({ type: 'importChunk', offset: off, l: cl, r: cr }, [cl.buffer, cr.buffer]);
      await new Promise((res) => setTimeout(res, 4)); // let the audio thread breathe
    }
    post({ type: 'importEnd' });
    if (buf.length > maxFrames) lg_popup(`CUT TO ${maxLoopSeconds} S (MAX LOOP)`);
  };
  input.click();
}

function exportChunk(c) {
  let e = exports.get(c.track);
  if (!e || c.offset === 0) {
    e = { frames: c.frames, reverse: c.reverse, l: new Float32Array(c.frames), r: new Float32Array(c.frames), got: 0 };
    exports.set(c.track, e);
  }
  e.l.set(c.l, c.offset);
  e.r.set(c.r, c.offset);
  e.got = c.offset + c.l.length;
  if (e.got < e.frames) return;
  exports.delete(c.track);
  if (e.reverse) {
    e.l.reverse();
    e.r.reverse();
  }
  const blob = wav24(e.l, e.r, ctx.sampleRate);
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = `loop-gizmo-track${c.track + 1}.wav`;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(a.href), 60000);
  lg_popup(`TRACK ${c.track + 1} SAVED`);
}

// 24-bit stereo PCM WAV.
function wav24(l, r, rate) {
  const n = l.length;
  const data = n * 6;
  const b = new ArrayBuffer(44 + data);
  const v = new DataView(b);
  const str = (o, s) => { for (let i = 0; i < s.length; i++) v.setUint8(o + i, s.charCodeAt(i)); };
  str(0, 'RIFF'); v.setUint32(4, 36 + data, true); str(8, 'WAVE');
  str(12, 'fmt '); v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, 2, true);
  v.setUint32(24, rate, true); v.setUint32(28, rate * 6, true); v.setUint16(32, 6, true); v.setUint16(34, 24, true);
  str(36, 'data'); v.setUint32(40, data, true);
  const u8 = new Uint8Array(b);
  let o = 44;
  for (let i = 0; i < n; i++) {
    for (const x of [l[i], r[i]]) {
      const s = Math.round(Math.max(-1, Math.min(1, x)) * 8388607);
      u8[o] = s & 255; u8[o + 1] = (s >> 8) & 255; u8[o + 2] = (s >> 16) & 255;
      o += 3;
    }
  }
  return new Blob([b], { type: 'audio/wav' });
}
