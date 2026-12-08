// Sequencer model: four 16-step patterns (A-D), a chain, and the pure step -> hit expansion shared by the
// live scheduler (main thread -> worklet) and the loop exporter. Times are in seconds from the bar start.
import { Locks } from './notes';
import { clamp } from './util';

export const STEPS = 16, PATTERNS = 4, PATTERN_NAMES = 'ABCD';

export interface Step {
  on: boolean;
  /** Semitones above the patch (pitch scaling applies) or the kit key. */
  note: number;
  vel: number;
  /** Chance the step plays, 0..1. */
  prob: number;
  /** Retriggers inside the step (1 = once, 2-4 = roll). */
  ratchet: number;
  /** Micro-timing: shift by this fraction of a step, -0.5..0.5. */
  nudge: number;
  /** Parameter locks applied to this step's sound. */
  locks?: Locks;
  /** Further notes played together with `note` (a chord, typed "0,2,4"); with a ratchet they are strummed instead. */
  chord?: number[];
  /** Morph step (Aphex mode): no note of its own, it glides from the previous note step's sound to the next one's. */
  morph?: boolean;
  /** Played with Shift when captured: plays as a ghost note (slightly varied sound). Not shown in the grid. */
  ghost?: boolean;
}
export interface Pattern { steps: Step[] }
export interface Seq { bpm: number; swing: number; patterns: Pattern[]; edit: number; chain: string }

export const newStep = (on = false): Step => ({ on, note: 0, vel: 0.9, prob: 1, ratchet: 1, nudge: 0 });
export const newPattern = (fourFloor = false): Pattern => ({ steps: Array.from({ length: STEPS }, (_, i) => newStep(fourFloor && i % 4 === 0)) });
export const newSeq = (): Seq => ({ bpm: 124, swing: 0, patterns: [newPattern(true), newPattern(), newPattern(), newPattern()], edit: 0, chain: 'A' });

/** Duration of one 16th. */
export const stepDur = (bpm: number) => 60 / bpm / 4;
export const barDur = (bpm: number) => STEPS * stepDur(bpm);
/** Start of step i in the bar; swing delays every second 16th by `swing` × a 16th. */
export const stepStart = (i: number, bpm: number, swing: number) => stepDur(bpm) * (i + (i % 2 ? swing : 0));

/** Pattern indices to play, from a chain like "AABC" (unknown letters ignored; empty = the edited pattern). */
export function chainOf(seq: Seq): number[] {
  const c = [...seq.chain.toUpperCase()].map(ch => PATTERN_NAMES.indexOf(ch)).filter(i => i >= 0);
  return c.length ? c : [seq.edit];
}

export interface Hit { t: number; step: number; note: number; vel: number; locks?: Locks; ghost?: boolean; morph?: Morph }
/** A morph step resolved: it plays `from` -> `to` at fraction `f` (0 < f < 1). */
export interface Morph { to: number; f: number }
/** What a step plays as a note: its own, or for a morph step the glide between its neighbouring note steps
 *  (the nearest sounding non-morph step before and after it, through the whole chain, wrapping). With only
 *  one neighbour (or none) it plays that note (or its own) as a normal step. `chainPos` = which bar of the
 *  chain the step is in. */
export function stepNote(seq: Seq, pattern: number, chainPos: number, i: number): { note: number; morph?: Morph } {
  const st = seq.patterns[pattern].steps[i];
  if (!st.morph) return { note: st.note };
  const chain = chainOf(seq), total = chain.length * STEPS, here = (chainPos % chain.length) * STEPS + i;
  const at = (k: number) => seq.patterns[chain[Math.floor(k / STEPS) % chain.length]].steps[k % STEPS];
  const find = (dir: 1 | -1) => {
    for (let d = 1; d < total; d++) {
      const k = (((here + dir * d) % total) + total) % total, s = at(k);
      if (s.on && !s.morph) return { s, d };
    }
    return null;
  };
  const a = find(-1), b = find(1);
  if (!a && !b) return { note: st.note };
  if (!a || !b) return { note: (a ?? b)!.s.note };
  if (a.s.note === b.s.note) return { note: a.s.note };
  return { note: a.s.note, morph: { to: b.s.note, f: a.d / (a.d + b.d) } };
}

export const MAX_CHORD = 8;
/** The notes of a step, the first being `note` ("0,2,4" -> [0,2,4]). */
export const stepNotes = (st: Step): number[] => [st.note, ...(st.chord ?? [])];
/** Parse a typed chord: numbers separated by commas / spaces / semicolons (at most MAX_CHORD, each -36..36). */
export function parseChord(text: string): number[] | null {
  const parts = text.split(/[\s,;]+/).filter(Boolean);
  if (!parts.length || parts.length > MAX_CHORD) return null;
  const v = parts.map(p => Number(p.replace(',', '.')));
  return v.every(Number.isFinite) ? v.map(x => clamp(Math.round(x), -36, 36)) : null;
}

/** The hits of one step (none if off or the probability roll fails). A ratchet retriggers the step; a chord
 *  plays its notes together, or, with a ratchet, one after the other across the step (a strum: hit j plays
 *  note j of the chord, wrapping). */
export function stepHits(seq: Seq, pattern: number, i: number, rand: () => number, chainPos = 0): Hit[] {
  const st = seq.patterns[pattern].steps[i];
  if (!st.on || rand() >= st.prob) return [];
  const nt = stepNote(seq, pattern, chainPos, i);
  const sd = stepDur(seq.bpm), n = clamp(Math.round(st.ratchet), 1, 4);
  const t0 = stepStart(i, seq.bpm, seq.swing) + clamp(st.nudge, -0.5, 0.5) * sd;
  const notes = st.morph ? [nt.note] : stepNotes(st), k = notes.length;
  const hit = (t: number, note: number, vel: number): Hit => ({ t: Math.max(0, t), step: i, note, morph: nt.morph, vel, locks: st.locks, ghost: st.ghost });
  if (k > 1 && n === 1) return notes.map(note => hit(t0, note, st.vel / Math.sqrt(k))); // together (level shared)
  return Array.from({ length: n }, (_, j) => hit(t0 + (j * sd) / n, notes[j % k], j === 0 ? st.vel : st.vel * 0.75)); // softer rolls after the first hit
}
/** All hits of a pattern played as one bar. */
export const barHits = (seq: Seq, pattern: number, rand: () => number, chainPos = 0): Hit[] =>
  Array.from({ length: STEPS }, (_, i) => stepHits(seq, pattern, i, rand, chainPos)).flat();

const normChord = (c: any): number[] | undefined => {
  const v = Array.isArray(c) ? c.map(Number).filter(Number.isFinite).slice(0, MAX_CHORD - 1).map(x => clamp(Math.round(x), -36, 36)) : [];
  return v.length ? v : undefined;
};
/** Fill missing fields of a loaded sequence (older files had one 16-step pattern). */
export function normaliseSeq(j: any): Seq | null {
  if (!j) return null;
  const fixStep = (s: any): Step => ({ ...newStep(), ...s, locks: s?.locks && typeof s.locks === 'object' ? s.locks : undefined, ghost: s?.ghost ? true : undefined, morph: s?.morph ? true : undefined, chord: normChord(s?.chord) });
  const pats: Pattern[] = Array.isArray(j.patterns)
    ? j.patterns.slice(0, PATTERNS).map((p: any) => ({ steps: Array.from({ length: STEPS }, (_, i) => fixStep(p?.steps?.[i])) }))
    : Array.isArray(j.steps) ? [{ steps: Array.from({ length: STEPS }, (_, i) => fixStep(j.steps[i])) }] : [];
  while (pats.length < PATTERNS) pats.push(newPattern());
  return { bpm: clamp(+j.bpm || 124, 40, 300), swing: clamp(+j.swing || 0, 0, 0.5), patterns: pats, edit: clamp(+j.edit || 0, 0, 3), chain: typeof j.chain === 'string' ? j.chain : 'A' };
}
