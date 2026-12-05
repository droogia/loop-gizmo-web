// Loop Gizmo — AudioWorklet processor.
//
// Runs the Rust engine (engine.wasm, crate `loop-gizmo-engine`) on the audio
// thread, started from the saved settings (processorOptions.settings).
// Messages from the page:
//   {type:'cmd', m:[op,a,b,c]}                 engine command (loop-gizmo-proto)
//   {type:'mono', on}                          use the left input on both sides
//   {type:'importBegin', track, frames}        IMPORT: then importChunk… importEnd
//   {type:'importChunk', offset, l, r}
//   {type:'importEnd'}
//   {type:'export', track, frames}             EXPORT: chunks come back in statuses
//   {type:'restart', maxLoopSeconds, settings} new engine (MAX LOOP LENGTH)
// About 60 times a second the processor posts back the newest status
// (Float64Array), the events / notices, the changed waveform overviews and
// the next EXPORT chunk. Nothing else is shared with the page.

const EXPORT_CHUNK = 262144; // frames per status message (about 2 MB)

class LoopGizmoProcessor extends AudioWorkletProcessor {
  constructor(options) {
    super();
    const o = options.processorOptions;
    this.ex = null;
    this.module = null;
    this.mono = !!o.mono;
    this.blocks = 0;
    this.postEvery = Math.max(1, Math.round(sampleRate / 128 / 60));
    this.port.onmessage = (e) => this.onMessage(e.data);
    WebAssembly.compile(o.wasm)
      .then((m) => { this.module = m; return WebAssembly.instantiate(m, {}); })
      .then(
        (inst) => {
          try {
            this.adopt(this.init(inst, o.maxLoopSeconds, o.settings));
          } catch (err) {
            this.fail('START: ' + err); // out of memory ends up here
          }
        },
        (err) => this.fail('LOAD: ' + err)
      );
  }

  // Starts an engine instance; throws if it cannot (out of memory).
  init(instance, maxLoopSeconds, settings) {
    const ex = instance.exports;
    ex.lg_init(sampleRate, maxLoopSeconds);
    if (settings && settings.length === ex.lg_settings_len()) {
      new Float64Array(ex.memory.buffer, ex.lg_settings_ptr(), settings.length).set(settings);
      ex.lg_restore();
    }
    return {
      ex,
      maxLoopSeconds,
      inL: ex.lg_in_ptr(0) >> 2,
      inR: ex.lg_in_ptr(1) >> 2,
      outL: ex.lg_out_ptr(0) >> 2,
      outR: ex.lg_out_ptr(1) >> 2,
      maxBlock: ex.lg_max_block(),
      statusLen: ex.lg_status_len(),
      ovLen: ex.lg_overview_len(),
    };
  }

  adopt(o) {
    Object.assign(this, o);
    this.buf = null;
    this.importing = false;
    this.views();
    this.port.postMessage({
      type: 'ready',
      sampleRate,
      maxLoopSeconds: o.maxLoopSeconds,
      memoryMB: Math.round(o.ex.memory.buffer.byteLength / 1048576),
    });
  }

  fail(message) {
    this.ex = null;
    this.port.postMessage({ type: 'error', message });
  }

  // (Re)create the views if the module's memory moved.
  views() {
    const buf = this.ex.memory.buffer;
    if (buf !== this.buf) {
      this.buf = buf;
      this.f32 = new Float32Array(buf);
    }
  }

  onMessage(d) {
    if (d.type === 'restart') return this.restart(d.maxLoopSeconds, d.settings);
    if (d.type === 'mono') { this.mono = !!d.on; return; }
    const ex = this.ex;
    if (!ex) return;
    switch (d.type) {
      case 'cmd': {
        const m = d.m;
        ex.lg_cmd(m[0], m[1] || 0, m[2] || 0, m[3] || 0);
        break;
      }
      case 'importBegin':
        this.importing = ex.lg_import_begin(d.track, d.frames) === 1;
        break;
      case 'importChunk':
        if (this.importing) {
          this.views(); // the clip may have grown the memory
          this.f32.set(d.l, (ex.lg_import_ptr(0) >> 2) + d.offset);
          this.f32.set(d.r, (ex.lg_import_ptr(1) >> 2) + d.offset);
        }
        break;
      case 'importEnd':
        if (this.importing) ex.lg_import_commit();
        this.importing = false;
        break;
      case 'export':
        ex.lg_export_request(d.track, d.frames);
        break;
    }
  }

  // A fresh engine with another maximum loop length. The current one keeps
  // running until the new one is ready; if it cannot start, nothing changes.
  restart(maxLoopSeconds, settings) {
    if (!this.module) return;
    WebAssembly.instantiate(this.module, {}).then((inst) => {
      let o;
      try {
        o = this.init(inst, maxLoopSeconds, settings);
      } catch (err) {
        this.port.postMessage({ type: 'restartFailed', maxLoopSeconds, message: String(err) });
        return;
      }
      this.adopt(o);
    });
  }

  process(inputs, outputs) {
    const out = outputs[0];
    if (!this.ex || !out || out.length === 0) return true;
    try {
      this.views();
      const f = this.f32;
      const n = Math.min(out[0].length, this.maxBlock);
      const inp = inputs[0];
      if (inp && inp.length > 0) {
        f.set(inp[0].subarray(0, n), this.inL);
        const right = inp.length > 1 && !this.mono ? inp[1] : inp[0];
        f.set(right.subarray(0, n), this.inR);
      } else {
        f.fill(0, this.inL, this.inL + n);
        f.fill(0, this.inR, this.inR + n);
      }
      this.ex.lg_process(n);
      this.views(); // (a finished job may have changed the memory)
      out[0].set(this.f32.subarray(this.outL, this.outL + n));
      if (out.length > 1) out[1].set(this.f32.subarray(this.outR, this.outR + n));
      if (++this.blocks >= this.postEvery) {
        this.blocks = 0;
        this.report();
      }
    } catch (err) {
      this.fail('ENGINE: ' + err);
    }
    return true;
  }

  report() {
    const ex = this.ex;
    const buf = ex.memory.buffer;
    const msg = { type: 'status', status: null, events: [], overviews: [], export: null };
    const transfer = [];
    const sp = ex.lg_status();
    if (sp) {
      msg.status = new Float64Array(buf, sp, this.statusLen).slice();
      transfer.push(msg.status.buffer);
    }
    for (let i = 0; i < 64; i++) {
      const e = ex.lg_next_event();
      if (e < 0) break;
      msg.events.push(e);
    }
    // only the newest overview of each track
    const latest = new Map();
    for (let i = 0; i < 64; i++) {
      const p = ex.lg_next_overview();
      if (!p) break;
      const o = new Float32Array(buf, p, this.ovLen).slice();
      latest.set(o[0], o);
    }
    for (const o of latest.values()) {
      msg.overviews.push(o);
      transfer.push(o.buffer);
    }
    // EXPORT: the next chunk of the track being handed over
    const track = ex.lg_export_track();
    if (track >= 0) {
      const frames = ex.lg_export_frames();
      const offset = ex.lg_export_sent();
      const n = Math.min(EXPORT_CHUNK, frames - offset);
      const l = new Float32Array(buf, ex.lg_export_ptr(0), n).slice();
      const r = new Float32Array(buf, ex.lg_export_ptr(1), n).slice();
      msg.export = { track, frames, offset, reverse: ex.lg_export_reverse() === 1, l, r };
      transfer.push(l.buffer, r.buffer);
      ex.lg_export_advance(n);
    }
    this.port.postMessage(msg, transfer);
  }
}

registerProcessor('loop-gizmo', LoopGizmoProcessor);
