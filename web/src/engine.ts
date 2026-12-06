export interface ParamSpec { name: string; lo: number; hi: number; scale: 'log' | 'lin' }
export interface Spec { sr: number; methods: Record<string, ParamSpec[]> }
export const STRIDE = 7 + 32, ELEMENTS = 10, MAX_PARAMS = 32;

export interface Element { enabled: boolean; method: string; gain: number; delay_ms: number; dur_ms: number; attack_ms: number; params: number[] }
export type Patch = Element[];

export const BEATERS = ['none', 'felt', 'metal ball', 'plastic', 'wood stick', 'brush'] as const;
/** The strike applied to every element: kind, hardness 0..1 (0.5 nominal), contact-transient level, tone-filter wet. */
export interface Beater { kind: string; hardness: number; layer: number; tone: number }
export const REVERBS = ['off', 'room', 'hall', 'plate'] as const;
/** Master-bus reverb: type, decay time (s), wet mix (0.04 = slight, -28 dB), damping 0 (bright) .. 1 (dark). */
export interface Reverb { kind: string; time: number; mix: number; damp: number }
export const defaultReverb = (): Reverb => ({ kind: 'hall', time: 4, mix: 0.04, damp: 0.4 });
export const DEFAULT_TIMES: Record<string, number> = { room: 0.8, hall: 4, plate: 2 };
export const defaultBeater = (): Beater => ({ kind: 'none', hardness: 0.5, layer: 0.25, tone: 1 });

export function defaults(spec: Spec, method: string): number[] {
  return spec.methods[method].map(p => p.scale === 'log' ? Math.sqrt(p.lo * p.hi) : (p.lo + p.hi) / 2);
}

export function emptyPatch(spec: Spec): Patch {
  const names = Object.keys(spec.methods);
  return Array.from({ length: ELEMENTS }, (_, i) => ({
    enabled: i === 0, method: names[0], gain: 1, delay_ms: 0, dur_ms: 400, attack_ms: 0, params: defaults(spec, names[0]),
  }));
}

/** `norms[i]` = peak-normalisation gain for element i (0/undefined = engine probes on trigger). */
export function pack(spec: Spec, patch: Patch, norms: number[] = [], beater: Beater = defaultBeater(), reverb: Reverb = defaultReverb()): Float64Array {
  const names = Object.keys(spec.methods);
  const a = new Float64Array(ELEMENTS * STRIDE + 8);
  patch.forEach((e, i) => {
    const o = i * STRIDE;
    a[o] = e.enabled ? 1 : 0; a[o + 1] = Math.max(0, names.indexOf(e.method));
    a[o + 2] = e.gain; a[o + 3] = e.delay_ms; a[o + 4] = e.dur_ms;
    e.params.slice(0, MAX_PARAMS).forEach((v, k) => (a[o + 5 + k] = v));
    a[o + 5 + MAX_PARAMS] = e.enabled ? norms[i] ?? 0 : 0;
    a[o + 6 + MAX_PARAMS] = Math.min(5, Math.max(0, e.attack_ms ?? 0));
  });
  const g = ELEMENTS * STRIDE;
  a[g] = Math.max(0, BEATERS.indexOf(beater.kind as (typeof BEATERS)[number]));
  a[g + 1] = beater.hardness; a[g + 2] = beater.layer; a[g + 3] = beater.tone;
  a[g + 4] = Math.max(0, REVERBS.indexOf(reverb.kind as (typeof REVERBS)[number]));
  a[g + 5] = reverb.time; a[g + 6] = reverb.mix; a[g + 7] = reverb.damp;
  return a;
}

export interface SeqEvent { t: number; patch: Patch; velocity: number; beater: Beater }

/** Main-thread engine instance used for offline previews (the worklet owns a separate one). */
export class Offline {
  private x!: WebAssembly.Exports & Record<string, any>;
  static async create(bytes: ArrayBuffer, sr: number): Promise<Offline> {
    const o = new Offline();
    const { instance } = await WebAssembly.instantiate(bytes, {});
    o.x = instance.exports as any; o.x.kd_init(sr); return o;
  }
  /** Peak-normalisation gains (expensive; main thread only). Cached per method+params+sample rate. */
  private cache = new Map<string, number>();
  norms(spec: Spec, patch: Patch, sr: number): number[] {
    const x = this.x, names = Object.keys(spec.methods);
    return patch.map(e => {
      if (!e.enabled) return 0;
      const key = `${sr}|${e.method}|${e.params.join(',')}`;
      let n = this.cache.get(key);
      if (n === undefined) {
        const scratch = new Float64Array(x.memory.buffer, x.kd_scratch_ptr(), MAX_PARAMS);
        scratch.fill(0); scratch.set(e.params.slice(0, MAX_PARAMS));
        const v: number = x.kd_probe_norm(names.indexOf(e.method));
        if (this.cache.size > 500) this.cache.clear();
        this.cache.set(key, v);
        n = v;
      }
      return n;
    });
  }
  /** Highest pre-limiter level of the last render (above 1.0 the limiter saturates = clipping). */
  lastPeak = 0;
  render(spec: Spec, patch: Patch, master: number, velocity: number, seconds: number, sr: number, beater: Beater = defaultBeater(), reverb: Reverb = defaultReverb()): Float32Array {
    return this.renderMany(spec, [patch], master, velocity, seconds, sr, beater, reverb);
  }
  /** Trigger every patch together (a chord: one patch per note, each with its own beater if an array) and render the mix. */
  renderMany(spec: Spec, patches: Patch[], master: number, velocity: number, seconds: number, sr: number, beater: Beater | Beater[] = defaultBeater(), reverb: Reverb = defaultReverb()): Float32Array {
    return this.renderEvents(spec, patches.map((patch, i) => ({ t: 0, patch, velocity, beater: Array.isArray(beater) ? beater[i] ?? defaultBeater() : beater })), master, seconds, sr, reverb);
  }
  /** Render timed triggers (a sequence): each event commits its patch + beater and triggers at time `t` (s). */
  renderEvents(spec: Spec, events: SeqEvent[], master: number, seconds: number, sr: number, reverb: Reverb = defaultReverb()): Float32Array {
    const x = this.x;
    x.kd_set_master(master);
    for (let k = 0; k < 64 && x.kd_active_voices(); k++) x.kd_process(4096); // flush earlier tails
    x.kd_reset_reverb(); x.kd_take_peak();
    const ev = [...events].sort((a, b) => a.t - b.t);
    const out = new Float32Array(Math.floor(seconds * sr));
    let i = 0, e = 0;
    while (i < out.length) {
      while (e < ev.length && Math.round(ev[e].t * sr) <= i) {
        new Float64Array(x.memory.buffer, x.kd_patch_ptr(), x.kd_patch_len()).set(pack(spec, ev[e].patch, [], ev[e].beater, reverb));
        x.kd_commit_patch();
        x.kd_trigger(ev[e].velocity); // each voice keeps the patch it was triggered with
        e++;
      }
      let n = Math.min(4096, out.length - i);
      if (e < ev.length) n = Math.max(1, Math.min(n, Math.round(ev[e].t * sr) - i));
      x.kd_process(n);
      out.set(new Float32Array(x.memory.buffer, x.kd_out_ptr(), n), i);
      i += n;
    }
    this.lastPeak = x.kd_take_peak();
    return out;
  }
}
