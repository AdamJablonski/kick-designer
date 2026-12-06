// Engine bindings: patch types, packing into the WASM layout, and the main-thread offline renderer.
// The WASM layout is documented in crates/kd-wasm/src/lib.rs; STRIDE / GLOBALS must match it.
export interface ParamSpec { name: string; lo: number; hi: number; scale: 'log' | 'lin'; pitch?: boolean }
export interface Spec { sr: number; methods: Record<string, ParamSpec[]> }
export const STRIDE = 10 + 32, ELEMENTS = 10, MAX_PARAMS = 32, GLOBALS = 11;

export const SHAPES = ['off', 'fold', 'crush', 'decimate', 'asym'] as const;
export interface ShapeSetting { kind: string; amount: number }
export interface Element {
  enabled: boolean; method: string; gain: number; delay_ms: number; dur_ms: number; attack_ms: number; params: number[];
  /** Waveshaper on the source, before the gain (optional in saved files). */
  shape?: ShapeSetting;
  /** -1 left .. 1 right (balance law: centre = full level both sides). */
  pan?: number;
}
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

/** A playable sound: elements + beater + choke group. Kit slots, the edited patch and p-lock views are all Sounds. */
export interface Sound { patch: Patch; beater: Beater; choke: number }
/** Engine-wide settings sent with every patch (they are globals in the WASM layout). */
export interface Bus { reverb: Reverb; steal: 'oldest' | 'quietest'; duck: number }
export const defaultBus = (): Bus => ({ reverb: defaultReverb(), steal: 'oldest', duck: 0 });

export const cloneSound = (s: Sound): Sound => ({
  patch: s.patch.map(e => ({ ...e, params: [...e.params], shape: e.shape ? { ...e.shape } : undefined })),
  beater: { ...s.beater }, choke: s.choke,
});

export function defaults(spec: Spec, method: string): number[] {
  return spec.methods[method].map(p => p.scale === 'log' ? Math.sqrt(p.lo * p.hi) : (p.lo + p.hi) / 2);
}

export function emptyPatch(spec: Spec): Patch {
  const names = Object.keys(spec.methods);
  return Array.from({ length: ELEMENTS }, (_, i) => ({
    enabled: i === 0, method: names[0], gain: 1, delay_ms: 0, dur_ms: 400, attack_ms: 0, params: defaults(spec, names[0]),
  }));
}

/** Pack a sound + bus into the WASM patch layout. `norms[i]` = peak-normalisation gain (0 = engine probes on trigger). */
export function pack(spec: Spec, sound: Sound, bus: Bus, norms: number[] = []): Float64Array {
  const names = Object.keys(spec.methods);
  const a = new Float64Array(ELEMENTS * STRIDE + GLOBALS);
  sound.patch.slice(0, ELEMENTS).forEach((e, i) => {
    const o = i * STRIDE;
    a[o] = e.enabled ? 1 : 0; a[o + 1] = Math.max(0, names.indexOf(e.method));
    a[o + 2] = e.gain; a[o + 3] = e.delay_ms; a[o + 4] = e.dur_ms;
    e.params.slice(0, MAX_PARAMS).forEach((v, k) => (a[o + 5 + k] = v));
    a[o + 5 + MAX_PARAMS] = e.enabled ? norms[i] ?? 0 : 0;
    a[o + 6 + MAX_PARAMS] = Math.min(5, Math.max(0, e.attack_ms ?? 0));
    a[o + 7 + MAX_PARAMS] = Math.max(0, SHAPES.indexOf((e.shape?.kind ?? 'off') as (typeof SHAPES)[number]));
    a[o + 8 + MAX_PARAMS] = e.shape?.amount ?? 0;
    a[o + 9 + MAX_PARAMS] = e.pan ?? 0;
  });
  const g = ELEMENTS * STRIDE, b = sound.beater, r = bus.reverb;
  a[g] = Math.max(0, BEATERS.indexOf(b.kind as (typeof BEATERS)[number]));
  a[g + 1] = b.hardness; a[g + 2] = b.layer; a[g + 3] = b.tone;
  a[g + 4] = Math.max(0, REVERBS.indexOf(r.kind as (typeof REVERBS)[number]));
  a[g + 5] = r.time; a[g + 6] = r.mix; a[g + 7] = r.damp;
  a[g + 8] = sound.choke ?? 0; a[g + 9] = bus.steal === 'quietest' ? 1 : 0; a[g + 10] = bus.duck;
  return a;
}

/** A trigger at time `t` (s) of a fully resolved sound (note, locks, variation already applied). */
export interface SeqEvent { t: number; sound: Sound; velocity: number }
export interface Stereo { l: Float32Array; r: Float32Array }

/** Main-thread engine instance used for offline previews, exports and peak-normalisation probes (the worklet owns a separate one). */
export class Offline {
  private x!: WebAssembly.Exports & Record<string, any>;
  readonly sr: number;
  private constructor(sr: number) { this.sr = sr; }
  static async create(bytes: ArrayBuffer, sr: number): Promise<Offline> {
    const o = new Offline(sr);
    const { instance } = await WebAssembly.instantiate(bytes, {});
    o.x = instance.exports as any; o.x.kd_init(sr);
    // the layout is defined twice (here and crates/kd-wasm): fail loudly if they drift apart
    if (o.x.kd_patch_len() !== ELEMENTS * STRIDE + GLOBALS)
      throw new Error(`WASM patch layout mismatch: engine.ts packs ${ELEMENTS * STRIDE + GLOBALS} values, kd-wasm expects ${o.x.kd_patch_len()}`);
    return o;
  }
  /** Peak-normalisation gains (expensive; main thread only). Cached per method+params. */
  private cache = new Map<string, number>();
  norms(spec: Spec, patch: Patch): number[] {
    const x = this.x, names = Object.keys(spec.methods);
    return patch.map(e => {
      if (!e.enabled) return 0;
      const key = `${e.method}|${e.params.join(',')}`;
      let n = this.cache.get(key);
      if (n === undefined) {
        const scratch = new Float64Array(x.memory.buffer, x.kd_scratch_ptr(), MAX_PARAMS);
        scratch.fill(0); scratch.set(e.params.slice(0, MAX_PARAMS));
        n = x.kd_probe_norm(names.indexOf(e.method)) as number;
        if (this.cache.size > 500) this.cache.clear();
        this.cache.set(key, n);
      }
      return n;
    });
  }
  /** Highest pre-limiter level of the last render (above 1.0 the limiter saturates = clipping). */
  lastPeak = 0;
  /** Trigger every sound together (a chord) and render the stereo mix. */
  renderMany(spec: Spec, sounds: Sound[], bus: Bus, master: number, velocity: number, seconds: number): Stereo {
    return this.renderEvents(spec, sounds.map(sound => ({ t: 0, sound, velocity })), bus, master, seconds);
  }
  /** Render timed triggers (a sequence): each event commits its sound and triggers at `t`. */
  renderEvents(spec: Spec, events: SeqEvent[], bus: Bus, master: number, seconds: number): Stereo {
    const x = this.x, sr = this.sr;
    x.kd_set_master(master);
    for (let k = 0; k < 64 && x.kd_active_voices(); k++) x.kd_process(4096); // flush earlier tails
    x.kd_reset_reverb(); x.kd_take_peak();
    const ev = [...events].sort((a, b) => a.t - b.t);
    const n = Math.floor(seconds * sr), l = new Float32Array(n), r = new Float32Array(n);
    let i = 0, e = 0;
    while (i < n) {
      while (e < ev.length && Math.round(ev[e].t * sr) <= i) {
        new Float64Array(x.memory.buffer, x.kd_patch_ptr(), x.kd_patch_len()).set(pack(spec, ev[e].sound, bus));
        x.kd_commit_patch();
        x.kd_trigger(ev[e].velocity); // each voice keeps the patch it was triggered with
        e++;
      }
      let m = Math.min(4096, n - i);
      if (e < ev.length) m = Math.max(1, Math.min(m, Math.round(ev[e].t * sr) - i));
      x.kd_process_stereo(m);
      l.set(new Float32Array(x.memory.buffer, x.kd_out_ptr(), m), i);
      r.set(new Float32Array(x.memory.buffer, x.kd_out_r_ptr(), m), i);
      i += m;
    }
    this.lastPeak = x.kd_take_peak();
    return { l, r };
  }
}
