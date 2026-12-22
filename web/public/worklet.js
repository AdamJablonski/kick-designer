// AudioWorklet: owns its own wasm engine instance; main thread sends module bytes, patches, triggers.
// Messages with an `at` frame (the sequencer's) are queued and applied sample-accurately: the block is
// split at the event so a step lands on its exact frame.
class KD extends AudioWorkletProcessor {
  constructor() {
    super();
    this.x = null;
    this.q = []; // timed messages, sorted by `at` (stable)
    this.peak = 0; this.blocks = 0;
    this.port.onmessage = async (e) => {
      const m = e.data;
      if (m.type === 'init') {
        const { instance } = await WebAssembly.instantiate(m.module, {});
        this.x = instance.exports;
        this.x.kd_init(sampleRate);
        this.port.postMessage({ type: 'ready' });
      } else if (!this.x) return;
      else if (m.type === 'clear') this.q.length = 0; // sequencer stopped: drop pending steps
      else if (typeof m.at === 'number' && m.at > currentFrame) {
        let i = this.q.length;
        while (i > 0 && this.q[i - 1].at > m.at) i--;
        this.q.splice(i, 0, m);
      } else this.apply(m);
    };
  }
  apply(m) {
    if (m.type === 'patch') {
      new Float64Array(this.x.memory.buffer, this.x.kd_patch_ptr(), this.x.kd_patch_len()).set(m.data);
      this.x.kd_commit_patch();
    } else if (m.type === 'master') this.x.kd_set_master(m.value);
    else if (m.type === 'trigger') {
      if (m.note === undefined) this.x.kd_trigger(m.velocity);
      else this.x.kd_trigger_note(m.velocity, m.note);
    } else if (m.type === 'release') this.x.kd_release(m.note);
    else if (m.type === 'rotary') this.x.kd_rotary(m.fast ? 1 : 0);
  }
  process(_i, outputs) {
    const out = outputs[0][0], outR = outputs[0][1] ?? null; // stereo: left, right
    if (this.x) {
      const n = out.length;
      let pos = 0;
      while (pos < n) {
        while (this.q.length && this.q[0].at <= currentFrame + pos) this.apply(this.q.shift());
        let end = n;
        if (this.q.length && this.q[0].at < currentFrame + n) end = Math.max(pos + 1, this.q[0].at - currentFrame);
        this.x.kd_process_stereo(end - pos);
        out.set(new Float32Array(this.x.memory.buffer, this.x.kd_out_ptr(), end - pos), pos);
        if (outR) outR.set(new Float32Array(this.x.memory.buffer, this.x.kd_out_r_ptr(), end - pos), pos);
        this.peak = Math.max(this.peak, this.x.kd_take_peak());
        pos = end;
      }
      // pre-limiter peak for the lab's clipping indicator, reported about every 30 ms
      if (++this.blocks >= 12) { this.port.postMessage({ type: 'peak', value: this.peak }); this.peak = 0; this.blocks = 0; }
    }
    return true;
  }
}
registerProcessor('kd', KD);
