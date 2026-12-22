// Kit: one stored Sound per key, and resolving what a note plays. Pure; the panel is panels/kit.ts.
import { Sound, Spec, cloneSound } from './engine';
import { AphexSettings, Locks, aphexVary, applyLocks, transpose } from './notes';

export interface Slot { name: string; sound: Sound }
/** Keyed by note (semitones, the same numbers the keyboard, MIDI and sequencer use). */
export type Kit = Record<number, Slot>;

/** Everything needed to turn a note into a Sound. */
export interface PlayContext {
  spec: Spec;
  /** The edited sound with the mod knob and beater wheel already applied. */
  base: Sound;
  kit: Kit;
  kitOn: boolean;
  aphex: AphexSettings;
  /** 1 = 12 notes per octave. */
  pitchScale: number;
}

/** The sound a note plays. A kit slot plays exactly as stored (no transposition, no Aphex variation);
 *  otherwise the base sound gets the Aphex variation for this note (if on) and is transposed. Step locks
 *  apply first in both cases, so a lock means the same thing as editing the sound. */
export function resolveNote(c: PlayContext, note: number, locks?: Locks): Sound {
  const slot = c.kitOn ? c.kit[note] : undefined;
  if (slot) return applyLocks(c.spec, slot.sound, locks);
  // locks win over the Aphex variation (a locked value plays exactly), but come before pitch transposition
  let s = c.aphex.on ? aphexVary(c.spec, c.base, note, c.aphex) : c.base;
  s = applyLocks(c.spec, s, locks);
  return { ...s, patch: transpose(c.spec, s.patch, note, c.pitchScale) };
}

/** Store a copy of a sound on a key. */
export function assign(kit: Kit, note: number, name: string, sound: Sound) { kit[note] = { name, sound: cloneSound(sound) }; }

/** Kit as JSON-safe data (keys become strings) and back, dropping anything malformed. */
export const kitToJson = (kit: Kit) => Object.fromEntries(Object.entries(kit));
export function kitFromJson(j: any): Kit {
  const out: Kit = {};
  if (!j || typeof j !== 'object') return out;
  for (const [k, v] of Object.entries(j as Record<string, any>)) {
    const n = Number(k);
    if (Number.isInteger(n) && v?.sound?.patch && Array.isArray(v.sound.patch))
      out[n] = { name: String(v.name ?? `note ${n}`), sound: { patch: v.sound.patch, beater: v.sound.beater, choke: +v.sound.choke || 0, routes: Array.isArray(v.sound.routes) ? v.sound.routes : undefined } };
  }
  return out;
}
