// Loop Gizmo Web — milestone 1 test page.
// Starts the audio, loads the engine into the AudioWorklet and drives it with
// plain HTML buttons. Replaced by the real panel in milestone 2.
'use strict';

const VERSION = '0.1';
const MAX_LOOP_SECONDS = 60; // milestone 3 makes it a setting (30 s – 5 min)

// Command codes and status indices: crate loop-gizmo-proto (must match).
const OP = {
  PRESS: 1, STOP: 2, CLEAR: 3, UNDO_REDO: 4, ALL_START_STOP: 5,
  RHYTHM_TOGGLE: 6, TAP_TEMPO: 8, NEXT_PATTERN: 10, SET_AUTO_LATENCY: 15,
  SET_MONITOR: 16,
};
const STATUS_LEN = 134;
const ST = {
  FRAME: 0, SAMPLE_RATE: 1, MASTER_LEN: 2, BARS: 5, TEMPO: 6, RHYTHM_ON: 7,
  LATENCY: 9, TEMPO_LOCKED: 12, IN_PEAK: 14, OUT_PEAK: 15, SETTINGS: 16,
  TRACKS: 74, TRACK_LEN: 10,
};
const STATES = ['EMPTY', 'WAIT', 'REC', 'DUB', 'PLAY', 'STOP'];
const PATTERNS = ['ROCK', 'POP', 'FUNK', 'SHUFFLE', 'HIPHOP', '4 FLOOR', 'METRO',
  'REGGAE', 'BOSSA', 'DISCO', 'BREAK'];
const EVENTS = {
  1: (k) => `TRACK ${k + 1} CLEARED`,
  2: () => 'TEMPO LOCKED',
  3: (k) => `UNDO TRACK ${k + 1}`,
  4: (k) => `REDO TRACK ${k + 1}`,
  5: () => 'NOTHING TO UNDO',
  6: (k) => `TRACK ${k + 1}: MAX LENGTH`,
  7: (k) => `TRACK ${k + 1}: LOOP TOO LONG`,
};
const HOLD_TO_CLEAR_MS = 1000;

const $ = (id) => document.getElementById(id);
let ctx = null;
let node = null;
let status = null;
let peakIn = 0;
let peakOut = 0;

function cmd(op, a = 0, b = 0, c = 0) {
  if (node) node.port.postMessage({ type: 'cmd', m: [op, a, b, c] });
}

// ---------------------------------------------------------------- start-up

$('powerOn').addEventListener('click', powerOn);

async function powerOn() {
  const btn = $('powerOn');
  btn.disabled = true;
  const say = (t) => { $('powerMsg').textContent = t; };
  try {
    say('Starting audio…');
    ctx = new AudioContext({ latencyHint: 'interactive' });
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
      processorOptions: { wasm, maxLoopSeconds: MAX_LOOP_SECONDS },
    });
    node.port.onmessage = (e) => onMessage(e.data, stream);
    if (stream) ctx.createMediaStreamSource(stream).connect(node);
    node.connect(ctx.destination);
    await ctx.resume();
  } catch (e) {
    say('Could not start: ' + e);
    btn.disabled = false;
  }
}

function onMessage(d, stream) {
  if (d.type === 'ready') {
    $('power').hidden = true;
    $('main').hidden = false;
    const ch = stream ? (stream.getAudioTracks()[0].getSettings().channelCount || '?') : 0;
    $('audioInfo').textContent =
      `${d.sampleRate} Hz · input ${stream ? ch + ' ch' : 'none'} · ` +
      `max loop ${d.maxLoopSeconds} s · engine memory ${d.memoryMB} MB`;
    sendAutoLatency(stream);
  } else if (d.type === 'error') {
    $('power').hidden = false;
    $('powerMsg').textContent = 'Engine error: ' + d.message;
  } else if (d.type === 'status') {
    if (d.status && d.status.length === STATUS_LEN) {
      status = d.status;
      peakIn = Math.max(peakIn, status[ST.IN_PEAK]);
      peakOut = Math.max(peakOut, status[ST.OUT_PEAK]);
    }
    for (const e of d.events) {
      const f = EVENTS[e >> 8];
      if (f) $('lastEvent').textContent = f(e & 255);
    }
  }
}

// LATENCY COMP AUTO: input + output latency as reported by the browser.
// Milestone 3 refines this and shows it on the LCD.
function sendAutoLatency(stream) {
  const sr = ctx.sampleRate;
  let input = 0;
  if (stream) {
    const s = stream.getAudioTracks()[0].getSettings();
    if (typeof s.latency === 'number') input = s.latency;
  }
  const out = (ctx.baseLatency || 0) + (ctx.outputLatency || 0);
  const samples = Math.round((input + out) * sr);
  cmd(OP.SET_AUTO_LATENCY, samples);
  $('latInfo').textContent =
    `in ${(input * 1000).toFixed(1)} ms + out ${(out * 1000).toFixed(1)} ms → ` +
    `AUTO ${(samples / sr * 1000).toFixed(1)} ms`;
}

// ---------------------------------------------------------------- buttons

function hold(el, down, up) {
  // pointer events: every finger is separate, so several buttons work at once
  el.addEventListener('pointerdown', (e) => {
    e.preventDefault();
    el.setPointerCapture(e.pointerId);
    el.classList.add('down');
    down();
  });
  const end = () => { el.classList.remove('down'); if (up) up(); };
  el.addEventListener('pointerup', end);
  el.addEventListener('pointercancel', end);
}

const stopHold = [];

function stopDown(k) {
  cmd(OP.STOP, k);
  const btn = $('stop' + k);
  const t0 = performance.now();
  stopHold[k] = { t0, done: false };
  btn.classList.add('holding');
}

function stopUp(k) {
  const btn = $('stop' + k);
  stopHold[k] = null;
  btn.classList.remove('holding');
  btn.style.removeProperty('--hold');
}

function buildTracks() {
  const box = $('tracks');
  for (let k = 0; k < 6; k++) {
    const d = document.createElement('div');
    d.className = 'track st-EMPTY';
    d.id = 'trk' + k;
    d.innerHTML =
      `<h2>${k + 1}</h2><div class="state" id="state${k}">EMPTY</div>` +
      `<div class="bar"><div id="bar${k}"></div></div>` +
      `<div id="len${k}" class="len">&nbsp;</div>` +
      `<button class="pad" id="pad${k}">REC / PLAY</button>` +
      `<button class="stop" id="stop${k}">STOP<small>hold: CLEAR</small></button>`;
    box.appendChild(d);
    hold(d.querySelector('.pad'), () => cmd(OP.PRESS, k));
    hold(d.querySelector('.stop'), () => stopDown(k), () => stopUp(k));
  }
}
buildTracks();

const GLOBAL = {
  undo: () => cmd(OP.UNDO_REDO),
  all: () => cmd(OP.ALL_START_STOP),
  rhythm: () => cmd(OP.RHYTHM_TOGGLE),
  tap: () => cmd(OP.TAP_TEMPO),
  pattern: () => cmd(OP.NEXT_PATTERN),
  monitor: () => cmd(OP.SET_MONITOR, status && status[ST.SETTINGS + 3] ? 0 : 1),
};
for (const el of document.querySelectorAll('[data-op]')) {
  hold(el, GLOBAL[el.dataset.op]);
}

// Keyboard (as in the app): 1–6 pads, Q W E R T Y stop (hold: clear),
// Space ALL START/STOP, Z UNDO/REDO, B RHYTHM, G TAP TEMPO.
const STOP_KEYS = 'qwerty';
window.addEventListener('keydown', (e) => {
  if (e.repeat || !node) return;
  const k = e.key.toLowerCase();
  if (k >= '1' && k <= '6') cmd(OP.PRESS, +k - 1);
  else if (STOP_KEYS.includes(k) && k.length === 1) stopDown(STOP_KEYS.indexOf(k));
  else if (k === ' ') { e.preventDefault(); GLOBAL.all(); }
  else if (k === 'z') GLOBAL.undo();
  else if (k === 'b') GLOBAL.rhythm();
  else if (k === 'g') GLOBAL.tap();
});
window.addEventListener('keyup', (e) => {
  const k = e.key.toLowerCase();
  if (STOP_KEYS.includes(k) && k.length === 1) stopUp(STOP_KEYS.indexOf(k));
});

// ---------------------------------------------------------------- display

function meter(el, peak) {
  const db = peak > 0 ? 20 * Math.log10(peak) : -60;
  el.style.width = Math.max(0, Math.min(100, (db + 60) / 60 * 100)) + '%';
  el.style.background = db > -3 ? 'var(--rec)' : db > -12 ? 'var(--dub)' : 'var(--play)';
}

function draw() {
  requestAnimationFrame(draw);
  const now = performance.now();
  // hold-to-clear countdown
  for (let k = 0; k < 6; k++) {
    const h = stopHold[k];
    if (!h || h.done) continue;
    const p = (now - h.t0) / HOLD_TO_CLEAR_MS;
    $('stop' + k).style.setProperty('--hold', Math.min(100, p * 100) + '%');
    if (p >= 1) {
      h.done = true;
      cmd(OP.CLEAR, k);
    }
  }
  if (!status) return;
  const s = status;
  const sr = s[ST.SAMPLE_RATE];
  const frame = s[ST.FRAME];
  meter($('mIn'), peakIn);
  meter($('mOut'), peakOut);
  peakIn *= 0.85;
  peakOut *= 0.85;
  const mlen = s[ST.MASTER_LEN];
  $('loopInfo').textContent =
    `tempo ${s[ST.TEMPO].toFixed(1)} BPM${s[ST.TEMPO_LOCKED] ? ' (locked)' : ''} · ` +
    (mlen ? `master ${(mlen / sr).toFixed(2)} s, ${s[ST.BARS]} bar(s)` : 'no master loop') +
    ` · latency comp ${(s[ST.LATENCY] / sr * 1000).toFixed(1)} ms`;
  $('rhyBtn').classList.toggle('lit', !!s[ST.RHYTHM_ON]);
  $('tapBtn').disabled = !!s[ST.TEMPO_LOCKED];
  const mon = !!s[ST.SETTINGS + 3];
  $('monBtn').classList.toggle('lit', mon);
  $('monState').textContent = mon ? 'ON' : 'OFF';
  $('patName').textContent = PATTERNS[s[ST.SETTINGS + 7]] || '?';
  for (let k = 0; k < 6; k++) {
    const b = ST.TRACKS + k * ST.TRACK_LEN;
    const st = STATES[s[b]] || 'EMPTY';
    const len = s[b + 1];
    const origin = s[b + 2];
    const recOrigin = s[b + 3];
    const recTarget = s[b + 4];
    $('trk' + k).className = 'track st-' + st;
    $('state' + k).textContent = st;
    let p = 0;
    let text = len ? `${(len / sr).toFixed(2)} s` : '';
    if (st === 'REC') {
      const el = Math.max(0, frame - recOrigin);
      p = recTarget ? el / recTarget : (el / sr) % 1;
      text = `${(el / sr).toFixed(1)} s`;
    } else if ((st === 'PLAY' || st === 'DUB') && len) {
      p = (((frame - origin) % len) + len) % len / len;
    }
    $('bar' + k).style.width = Math.min(100, p * 100) + '%';
    $('len' + k).textContent = text || ' ';
  }
}
requestAnimationFrame(draw);
