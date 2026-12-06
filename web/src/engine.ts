export interface ParamSpec { name: string; lo: number; hi: number; scale: 'log' | 'lin' }
export interface Spec { sr: number; methods: Record<string, ParamSpec[]> }
export const STRIDE = 37, ELEMENTS = 10, MAX_PARAMS = 32;

export interface Element { enabled: boolean; method: string; gain: number; delay_ms: number; dur_ms: number; params: number[] }
export type Patch = Element[];

export function defaults(spec: Spec, method: string): number[] {
  return spec.methods[method].map(p => p.scale === 'log' ? Math.sqrt(p.lo * p.hi) : (p.lo + p.hi) / 2);
}

export function emptyPatch(spec: Spec): Patch {
  const names = Object.keys(spec.methods);
  return Array.from({ length: ELEMENTS }, (_, i) => ({
    enabled: i === 0, method: names[0], gain: 1, delay_ms: 0, dur_ms: 400, params: defaults(spec, names[0]),
  }));
}

export function pack(spec: Spec, patch: Patch): Float64Array {
  const names = Object.keys(spec.methods);
  const a = new Float64Array(ELEMENTS * STRIDE);
  patch.forEach((e, i) => {
    const o = i * STRIDE;
    a[o] = e.enabled ? 1 : 0; a[o + 1] = Math.max(0, names.indexOf(e.method));
    a[o + 2] = e.gain; a[o + 3] = e.delay_ms; a[o + 4] = e.dur_ms;
    e.params.slice(0, MAX_PARAMS).forEach((v, k) => (a[o + 5 + k] = v));
  });
  return a;
}

/** Main-thread engine instance used for offline previews (the worklet owns a separate one). */
export class Offline {
  private x!: WebAssembly.Exports & Record<string, any>;
  static async create(bytes: ArrayBuffer, sr: number): Promise<Offline> {
    const o = new Offline();
    const { instance } = await WebAssembly.instantiate(bytes, {});
    o.x = instance.exports as any; o.x.kd_init(sr); return o;
  }
  render(spec: Spec, patch: Patch, master: number, velocity: number, seconds: number, sr: number): Float32Array {
    const x = this.x;
    new Float64Array(x.memory.buffer, x.kd_patch_ptr(), x.kd_patch_len()).set(pack(spec, patch));
    x.kd_commit_patch(); x.kd_set_master(master);
    for (let k = 0; k < 64 && x.kd_active_voices(); k++) x.kd_process(4096); // flush earlier tails
    x.kd_trigger(velocity);
    const out = new Float32Array(Math.floor(seconds * sr));
    for (let i = 0; i < out.length; i += 4096) {
      const n = Math.min(4096, out.length - i);
      x.kd_process(n);
      out.set(new Float32Array(x.memory.buffer, x.kd_out_ptr(), n), i);
    }
    return out;
  }
}
