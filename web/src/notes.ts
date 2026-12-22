// Pure note-level transforms of a Sound: pitch, Aphex variation, parameter locks. No DOM, no lab state:
// everything a note needs is passed in, so the live player, the sequencer and the exporters share it.
import { BEATERS, Beater, Patch, Sound, Spec, cloneSound, isLfo, LFO_MULT } from './engine';
import { FIELDS, fieldByKey } from './fields';
import { clamp, rng } from './util';

export const NOTE_NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
export const noteName = (st: number) => NOTE_NAMES[((st % 12) + 12) % 12];
const fmt = (st: number) => `${st >= 0 ? '+' : ''}${st}`;
export const noteLabel = (c: number[]) => c.length === 1
  ? `${noteName(c[0])} (${fmt(c[0])} st)`
  : `${c.map(noteName).join(' ')} (${c.map(fmt).join(' ')} st)`;

/** Position of a value in its parameter range, 0..1 (log or linear), and back. */
export const toUnit = (p: { lo: number; hi: number; scale: string }, v: number) => {
  const x = clamp(v, p.lo, p.hi);
  return p.scale === 'log' ? Math.log(x / p.lo) / Math.log(p.hi / p.lo) : (x - p.lo) / (p.hi - p.lo);
};
export const fromUnit = (p: { lo: number; hi: number; scale: string }, u: number) =>
  p.scale === 'log' ? p.lo * Math.pow(p.hi / p.lo, clamp(u, 0, 1)) : p.lo + clamp(u, 0, 1) * (p.hi - p.lo);

/** A modulated parameter value. Whether a tine has a damper (`release_ms` > 0) is kept: a variation or
 *  the mod knob may change how fast it damps, but must not turn a ringing drum into a held note. */
export const modulated = (p: { name: string }, before: number, after: number) =>
  p.name !== 'release_ms' ? after : before > 0 ? Math.max(20, after) : 0;

/** Transpose by `semitones` × `scale` (1 = 12 notes per octave): parameters marked `pitch` in the spec are scaled. */
export function transpose(spec: Spec, patch: Patch, semitones: number, scale = 1): Patch {
  const st = semitones * scale;
  if (!st) return patch;
  const r = Math.pow(2, st / 12);
  return patch.map(e => {
    if (isLfo(e)) return e; // an LFO keeps its speed whatever key is played
    const ps = spec.methods[e.method] ?? [];
    return { ...e, params: e.params.map((v, k) => (ps[k]?.pitch ? v * r : v)) };
  });
}

// ---- Aphex variation ---------------------------------------------------------------------
export interface AphexSettings { on: boolean; seed: number; depth: number; beaters: boolean }
export const defaultAphex = (): AphexSettings => ({ on: false, seed: 1, depth: 0.35, beaters: true });
const noteSeed = (seed: number, note: number) => (Math.imul(seed | 0, 0x9e3779b1) ^ Math.imul(note + 1000, 0x85ebca6b)) >>> 0;

/** A deterministic variation per (seed, note): about half of every element's parameters move by up to
 *  ±depth of their range, gains and attacks wobble, and (optionally) the beater changes. */
export function aphexVary(spec: Spec, s: Sound, note: number, a: AphexSettings): Sound {
  const r = rng(noteSeed(a.seed, note)), d = a.depth;
  const patch = s.patch.map(e => {
    const ps = spec.methods[e.method];
    const params = e.params.map((v, k) => {
      const x = r(), y = r(); // always draw both so every note's stream is stable
      const sp = ps[k];
      if (!sp || x < 0.5) return v;
      return modulated(sp, v, fromUnit(sp, toUnit(sp, v) + (y * 2 - 1) * d));
    });
    const g = r(), at = r();
    return { ...e, params, gain: e.gain * Math.pow(2, (g * 2 - 1) * d), attack_ms: clamp((e.attack_ms ?? 0) + (at * 2 - 1) * 5 * d, 0, 5) };
  });
  return { ...s, patch, beater: a.beaters ? varyBeater(s.beater, rng(noteSeed(a.seed, note) ^ 0x5bd1e995), d) : s.beater };
}
// ---- Shift-played ("ghost") notes -------------------------------------------------------------
export const GHOST_VEL = 0.75, GHOST_DEPTH = 0.06;
/** A note played with Shift: the caller plays it at GHOST_VEL x velocity; the sound gets a slight,
 *  repeatable variation (about half the parameters move by up to 6 % of their range, gain and attack
 *  wobble a little) and a softer strike. The same note always gives the same ghost. */
export function ghost(spec: Spec, s: Sound, note: number): Sound {
  const v = aphexVary(spec, s, note, { on: true, seed: 0x6057, depth: GHOST_DEPTH, beaters: false });
  return { ...v, beater: { ...v.beater, hardness: clamp(v.beater.hardness - 0.1, 0, 1) } };
}

function varyBeater(b: Beater, r: () => number, d: number): Beater {
  const k = r(), h = r(), l = r(), t = r();
  const pool = BEATERS.filter(x => x !== 'none');
  return {
    kind: k < d ? pool[Math.floor((k / Math.max(d, 1e-9)) * pool.length) % pool.length] : b.kind,
    hardness: clamp(b.hardness + (h * 2 - 1) * d, 0, 1),
    layer: clamp(b.layer * Math.pow(2, (l * 2 - 1) * 2 * d), 0, 4),
    tone: clamp(b.tone + (t * 2 - 1) * d * 0.5, 0, 1),
  };
}

// ---- parameter locks ----------------------------------------------------------------------
/** Per-step overrides, keyed `"<element>:<field>"` (field = a key of fields.ts FIELDS or a parameter name) or `"beater:<field>"` / `"choke"`. Values are absolute. */
export type Locks = Record<string, number>;
const BEATER_FIELDS = ['hardness', 'layer', 'tone'] as const;

function getField(spec: Spec, s: Sound, key: string): number | undefined {
  if (key === 'choke') return s.choke;
  const [a, f] = key.split(':');
  if (a === 'beater') return (s.beater as any)[f];
  const e = s.patch[+a]; if (!e) return undefined;
  const fd = fieldByKey(f); if (fd) return fd.get(e);
  const k = spec.methods[e.method]?.findIndex(p => p.name === f) ?? -1;
  return k >= 0 ? e.params[k] : undefined;
}
function setField(spec: Spec, s: Sound, key: string, v: number) {
  if (key === 'choke') { s.choke = v; return; }
  const [a, f] = key.split(':');
  if (a === 'beater') { (s.beater as any)[f] = v; return; }
  const e = s.patch[+a]; if (!e) return;
  const fd = fieldByKey(f);
  if (fd) fd.set(e, v);
  else {
    const k = spec.methods[e.method]?.findIndex(p => p.name === f) ?? -1;
    if (k >= 0) e.params[k] = v; // a lock on a parameter the element's method lacks is ignored
  }
}
/** The sound with the locks applied (a copy; `s` is not changed). */
export function applyLocks(spec: Spec, s: Sound, locks: Locks | undefined): Sound {
  if (!locks || !Object.keys(locks).length) return s;
  const out = cloneSound(s);
  for (const [k, v] of Object.entries(locks)) setField(spec, out, k, v);
  return out;
}
/** Every lockable field where `view` differs from `base`: editing a copy of a sound and diffing records locks. */
export function diffLocks(spec: Spec, base: Sound, view: Sound): Locks {
  const keys: string[] = ['choke', ...BEATER_FIELDS.map(f => `beater:${f}`)];
  view.patch.forEach((e, i) => {
    FIELDS.forEach(f => keys.push(`${i}:${f.key}`));
    if (base.patch[i]?.method === e.method) spec.methods[e.method]?.forEach(p => keys.push(`${i}:${p.name}`));
  });
  const out: Locks = {};
  for (const k of keys) {
    const a = getField(spec, base, k), b = getField(spec, view, k);
    if (b !== undefined && a !== b) out[k] = b;
  }
  return out;
}

// ---- morph steps ---------------------------------------------------------------------------
/** A sound between `a` (f = 0) and `b` (f = 1). Numeric fields glide: parameters on a log scale and gains
 *  and durations geometrically, everything else linearly. Discrete fields (method, on, shape kind, beater
 *  kind, choke) switch at f = 0.5, and an element whose method differs between the two switches as a whole. */
export function morphSound(spec: Spec, a: Sound, b: Sound, f: number): Sound {
  f = clamp(f, 0, 1);
  if (f <= 0) return a;
  if (f >= 1) return b;
  const lin = (x: number, y: number) => x + (y - x) * f;
  const geo = (x: number, y: number) => (x > 0 && y > 0 ? x * Math.pow(y / x, f) : lin(x, y));
  const pick = <T,>(x: T, y: T) => (f < 0.5 ? x : y);
  const patch = a.patch.map((ea, i) => {
    const eb = b.patch[i];
    if (!eb) return ea;
    if (ea.method !== eb.method) return cloneSound({ patch: [pick(ea, eb)], beater: a.beater, choke: 0 }).patch[0];
    const ps = spec.methods[ea.method] ?? [];
    const o = cloneSound({ patch: [ea], beater: a.beater, choke: 0 }).patch[0];
    o.enabled = pick(ea.enabled, eb.enabled);
    o.gain = geo(ea.gain, eb.gain);
    o.delay_ms = lin(ea.delay_ms, eb.delay_ms);
    o.dur_ms = geo(ea.dur_ms, eb.dur_ms);
    o.attack_ms = lin(ea.attack_ms ?? 0, eb.attack_ms ?? 0);
    o.pan = lin(ea.pan ?? 0, eb.pan ?? 0);
    o.width = lin(ea.width ?? 0, eb.width ?? 0);
    o.params = ea.params.map((v, k) => {
      const w = eb.params[k] ?? v, sp = ps[k];
      return sp?.scale === 'log' && v > 0 && w > 0 ? geo(v, w) : lin(v, w);
    });
    o.lfo = pick(ea.lfo, eb.lfo);
    o.lfo_mult = geo(ea.lfo_mult ?? LFO_MULT.def, eb.lfo_mult ?? LFO_MULT.def);
    o.shape = { kind: pick(ea.shape?.kind ?? 'off', eb.shape?.kind ?? 'off'), amount: lin(ea.shape?.amount ?? 0, eb.shape?.amount ?? 0) };
    return o;
  });
  const ba = a.beater, bb = b.beater;
  return {
    patch,
    beater: { kind: pick(ba.kind, bb.kind), hardness: lin(ba.hardness, bb.hardness), layer: lin(ba.layer, bb.layer), tone: lin(ba.tone, bb.tone) },
    choke: pick(a.choke, b.choke),
    routes: pick(a.routes, b.routes),
  };
}
