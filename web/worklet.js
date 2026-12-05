// Loop Gizmo — AudioWorklet processor.
//
// Runs the Rust engine (engine.wasm, crate `loop-gizmo-engine`) on the audio
// thread, started from the saved settings (processorOptions.settings). The page sends commands as {type: 'cmd', m: [op, a, b, c]}; about
// 60 times a second the processor posts back the newest status (Float64Array),
// the events and the changed waveform overviews (layouts: crate
// `loop-gizmo-proto`). Nothing else is shared with the page.

class LoopGizmoProcessor extends AudioWorkletProcessor {
  constructor(options) {
    super();
    const o = options.processorOptions;
    this.ex = null;
    this.failed = false;
    this.blocks = 0;
    this.postEvery = Math.max(1, Math.round(sampleRate / 128 / 60));
    this.port.onmessage = (e) => this.onMessage(e.data);
    WebAssembly.instantiate(o.wasm, {}).then(
      (r) => this.start(r.instance, o.maxLoopSeconds, o.settings),
      (err) => this.fail('LOAD: ' + err)
    );
  }

  start(instance, maxLoopSeconds, settings) {
    try {
      const ex = instance.exports;
      ex.lg_init(sampleRate, maxLoopSeconds);
      // start from the settings the panel saved (if any)
      if (settings && settings.length === ex.lg_settings_len()) {
        new Float64Array(ex.memory.buffer, ex.lg_settings_ptr(), settings.length).set(settings);
        ex.lg_restore();
      }
      this.inL = ex.lg_in_ptr(0) >> 2;
      this.inR = ex.lg_in_ptr(1) >> 2;
      this.outL = ex.lg_out_ptr(0) >> 2;
      this.outR = ex.lg_out_ptr(1) >> 2;
      this.maxBlock = ex.lg_max_block();
      this.statusLen = ex.lg_status_len();
      this.ovLen = ex.lg_overview_len();
      this.ex = ex;
      this.views();
      this.port.postMessage({
        type: 'ready',
        sampleRate,
        maxLoopSeconds,
        memoryMB: Math.round(ex.memory.buffer.byteLength / 1048576),
      });
    } catch (err) {
      // out of memory ends up here (the module aborts)
      this.fail('START: ' + err);
    }
  }

  fail(message) {
    this.failed = true;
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
    if (!this.ex) return;
    if (d.type === 'cmd') {
      const m = d.m;
      this.ex.lg_cmd(m[0], m[1] || 0, m[2] || 0, m[3] || 0);
    }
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
        f.set((inp.length > 1 ? inp[1] : inp[0]).subarray(0, n), this.inR);
      } else {
        f.fill(0, this.inL, this.inL + n);
        f.fill(0, this.inR, this.inR + n);
      }
      this.ex.lg_process(n);
      out[0].set(f.subarray(this.outL, this.outL + n));
      if (out.length > 1) out[1].set(f.subarray(this.outR, this.outR + n));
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
    const msg = { type: 'status', status: null, events: [], overviews: [] };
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
    this.port.postMessage(msg, transfer);
  }
}

registerProcessor('loop-gizmo', LoopGizmoProcessor);
