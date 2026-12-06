// Rhythm capture: turn hits played by hand (keyboard, MIDI) into sequencer patterns. Pure: the
// recorder just collects {t, note, vel}; `capture()` finds the tempo, the grid phase and the bar
// line, quantises to 16ths and fills patterns A-D (repeated bars share a pattern) and the chain.
import { PATTERNS, PATTERN_NAMES, Pattern, STEPS, Step, newPattern, newStep } from './seq';
import { clamp } from './util';

export interface Played { t: number; note: number; vel: number; /** Played with Shift (ghost note). */ ghost?: boolean }

/** A silence at least this long ends a phrase; capture uses the last phrase. */
export const PHRASE_GAP = 2.5;
const MAX_KEEP = 512;

export class Recorder {
  private ev: Played[] = [];
  /** After `reset()`: the phrase is everything since then (pauses do not split it) and its first hit starts pattern A. */
  anchored = false;
  push(p: Played) { this.ev.push(p); if (this.ev.length > MAX_KEEP) this.ev.splice(0, this.ev.length - MAX_KEEP); }
  /** The last phrase: the trailing run of hits with no gap of PHRASE_GAP or more. */
  phrase(): Played[] {
    if (this.anchored) return [...this.ev];
    let i = this.ev.length - 1;
    while (i > 0 && this.ev[i].t - this.ev[i - 1].t < PHRASE_GAP) i--;
    return this.ev.slice(Math.max(0, i));
  }
  clear() { this.ev = []; this.anchored = false; }
  /** Start a fresh capture: forget earlier hits; the next hit becomes the first step of pattern A. */
  reset() { this.ev = []; this.anchored = true; }
}

export interface CaptureOptions {
  /** Use this tempo instead of detecting one. */
  bpm?: number;
  /** Tempo to prefer when detection is unsure (the current BPM). */
  hintBpm?: number;
  /** Keep the timing offsets from the grid as step nudge (micro-timing). */
  feel?: boolean;
  /** The first hit is step 1 of pattern A (no search for the bar line). */
  anchor?: boolean;
  /** Search range for detection. */
  minBpm?: number; maxBpm?: number;
}

export interface Captured {
  bpm: number; detected: boolean;
  patterns: Pattern[];
  chain: string;
  /** Bars played (before repeats were merged) and hits used. */
  bars: number; hits: number;
  /** Hits beyond the 4 bars that were dropped. */
  dropped: number;
  /** Mean absolute timing error to the grid, in 16ths (0 = perfectly on the grid). */
  error: number;
}

/** Position of every hit on a 16th grid of `q` seconds starting at `t0`, and the residuals. */
function grid(ts: number[], t0: number, q: number) {
  const x = ts.map(t => (t - t0) / q), k = x.map(Math.round);
  return { k, e: x.map((v, i) => v - k[i]) };
}

/** Least-squares grid start for 16th length `q`: the first hit, moved by the mean residual. */
function fitStart(ts: number[], q: number) {
  let t0 = ts[0];
  for (let it = 0; it < 3; it++) {
    const { e } = grid(ts, t0, q);
    t0 += (e.reduce((a, b) => a + b, 0) / e.length) * q;
  }
  return t0;
}

/** How badly a tempo explains the hits: timing error (in 16ths, squared) plus a small cost for hits
 *  off the 8th / quarter grid (so a doubled tempo, where every hit looks like an 8th, does not win by
 *  default, and a halved one, where 8ths become 16ths, costs more), plus a nudge toward the hint. */
function tempoCost(ts: number[], bpm: number, hint?: number) {
  const q = 15 / bpm, t0 = fitStart(ts, q);
  const { k, e } = grid(ts, t0, q);
  let c = 0;
  for (let i = 0; i < k.length; i++) c += e[i] * e[i] + (k[i] % 4 === 0 ? 0 : k[i] % 2 === 0 ? 0.01 : 0.03);
  c /= k.length;
  if (hint) c += 0.004 * Math.abs(Math.log2(bpm / hint));
  return c;
}

export function detectBpm(ts: number[], o: CaptureOptions = {}): number {
  const lo = o.minBpm ?? 80, hi = o.maxBpm ?? 160;
  if (ts.length < 3) return o.hintBpm ?? 120;
  let best = lo, bc = Infinity;
  for (let b = lo; b <= hi + 1e-9; b += 0.25) {
    const c = tempoCost(ts, b, o.hintBpm);
    if (c < bc) { bc = c; best = b; }
  }
  // round to a tidy value when that costs (almost) nothing
  for (const r of [Math.round(best), Math.round(best * 2) / 2]) if (tempoCost(ts, r, o.hintBpm) <= bc * 1.02 + 1e-6) return r;
  return best;
}

/** Quantise a phrase into patterns. Returns null with fewer than 2 hits. */
export function capture(played: Played[], o: CaptureOptions = {}): Captured | null {
  if (played.length < 2) return null;
  const ev = [...played].sort((a, b) => a.t - b.t);
  const ts = ev.map(p => p.t);
  const detected = !o.bpm;
  const bpm = o.bpm ?? detectBpm(ts, o);
  const q = 15 / bpm;
  let { k, e } = grid(ts, fitStart(ts, q), q);
  const k0 = k[0];
  k = k.map(v => v - k0);

  // bar line: the shift (0..15 steps before the first hit) that puts the most accented steps on
  // downbeats and quarters. Each step counts once, at its loudest hit (a roll is not an accent).
  // Ties go to the bar that starts on the first strong hit (soft hits before it are a pickup), then
  // to starting on the first hit.
  const stepVel = new Map<number, number>();
  k.forEach((s, i) => stepVel.set(s, Math.max(stepVel.get(s) ?? 0, ev[i].vel)));
  const loudest = Math.max(...stepVel.values());
  const firstStrong = Math.min(...[...stepVel].filter(([, v]) => v >= 0.9 * loudest).map(([s]) => s));
  let shift = 0, bestScore = -Infinity;
  for (let s = 0; s < (o.anchor ? 0 : STEPS); s++) {
    let sc = (s === 0 ? 0.6 : 0) + ((firstStrong + s) % STEPS === 0 ? 1 : 0);
    for (const [st, v] of stepVel) { const pos = (st + s) % STEPS; sc += v * (pos === 0 ? 2 : pos % 4 === 0 ? 1 : pos % 2 === 0 ? 0.2 : 0); }
    if (sc > bestScore + 1e-9) { bestScore = sc; shift = s; }
  }
  k = k.map(v => v + shift);

  const bars = Math.floor(k[k.length - 1] / STEPS) + 1;
  const keepBars = Math.min(bars, PATTERNS);
  const raw: Pattern[] = Array.from({ length: keepBars }, () => newPattern());
  let dropped = 0;
  // group hits by step
  const byStep = new Map<number, number[]>();
  k.forEach((s, i) => { if (s >= keepBars * STEPS) { dropped++; return; } byStep.set(s, [...(byStep.get(s) ?? []), i]); });
  for (const [s, idx] of byStep) {
    const st: Step = newStep(true);
    const loud = idx.reduce((a, b) => (ev[b].vel > ev[a].vel ? b : a), idx[0]);
    st.note = ev[loud].note;
    st.ghost = ev[loud].ghost ? true : undefined; // the loudest hit decides, like note and nudge
    st.vel = +clamp(Math.max(...idx.map(i => ev[i].vel)), 0.05, 1).toFixed(2);
    st.ratchet = clamp(idx.length, 1, 4);
    st.nudge = o.feel ? +clamp(e[loud], -0.5, 0.5).toFixed(2) : 0; // timing of the loudest hit, like note and velocity
    raw[Math.floor(s / STEPS)].steps[s % STEPS] = st;
  }

  // repeated bars share a pattern (same steps on, same notes, same ratchets)
  const sig = (p: Pattern) => p.steps.map(s => (s.on ? `${s.note}:${s.ratchet}${s.ghost ? "g" : ""}` : "-")).join(',');
  const patterns: Pattern[] = [], chain: number[] = [], sigs: string[] = [], counts: number[] = [];
  for (const p of raw) {
    const j = sigs.indexOf(sig(p));
    if (j < 0) { sigs.push(sig(p)); patterns.push(p); counts.push(1); chain.push(patterns.length - 1); continue; }
    // average the velocities of the repeats into the shared pattern
    patterns[j].steps.forEach((s, i) => { if (s.on) s.vel = +((s.vel * counts[j] + p.steps[i].vel) / (counts[j] + 1)).toFixed(2); });
    counts[j]++; chain.push(j);
  }
  const error = e.reduce((a, b) => a + Math.abs(b), 0) / e.length;
  return { bpm, detected, patterns, chain: chain.map(i => PATTERN_NAMES[i]).join(''), bars, hits: ev.length - dropped, dropped, error };
}
