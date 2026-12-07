// The sync contract with native players (the VST3/CLAP plugin, kd-play): everything the lab derives
// (kit slots, Aphex variation, ghost notes, mod knob, pitch scaling, p-locks) is resolved here into
// packed sounds, so the native side only plays them (crates/kd-host/src/baked.rs documents the format).
import { pack } from './engine';
import { Lab, noteSound } from './state';
import { STEPS } from './seq';

export const BAKED_FORMAT = 'kick-lab-baked';
/** Notes (semitones from the root key) that can be played live from MIDI. */
export const LIVE_NOTES: [number, number] = [-12, 24];

export interface Baked {
  format: string; version: 1; name: string; master: number;
  seq: { bpm: number; swing: number; chain: string; patterns: { on: boolean; vel: number; prob: number; ratchet: number; nudge: number; sound: number }[][] };
  notes: Record<string, number>; ghost: Record<string, number>;
  sounds: number[][];
}

export function bake(lab: Lab): Baked {
  const sounds: number[][] = [], index = new Map<string, number>();
  // norms are left 0: the player computes them at its own sample rate
  const add = (note: number, locks?: Record<string, number>, ghost = false) => {
    const a = Array.from(pack(lab.spec, noteSound(note, locks, ghost), lab.bus)), key = a.join(',');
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
  const patterns = lab.seq.patterns.map(p => p.steps.slice(0, STEPS).map(st => ({
    on: st.on, vel: st.vel, prob: st.prob, ratchet: st.ratchet, nudge: st.nudge,
    sound: st.on ? add(st.note, st.locks, st.ghost) : 0,
  })));
  return { format: BAKED_FORMAT, version: 1, name: lab.name, master: lab.master,
    seq: { bpm: lab.seq.bpm, swing: lab.seq.swing, chain: lab.seq.chain, patterns }, notes, ghost, sounds };
}
