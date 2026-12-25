// The sync contract with native players (the VST3/CLAP plugin, kd-play): everything the lab derives
// (kit slots, Aphex variation, ghost notes, mod knob, pitch scaling, p-locks) is resolved here into
// packed sounds, so the native side only plays them (crates/kd-host/src/baked.rs documents the format).
import { pack } from './engine';
import { Lab, noteSound } from './state';
import { Morph, STEPS, chainOf, stepNote } from './seq';

export const BAKED_FORMAT = 'kick-lab-baked';
/** Notes (semitones from the root key) that can be played live from MIDI. */
export const LIVE_NOTES: [number, number] = [-24, 36];

export interface Baked {
  format: string; version: 1; name: string; master: number;
  seq: { bpm: number; swing: number; chain: string; patterns: { on: boolean; vel: number; prob: number; ratchet: number; nudge: number; sound: number; note: number; chord?: number[] }[][]; origin: number[] };
  notes: Record<string, number>; ghost: Record<string, number>;
  sounds: number[][];
}

export function bake(lab: Lab): Baked {
  const sounds: number[][] = [], index = new Map<string, number>();
  // norms are left 0: the player computes them at its own sample rate
  const add = (note: number, locks?: Record<string, number>, ghost = false, morph?: Morph) => {
    const a = Array.from(pack(lab.spec, noteSound(note, locks, ghost, morph), lab.bus)), key = a.join(',');
    let i = index.get(key);
    if (i === undefined) { i = sounds.length; sounds.push(a); index.set(key, i); }
    return i;
  };
  add(0); // sound 0 carries the bus settings
  const notes: Record<string, number> = {}, ghost: Record<string, number> = {};
  const range = new Set<number>();
  for (let n = LIVE_NOTES[0]; n <= LIVE_NOTES[1]; n++) range.add(n);
  for (const k of Object.keys(lab.kit)) range.add(+k);
  for (const n of range) { notes[n] = add(n); ghost[n] = add(n, undefined, true); }
  // One baked pattern per distinct way a pattern plays in the chain: a morph step glides towards whatever
  // note step comes next, which can differ between two bars of the same pattern (letters A-P).
  const patterns: Baked['seq']['patterns'] = [], keys = new Map<string, number>();
  const chain = chainOf(lab.seq), letters = [...'ABCDEFGHIJKLMNOP'];
  const inChain = new Set(chain);
  const bakePattern = (pi: number, pos: number) => lab.seq.patterns[pi].steps.slice(0, STEPS).map((st, i) => {
    // off steps are baked too: a DAW parameter can switch one on
    const nt = stepNote(lab.seq, pi, pos, i);
    // a chord's further notes become further sounds (played together, or strummed by a ratchet)
    const chord = !st.morph && st.chord?.length ? st.chord.map(n => add(n, st.locks, st.ghost)) : undefined;
    return { on: st.on, vel: st.vel, prob: st.prob, ratchet: st.ratchet, nudge: st.nudge,
      sound: add(nt.note, st.locks, st.ghost, nt.morph), note: nt.note, ...(chord ? { chord } : {}) };
  });
  const origin: number[] = [];
  for (let pi = 0; pi < lab.seq.patterns.length; pi++) { // A-D keep their letters (unused ones too)
    const pos = chain.indexOf(pi);
    patterns[pi] = bakePattern(pi, Math.max(0, pos));
    origin[pi] = pi;
    keys.set(`${pi}|${JSON.stringify(patterns[pi])}`, pi);
  }
  const chainOut = chain.map((pi, pos) => {
    if (!inChain.has(pi)) return letters[pi];
    const p = bakePattern(pi, pos), key = `${pi}|${JSON.stringify(p)}`;
    let idx = keys.get(key);
    if (idx === undefined) {
      if (patterns.length >= letters.length) return letters[pi]; // out of letters: use the first occurrence's bake
      idx = patterns.push(p) - 1; keys.set(key, idx); origin[idx] = pi;
    }
    return letters[idx];
  }).join('');
  return { format: BAKED_FORMAT, version: 1, name: lab.name, master: lab.master,
    seq: { bpm: lab.seq.bpm, swing: lab.seq.swing, chain: chainOut, patterns, origin }, notes, ghost, sounds };
}
