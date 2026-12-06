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

export interface Hit { t: number; step: number; note: number; vel: number; locks?: Locks; ghost?: boolean }
/** The hits of one step (none if off or the probability roll fails; several for a ratchet). */
export function stepHits(seq: Seq, pattern: number, i: number, rand: () => number): Hit[] {
  const st = seq.patterns[pattern].steps[i];
  if (!st.on || rand() >= st.prob) return [];
  const sd = stepDur(seq.bpm), n = clamp(Math.round(st.ratchet), 1, 4);
  const t0 = stepStart(i, seq.bpm, seq.swing) + clamp(st.nudge, -0.5, 0.5) * sd;
  return Array.from({ length: n }, (_, j) => ({
    t: Math.max(0, t0 + (j * sd) / n), step: i, note: st.note,
    vel: j === 0 ? st.vel : st.vel * 0.75, // softer rolls after the first hit
    locks: st.locks, ghost: st.ghost,
  }));
}
/** All hits of a pattern played as one bar. */
export const barHits = (seq: Seq, pattern: number, rand: () => number): Hit[] =>
  Array.from({ length: STEPS }, (_, i) => stepHits(seq, pattern, i, rand)).flat();

/** Fill missing fields of a loaded sequence (older files had one 16-step pattern). */
export function normaliseSeq(j: any): Seq | null {
  if (!j) return null;
  const fixStep = (s: any): Step => ({ ...newStep(), ...s, locks: s?.locks && typeof s.locks === 'object' ? s.locks : undefined, ghost: s?.ghost ? true : undefined });
  const pats: Pattern[] = Array.isArray(j.patterns)
    ? j.patterns.slice(0, PATTERNS).map((p: any) => ({ steps: Array.from({ length: STEPS }, (_, i) => fixStep(p?.steps?.[i])) }))
    : Array.isArray(j.steps) ? [{ steps: Array.from({ length: STEPS }, (_, i) => fixStep(j.steps[i])) }] : [];
  while (pats.length < PATTERNS) pats.push(newPattern());
  return { bpm: clamp(+j.bpm || 124, 40, 300), swing: clamp(+j.swing || 0, 0, 0.5), patterns: pats, edit: clamp(+j.edit || 0, 0, 3), chain: typeof j.chain === 'string' ? j.chain : 'A' };
}
