// Mod table (big knob) and beater wheel: random tables that move parameters when a knob turns. Pure.
import { BEATERS, Beater, Patch, Spec } from './engine';
import { fromUnit, toUnit } from './notes';
import { clamp, rng } from './util';

export type Curve = 'lin' | 'sq' | 'sin' | 'step';
export const CURVES: Curve[] = ['lin', 'sq', 'sin', 'step'];
export const curveFn = (c: Curve, k: number) =>
  c === 'lin' ? k : c === 'sq' ? Math.sign(k) * k * k : c === 'sin' ? Math.sin(Math.PI * k) : Math.round(k * 3) / 3;

/** One row of the mod table: element `el`, its `target` (gain, attack_ms or a parameter name), depth -1..1. */
export interface ModEntry { el: number; target: string; depth: number; curve: Curve }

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
    const e = eff[m.el]; if (!e) continue;
    const d = m.depth * curveFn(m.curve, knob);
    if (m.target === 'gain') { e.gain *= Math.pow(2, 2 * d); continue; }
    if (m.target === 'attack_ms') { e.attack_ms = clamp((e.attack_ms ?? 0) + 5 * d, 0, 5); continue; }
    const k = spec.methods[e.method].findIndex(p => p.name === m.target); if (k < 0) continue;
    const p = spec.methods[e.method][k];
    e.params[k] = fromUnit(p, toUnit(p, e.params[k]) + d);
  }
  return eff;
}

export const validMods = (j: any, nEl: number): ModEntry[] => (Array.isArray(j) ? j : []).filter((m: ModEntry) =>
  CURVES.includes(m.curve) && Number.isFinite(m.depth) && Number.isInteger(m.el) && m.el >= 0 && m.el < nEl && typeof m.target === 'string');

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

export const validWheel = (j: any): BeaterWheel => ({
  seed: j?.seed ?? 0,
  kinds: (j?.kinds ?? []).filter((k: string) => BEATERS.includes(k as (typeof BEATERS)[number])),
  entries: (j?.entries ?? []).filter((m: BEntry) => ['hardness', 'layer', 'tone'].includes(m.target) && CURVES.includes(m.curve) && Number.isFinite(m.depth)),
});
