// Mod table (big knob) and beater wheel: random tables that move parameters when a knob turns. Pure.
import { BEATERS, Beater, Patch, Route, Spec, isLfo } from './engine';
import { fromUnit, modulated, toUnit } from './notes';
import { clamp, rng } from './util';

export type Curve = 'lin' | 'sq' | 'sin' | 'step';
export const CURVES: Curve[] = ['lin', 'sq', 'sin', 'step'];
export const curveFn = (c: Curve, k: number) =>
  c === 'lin' ? k : c === 'sq' ? Math.sign(k) * k * k : c === 'sin' ? Math.sin(Math.PI * k) : Math.round(k * 3) / 3;

/** One row of the mod table: element `el`, its `target` (gain, attack_ms or a parameter name), depth -1..1.
 *  `src` is the LFO element that drives it; without one the mod knob does. */
export interface ModEntry { el: number; target: string; depth: number; curve: Curve; src?: number }

/** The rows LFOs drive, as the sound carries them to the engine. */
export const lfoRoutes = (mods: ModEntry[]): Route[] => mods.filter((m): m is ModEntry & { src: number } => m.src !== undefined).map(m => ({ ...m }));

/** Everything a row of element `e` can move. */
export const targetsOf = (spec: Spec, e: Patch[number]) => ['gain', 'attack_ms', ...spec.methods[e.method].map(p => p.name)];

export function randomMods(spec: Spec, patch: Patch, n: number, maxDepth: number, seed: number): ModEntry[] {
  const r = rng(seed);
  const targets: { el: number; target: string }[] = [];
  patch.forEach((e, i) => {
    if (!e.enabled) return;
    targets.push({ el: i, target: 'gain' }, { el: i, target: 'attack_ms' });
    spec.methods[e.method].forEach(p => targets.push({ el: i, target: p.name }));
  });
  const mods: ModEntry[] = [];
  for (let k = 0; k < n && targets.length; k++) {
    const t = targets.splice(Math.floor(r() * targets.length), 1)[0];
    mods.push({ ...t, depth: +((r() * 2 - 1) * maxDepth).toFixed(3), curve: CURVES[Math.floor(r() * CURVES.length)] });
  }
  return mods;
}

/** The patch with the mod table applied at knob position `knob` (-1..1); a copy. */
export function applyMods(spec: Spec, patch: Patch, mods: ModEntry[], knob: number): Patch {
  if (!mods.length || knob === 0) return patch;
  const eff: Patch = patch.map(e => ({ ...e, params: [...e.params] }));
  for (const m of mods) {
    if (m.src !== undefined) continue; // driven by an LFO, while the sound plays
    const e = eff[m.el]; if (!e) continue;
    const d = m.depth * curveFn(m.curve, knob);
    if (m.target === 'gain') { e.gain *= Math.pow(2, 2 * d); continue; }
    if (m.target === 'attack_ms') { e.attack_ms = clamp((e.attack_ms ?? 0) + 5 * d, 0, 5); continue; }
    const k = spec.methods[e.method].findIndex(p => p.name === m.target); if (k < 0) continue;
    const p = spec.methods[e.method][k];
    e.params[k] = modulated(p, e.params[k], fromUnit(p, toUnit(p, e.params[k]) + d));
  }
  return eff;
}

export const validMods = (j: any, nEl: number): ModEntry[] => (Array.isArray(j) ? j : []).filter((m: ModEntry) =>
  CURVES.includes(m.curve) && Number.isFinite(m.depth) && Number.isInteger(m.el) && m.el >= 0 && m.el < nEl && typeof m.target === 'string' &&
  (m.src === undefined || (Number.isInteger(m.src) && m.src >= 0 && m.src < nEl)));

/** Does entry `m` move something in `patch`? (An element whose method lacks the parameter ignores it.) */
export const modApplies = (spec: Spec, patch: Patch, m: ModEntry) => {
  const e = patch[m.el];
  if (m.src !== undefined && (!patch[m.src]?.enabled || !isLfo(patch[m.src]) || m.target === 'attack_ms' || m.target === 'release_ms')) return false;
  return !!e && (m.target === 'gain' || m.target === 'attack_ms' || spec.methods[e.method]?.some(p => p.name === m.target));
};

/** The mod table file (`modtable.json`: `{seed, knob, mods: [...]}`) and the `mods` part of a saved
 *  patch (`{seed, knob, entries: [...]}`) both load here. `knob` is absent in older files. */
export function modTableFromJson(j: any, nEl: number): { mods: ModEntry[]; seed: number; knob?: number; dropped: number } | null {
  const t = Array.isArray(j?.mods) ? j : j?.mods && Array.isArray(j.mods.entries) ? { ...j.mods, mods: j.mods.entries } : Array.isArray(j?.entries) ? { ...j, mods: j.entries } : null;
  if (!t) return null;
  const mods = validMods(t.mods, nEl);
  return { mods, seed: Number.isFinite(t.seed) ? t.seed : 0, knob: Number.isFinite(t.knob) ? clamp(t.knob, -1, 1) : undefined, dropped: t.mods.length - mods.length };
}
export const modTableToJson = (mods: ModEntry[], seed: number, knob: number) => ({ version: 2, type: 'modtable', seed, knob, mods });

// ---- beater wheel ------------------------------------------------------------------------------
export type BTarget = 'hardness' | 'layer' | 'tone';
export interface BEntry { target: BTarget; depth: number; curve: Curve }
/** The wheel sweeps through `kinds` (centre = the beater you set) and moves hardness / tick / tone. */
export interface BeaterWheel { seed: number; kinds: string[]; entries: BEntry[] }
export const emptyWheel = (): BeaterWheel => ({ seed: 0, kinds: [], entries: [] });

export function randomWheel(nKinds: number, maxDepth: number, seed: number): BeaterWheel {
  const r = rng(seed);
  const pool = BEATERS.filter(k => k !== 'none');
  const kinds: string[] = [];
  while (kinds.length < Math.min(nKinds, pool.length)) {
    const k = pool[Math.floor(r() * pool.length)];
    if (!kinds.includes(k)) kinds.push(k);
  }
  const entries: BEntry[] = (['hardness', 'layer', 'tone'] as BTarget[]).map(target => ({
    target, depth: +((r() * 2 - 1) * maxDepth).toFixed(3), curve: CURVES[Math.floor(r() * CURVES.length)],
  }));
  return { seed, kinds, entries };
}

export function applyWheel(beater: Beater, w: BeaterWheel, knob: number): Beater {
  if (knob === 0 || (!w.kinds.length && !w.entries.length)) return beater;
  const b = { ...beater };
  if (w.kinds.length && Math.abs(knob) > 0.05) b.kind = w.kinds[Math.min(w.kinds.length - 1, Math.floor(((knob + 1) / 2) * w.kinds.length))];
  for (const m of w.entries) {
    const d = m.depth * curveFn(m.curve, knob);
    if (m.target === 'hardness') b.hardness = clamp(b.hardness + d, 0, 1);
    else if (m.target === 'layer') b.layer = clamp(b.layer + d * 2, 0, 4);
    else b.tone = clamp(b.tone + d, 0, 1);
  }
  return b;
}

/** Beater wheel file or the `wheel` part of a saved patch; `knob` is absent in older files. */
export function wheelFromJson(j: any): { wheel: BeaterWheel; knob?: number } {
  const w = j?.wheel && typeof j.wheel === 'object' ? j.wheel : j;
  return { wheel: validWheel(w), knob: Number.isFinite(w?.knob) ? clamp(w.knob, -1, 1) : undefined };
}

export const validWheel = (j: any): BeaterWheel => ({
  seed: j?.seed ?? 0,
  kinds: (j?.kinds ?? []).filter((k: string) => BEATERS.includes(k as (typeof BEATERS)[number])),
  entries: (j?.entries ?? []).filter((m: BEntry) => ['hardness', 'layer', 'tone'].includes(m.target) && CURVES.includes(m.curve) && Number.isFinite(m.depth)),
});
