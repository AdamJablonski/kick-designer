// Engine bindings: patch types, packing into the WASM layout, and the main-thread offline renderer.
// The WASM layout is documented in crates/kd-wasm/src/lib.rs; STRIDE / GLOBALS must match it.
import { FIELDS } from './fields';
import { clamp } from './util';

export interface ParamSpec { name: string; lo: number; hi: number; scale: 'log' | 'lin'; pitch?: boolean }
export interface Spec { sr: number; methods: Record<string, ParamSpec[]> }
export const STRIDE = 11 + 32, ELEMENTS = 10, MAX_PARAMS = 32;
/** Element effect racks (A and B) besides the whole-sound effects. */
export const RACKS = 2;
/** Globals: whole-sound effects up to GLOBALS_FX, then the LFOs (speed per element, mod rows), then from
 *  GLOBALS_RACK the element racks (routing, settings). */
export const GLOBALS_FX = 42, GLOBALS_RACK = GLOBALS_FX + 10 + 32 * 8;
const RACK_LEN = 4 + 8 + 3 + 20;
export const GLOBALS = GLOBALS_RACK + ELEMENTS + RACKS * RACK_LEN;

export const SHAPES = ['off', 'fold', 'crush', 'decimate', 'asym'] as const;
export interface ShapeSetting { kind: string; amount: number }
export interface Element {
  enabled: boolean; method: string; gain: number; delay_ms: number; dur_ms: number; attack_ms: number; params: number[];
  /** Waveshaper on the source, before the gain (optional in saved files). */
  shape?: ShapeSetting;
  /** -1 left .. 1 right (balance law: centre = full level both sides). */
  pan?: number;
  /** Haas stereo width 0..1 (delay on the side away from the pan above 200 Hz; mono below). */
  width?: number;
  /** Effect rack this element is sent to (absent = the whole sound only). */
  fx?: 'a' | 'b';
  /** An `osc` element can be an LFO: not heard, it runs at `f_end` x `lfo_mult` and drives mod table rows. */
  lfo?: boolean;
  lfo_mult?: number;
}
export type Patch = Element[];

export const LFO_MULT = { lo: 0.001, hi: 16, def: 0.05 };
export const isLfo = (e: Element | undefined) => !!e && !!e.lfo && e.method === 'osc';
/** The LFO's speed in Hz (before its pitch drop). */
export const lfoHz = (e: Element) => e.params[0] * clamp(e.lfo_mult ?? LFO_MULT.def, LFO_MULT.lo, LFO_MULT.hi);
export const MAX_ROUTES = 32, ROUTE = 8;
/** A mod table row driven by an LFO: element `src` moves `target` of element `el`. */
export interface Route { src: number; el: number; target: string; depth: number; curve: 'lin' | 'sq' | 'sin' | 'step' }
const ROUTE_CURVES = ['lin', 'sq', 'sin', 'step'];
/** Where the LFO blocks start in the globals. */
const LFO_AT = 42;

/** Whether releasing the key stops the sound (an organ, or a tine with `release_ms` > 0); every other
 *  sound is a one-shot. The sustain pedal holds these and means ghost notes for the rest. */
export const damped = (spec: Spec, patch: Patch) => {
  const k = spec.methods.tine?.findIndex(p => p.name === 'release_ms') ?? -1;
  return patch.some(e => e.enabled && (e.method === 'organ' || (e.method === 'tine' && e.params[k] > 0)));
};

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
export interface Sound { patch: Patch; beater: Beater; choke: number; routes?: Route[] }
/** Master-bus granular smear, before the reverb. `amount` 0 = off. `freeze` is a live control: never saved. */
export interface Grain { amount: number; size_ms: number; density: number; spray_ms: number; jitter_ct: number; reverse: number; octave: number; freeze: boolean }
export const defaultGrain = (): Grain => ({ amount: 0, size_ms: 90, density: 45, spray_ms: 120, jitter_ct: 8, reverse: 0, octave: 0, freeze: false });
/** The numeric settings with their ranges, in the order of the WASM layout. */
export const GRAIN_FIELDS = [
  ['amount', 0, 1], ['size_ms', 20, 500], ['density', 5, 100], ['spray_ms', 0, 1500],
  ['jitter_ct', 0, 100], ['reverse', 0, 1], ['octave', 0, 1],
] as const;
/** Saved or preset values over the defaults, each forced into its range. */
export function grainFrom(j?: Partial<Grain>): Grain {
  const g = defaultGrain();
  for (const [k, lo, hi] of GRAIN_FIELDS) if (Number.isFinite(j?.[k])) g[k] = clamp(j![k]!, lo, hi);
  return g;
}
/** Subtle tuned comb after the sample math; `note` is a MIDI note number. `amount` 0 = off. */
export interface Tune { amount: number; note: number; ring: number }
export const defaultTune = (): Tune => ({ amount: 0, note: 45, ring: 0.5 });
export function tuneFrom(j?: Partial<Tune>): Tune {
  const t = defaultTune(), v = (x: unknown, lo: number, hi: number, d: number) => (Number.isFinite(x) ? clamp(x as number, lo, hi) : d);
  return { amount: v(j?.amount, 0, 1, t.amount), note: v(j?.note, 24, 84, t.note), ring: v(j?.ring, 0, 1, t.ring) };
}

// Hidden sample math: the name lists match crates/kd-dsp/src/samplefx.rs, index for index.
export const OPS = ['off', '+', '−', '×', 'mix', 'min', 'max', 'xor', 'curve', 'expo', 'gain', 'fold', 'crush', 'hold'];
export const SOURCES = ['input', 'output', 'itself', 'constant'];
export const QUIRKS = ['off', 'smooth', 'jitter', 'plomp', 'wobble', 'stutter', 'drip', 'rubber', 'tape stop', 'reverse bite', 'bounce', 'moths',
  'chop', 'shimmer', 'sub ghost', 'ring bell', 'vowel', 'jet swirl', 'phaser', 'molasses', 'radio drop', 'vinyl dust', 'breath', 'spring',
  'card shuffle', 'inside out', 'ghost echo', 'melt', 'rate droop', 'swarm', 'popcorn', 'buzz tail', 'schrodinger', 'quantum leap', 'tunneling',
  'uncertainty', 'decoherence', 'half life', 'entangled', 'interference', 'doppler', 'red shift', 'shockwave', 'brownian', 'butterfly',
  'pendulum', 'gravity', 'stick slip', 'magnet', 'string', 'membrane'];
/** Quirks from this index on are the physics set. */
export const FIRST_PHYSICS = QUIRKS.indexOf('schrodinger');
export const MAX_K = 4800;
export interface Stage { op: string; src: string; k: number; amount: number }
export interface Quirk { kind: string; amount: number; speed: number; mix: number }
export interface SampleMath { stages: Stage[]; quirk: Quirk }
export const offStage = (): Stage => ({ op: 'off', src: 'input', k: 1, amount: 0.5 });
export const defaultMath = (): SampleMath => ({ stages: [offStage(), offStage(), offStage(), offStage()], quirk: { kind: 'off', amount: 0.6, speed: 0.45, mix: 1 } });
/** Saved values over the defaults; unknown names mean "off". */
export function mathFrom(j?: any): SampleMath {
  const m = defaultMath(), unit = (x: unknown, d: number) => (Number.isFinite(x) ? clamp(x as number, 0, 1) : d);
  const name = (list: string[], x: unknown) => (list.includes(x as string) ? (x as string) : list[0]);
  m.stages = m.stages.map((d, i) => {
    const s = j?.stages?.[i];
    return s ? { op: name(OPS, s.op), src: name(SOURCES, s.src), k: Number.isFinite(s.k) ? Math.round(clamp(s.k, 0, MAX_K)) : d.k, amount: unit(s.amount, d.amount) } : d;
  });
  const q = j?.quirk, d = m.quirk;
  if (q) m.quirk = { kind: name(QUIRKS, q.kind), amount: unit(q.amount, d.amount), speed: unit(q.speed, d.speed), mix: unit(q.mix, d.mix) };
  return m;
}
export const mathOn = (m: SampleMath) => m.stages.some(s => s.op !== 'off') || (m.quirk.kind !== 'off' && m.quirk.mix > 0);
/** Engine-wide settings sent with every patch (they are globals in the WASM layout). */
export interface Fx { reverb: Reverb; granular: Grain; tune: Tune; math: SampleMath }
/** `racks` are A and B, for single elements (see `Element.fx`); the rest is for the whole sound. */
export interface Bus extends Fx { racks: Fx[]; steal: 'oldest' | 'quietest'; duck: number }
/** An empty rack; its reverb is wetter and shorter than the whole sound's, for one drum or voice. */
export const defaultRack = (): Fx => ({ reverb: { kind: 'off', time: 1.2, mix: 0.25, damp: 0.4 }, granular: defaultGrain(), tune: defaultTune(), math: defaultMath() });
/** The racks from a saved file (missing ones are empty). */
export const racksFrom = (j?: any): Fx[] => Array.from({ length: RACKS }, (_, i) => {
  const r = j?.[i];
  return { reverb: { ...defaultRack().reverb, ...(r?.reverb ?? {}) }, granular: grainFrom(r?.granular), tune: tuneFrom(r?.tune), math: mathFrom(r?.math) };
});
export const defaultBus = (): Bus => ({ reverb: defaultReverb(), granular: defaultGrain(), tune: defaultTune(), math: defaultMath(), racks: racksFrom(), steal: 'oldest', duck: 0 });

/** One effects chain into the layout: the four blocks start at the given offsets. */
function packFx(a: Float64Array, fx: Fx, reverb: number, grain: number, tune: number, math: number) {
  const r = fx.reverb;
  a.set([Math.max(0, REVERBS.indexOf(r.kind as (typeof REVERBS)[number])), r.time, r.mix, r.damp], reverb);
  GRAIN_FIELDS.forEach(([k], i) => (a[grain + i] = fx.granular[k]));
  a[grain + 7] = fx.granular.freeze ? 1 : 0;
  a.set([fx.tune.amount, fx.tune.note, fx.tune.ring], tune);
  const { stages, quirk } = fx.math;
  a.set([Math.max(0, QUIRKS.indexOf(quirk.kind)), quirk.amount, quirk.speed, quirk.mix], math);
  stages.forEach((s, i) => a.set([Math.max(0, OPS.indexOf(s.op)), Math.max(0, SOURCES.indexOf(s.src)), s.k, s.amount], math + 4 + 4 * i));
}

export const cloneSound = (s: Sound): Sound => ({
  patch: s.patch.map(e => ({ ...e, params: [...e.params], shape: e.shape ? { ...e.shape } : undefined })),
  beater: { ...s.beater }, choke: s.choke, routes: s.routes?.map(r => ({ ...r })),
});

export function defaults(spec: Spec, method: string): number[] {
  return spec.methods[method].map(p => p.name === 'doublet' ? 0 : p.scale === 'log' ? Math.sqrt(p.lo * p.hi) : (p.lo + p.hi) / 2);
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
    for (const f of FIELDS) a[o + f.slot] = clamp(f.get(e), f.lo, f.hi);
    // structural slots
    a[o + 1] = Math.max(0, names.indexOf(e.method));
    e.params.slice(0, MAX_PARAMS).forEach((v, k) => (a[o + 5 + k] = v));
    a[o + 5 + MAX_PARAMS] = e.enabled ? norms[i] ?? 0 : 0;
    a[o + 7 + MAX_PARAMS] = Math.max(0, SHAPES.indexOf((e.shape?.kind ?? 'off') as (typeof SHAPES)[number]));
  });
  const g = ELEMENTS * STRIDE, b = sound.beater;
  a[g] = Math.max(0, BEATERS.indexOf(b.kind as (typeof BEATERS)[number]));
  a[g + 1] = b.hardness; a[g + 2] = b.layer; a[g + 3] = b.tone;
  a[g + 8] = sound.choke ?? 0; a[g + 9] = bus.steal === 'quietest' ? 1 : 0; a[g + 10] = bus.duck;
  packFx(a, bus, g + 4, g + 11, g + 19, g + 22);
  sound.patch.slice(0, ELEMENTS).forEach((e, i) => (a[g + GLOBALS_RACK + i] = e.fx === 'a' ? 1 : e.fx === 'b' ? 2 : 0));
  bus.racks.slice(0, RACKS).forEach((rack, k) => {
    const at = g + GLOBALS_RACK + ELEMENTS + k * RACK_LEN;
    packFx(a, rack, at, at + 4, at + 12, at + 15);
  });
  packLfo(spec, sound, a, g + LFO_AT);
  return a;
}

/** Speed multipliers per element, then the rows that have somewhere to go. */
function packLfo(spec: Spec, sound: Sound, a: Float64Array, at: number) {
  const patch = sound.patch.slice(0, ELEMENTS);
  patch.forEach((e, i) => { if (e.enabled && isLfo(e)) a[at + i] = clamp(e.lfo_mult ?? LFO_MULT.def, LFO_MULT.lo, LFO_MULT.hi); });
  let n = 0;
  for (const r of sound.routes ?? []) {
    const src = patch[r.src], e = patch[r.el];
    if (n >= MAX_ROUTES || !src?.enabled || !isLfo(src) || !e?.enabled) continue;
    const k = r.target === 'gain' ? -1 : spec.methods[e.method]?.findIndex(p => p.name === r.target) ?? -1;
    if (r.target !== 'gain' && (k < 0 || r.target === 'release_ms')) continue; // the damper is fixed at the strike
    const p = k < 0 ? undefined : spec.methods[e.method][k];
    a.set([r.src + 1, r.el, k, clamp(r.depth, -1, 1), Math.max(0, ROUTE_CURVES.indexOf(r.curve)), p?.lo ?? 0, p?.hi ?? 1, p?.scale === 'log' ? 1 : 0],
      at + ELEMENTS + ROUTE * n++);
  }
}

/** Renders never start frozen: freeze is a live control. */
const thawed = (bus: Bus): Bus => {
  const off = <T extends Fx>(f: T): T => ({ ...f, granular: { ...f.granular, freeze: false } });
  return { ...off(bus), racks: bus.racks.map(off) };
};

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
    x.kd_reset(); // no tails, compressor or random state from earlier renders: same input, same output
    const ev = [...events].sort((a, b) => a.t - b.t);
    const n = Math.floor(seconds * sr), l = new Float32Array(n), r = new Float32Array(n);
    let i = 0, e = 0;
    while (i < n) {
      while (e < ev.length && Math.round(ev[e].t * sr) <= i) {
        new Float64Array(x.memory.buffer, x.kd_patch_ptr(), x.kd_patch_len()).set(pack(spec, ev[e].sound, thawed(bus)));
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
