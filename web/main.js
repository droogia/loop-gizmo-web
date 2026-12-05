// Loop Gizmo Web — the page.
//
// a) Loads the panel (Rust + egui, pkg/loop_gizmo_gui.js) onto the canvas.
// b) POWER ON: AudioContext, microphone, the AudioWorklet with the engine
//    (engine.wasm), started from the settings the panel saved.
// c) Carries messages: panel commands → worklet (lgBridge.send), worklet
//    statuses / events / overviews → panel (lg_status, lg_event, …).
import init, {
  start, lg_status, lg_event, lg_overview, lg_ready, lg_error, lg_saved_settings,
} from './pkg/loop_gizmo_gui.js';

const VERSION = '0.2.1';
const MAX_LOOP_SECONDS = 60; // milestone 3 makes it a setting (30 s – 5 min)
const OP_SET_AUTO_LATENCY = 15; // loop-gizmo-proto op::SET_AUTO_LATENCY

const $ = (id) => document.getElementById(id);
let node = null;

window.lgBridge = {
  send(op, a, b, c) {
    if (node) node.port.postMessage({ type: 'cmd', m: [op, a, b, c] });
  },
};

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
  el.requestFullscreen({ navigationUI: 'hide' })
    .then(() => screen.orientation?.lock?.('landscape'))
    .catch(() => {}); // not allowed / not supported: stay as is
}

canvas.addEventListener('pointerdown', () => { if (node) goFullscreen(); });

async function powerOn() {
  goFullscreen(); // first, while the tap still counts as a user gesture
  const btn = $('powerOn');
  btn.disabled = true;
  const say = (t) => { $('powerMsg').textContent = t; };
  try {
    say('Starting audio…');
    const ctx = new AudioContext({ latencyHint: 'interactive' });
    let stream = null;
    try {
      stream = await navigator.mediaDevices.getUserMedia({
        audio: {
          echoCancellation: false,
          noiseSuppression: false,
          autoGainControl: false,
          channelCount: { ideal: 2 },
        },
      });
    } catch (e) {
      say('No microphone (' + e.name + '): running without input.');
    }
    const wasm = await (await fetch('engine.wasm?v=' + VERSION)).arrayBuffer();
    await ctx.audioWorklet.addModule('worklet.js?v=' + VERSION);
    node = new AudioWorkletNode(ctx, 'loop-gizmo', {
      numberOfInputs: 1,
      numberOfOutputs: 1,
      outputChannelCount: [2],
      channelCount: 2,
      channelCountMode: 'explicit', // a mono microphone feeds both sides
      channelInterpretation: 'speakers',
      processorOptions: {
        wasm,
        maxLoopSeconds: MAX_LOOP_SECONDS,
        settings: lg_saved_settings(),
      },
    });
    node.port.onmessage = (e) => onMessage(e.data, ctx, stream);
    if (stream) ctx.createMediaStreamSource(stream).connect(node);
    node.connect(ctx.destination);
    await ctx.resume();
  } catch (e) {
    say('Could not start: ' + e);
    btn.disabled = false;
  }
}

function onMessage(d, ctx, stream) {
  if (d.type === 'status') {
    if (d.status) lg_status(d.status);
    for (const e of d.events) lg_event(e);
    for (const o of d.overviews) lg_overview(o);
  } else if (d.type === 'ready') {
    const ch = stream ? (stream.getAudioTracks()[0].getSettings().channelCount || 2) : 0;
    lg_ready(d.sampleRate, d.maxLoopSeconds, d.memoryMB, !!stream, ch === 1);
    sendAutoLatency(ctx, stream);
    $('power').hidden = true;
    canvas.focus(); // keyboard shortcuts go to the panel
  } else if (d.type === 'error') {
    lg_error(d.message);
    $('power').hidden = false;
    $('powerMsg').textContent = 'Engine error: ' + d.message;
  }
}

// LATENCY COMP AUTO: input + output latency as reported by the browser
// (milestone 3 refines this).
function sendAutoLatency(ctx, stream) {
  let input = 0;
  if (stream) {
    const s = stream.getAudioTracks()[0].getSettings();
    if (typeof s.latency === 'number') input = s.latency;
  }
  const out = (ctx.baseLatency || 0) + (ctx.outputLatency || 0);
  window.lgBridge.send(OP_SET_AUTO_LATENCY, Math.round((input + out) * ctx.sampleRate), 0, 0);
}
