// AudioWorklet: owns its own wasm engine instance; main thread sends module bytes, patches, triggers.
class KD extends AudioWorkletProcessor {
  constructor() {
    super();
    this.x = null;
    this.port.onmessage = async (e) => {
      const m = e.data;
      if (m.type === 'init') {
        const { instance } = await WebAssembly.instantiate(m.module, {});
        this.x = instance.exports;
        this.x.kd_init(sampleRate);
      } else if (!this.x) return;
      else if (m.type === 'patch') {
        new Float64Array(this.x.memory.buffer, this.x.kd_patch_ptr(), this.x.kd_patch_len()).set(m.data);
        this.x.kd_commit_patch();
      } else if (m.type === 'master') this.x.kd_set_master(m.value);
      else if (m.type === 'trigger') this.x.kd_trigger(m.velocity);
    };
  }
  process(_i, outputs) {
    const out = outputs[0][0];
    if (this.x) {
      this.x.kd_process(out.length);
      out.set(new Float32Array(this.x.memory.buffer, this.x.kd_out_ptr(), out.length));
      for (let c = 1; c < outputs[0].length; c++) outputs[0][c].set(out);
    }
    return true;
  }
}
registerProcessor('kd', KD);
