// The lab's state, what is derived from it, and the change hub. Panels read and write `lab`, then call
// `changed()`; listeners (audio sync, preview, panel redraws) subscribe with `onChange`.
//
// The "edit context" decides which Sound the sound panels (elements, parameters, beater, choke) edit:
// the base patch, a kit slot, or a sequencer step's parameter locks. For locks the panels edit a copy
// (`view`) and every change is diffed against the base into the step's locks.
import { Bus, Patch, Sound, Spec, cloneSound, defaultBeater, defaultBus, emptyPatch } from './engine';
import { Kit, PlayContext, resolveNote } from './kit';
import { BeaterWheel, ModEntry, applyMods, applyWheel, emptyWheel, lfoRoutes } from './mods';
import { AphexSettings, Locks, applyLocks, defaultAphex, diffLocks, ghost, morphSound } from './notes';
import { Morph, Seq, chainOf, newSeq, stepNote } from './seq';

export interface Preset {
  name: string; group?: string; inspiration: string; master: number;
  beater?: Partial<Sound['beater']>; reverb?: Partial<Bus['reverb']>; granular?: Partial<Bus['granular']>; choke?: number; patch: Patch;
}

export type Edit =
  | { kind: 'base' }
  | { kind: 'slot'; note: number }
  | { kind: 'lock'; pattern: number; step: number; view: Sound; ref: Sound };

export interface Lab {
  spec: Spec; presets: Preset[];
  /** The edited sound (what the panels show in base mode). */
  base: Sound;
  bus: Bus;
  master: number; vel: number;
  aphex: AphexSettings;
  /** 1 = 12 notes per octave. */
  pitchScale: number;
  kit: Kit; kitOn: boolean;
  seq: Seq;
  mods: ModEntry[]; modSeed: number; knob: number;
  wheel: BeaterWheel; wheelKnob: number;
  /** MIDI controller number -> parameter, see midimap.ts (saved with the patch). */
  midiMap: Record<string, number>;
  /** Notes of the last played note or chord (what exports render). */
  chord: number[];
  name: string;
  edit: Edit;
  /** Selected element row. */
  sel: number;
}

export let lab: Lab;

export function initLab(spec: Spec, presets: Preset[]) {
  lab = {
    spec, presets,
    base: { patch: emptyPatch(spec), beater: defaultBeater(), choke: 0 },
    bus: defaultBus(), master: 0.7, vel: 0.9,
    aphex: defaultAphex(), pitchScale: 1,
    kit: {}, kitOn: true,
    seq: newSeq(),
    mods: [], modSeed: 0, knob: 0,
    wheel: emptyWheel(), wheelKnob: 0,
    midiMap: {},
    chord: [0], name: 'kick', edit: { kind: 'base' }, sel: 0,
  };
}

/** The base sound with the mod knob and beater wheel applied. */
export const effectiveBase = (): Sound => ({
  patch: applyMods(lab.spec, lab.base.patch, lab.mods, lab.knob),
  beater: applyWheel(lab.base.beater, lab.wheel, lab.wheelKnob),
  choke: lab.base.choke,
  routes: lfoRoutes(lab.mods),
});
export const playContext = (): PlayContext => ({
  spec: lab.spec, base: effectiveBase(), kit: lab.kit, kitOn: lab.kitOn, aphex: lab.aphex, pitchScale: lab.pitchScale,
});
/** What a note plays (kit slot or transposed / varied patch), with optional step locks. */
export const noteSound = (note: number, locks?: Locks, ghosted = false, morph?: Morph): Sound => {
  const c = playContext();
  // a morph glides between two resolved notes (Aphex variations); outside Aphex mode, or between kit slots, it plays the note
  const s = morph && lab.aphex.on && !(lab.kitOn && (lab.kit[note] || lab.kit[morph.to]))
    ? applyLocks(lab.spec, morphSound(lab.spec, resolveNote(c, note), resolveNote(c, morph.to), morph.f), locks)
    : resolveNote(c, note, locks);
  return ghosted ? ghost(lab.spec, s, note) : s;
};

/** The Sound the sound panels edit. */
export function editing(): Sound {
  const e = lab.edit;
  if (e.kind === 'slot') return lab.kit[e.note]?.sound ?? lab.base;
  if (e.kind === 'lock') return e.view;
  return lab.base;
}
/** True when panels must not change structure (method, shape kind): only lockable values may change. */
export const lockEditing = () => lab.edit.kind === 'lock';

/** What a step's locks are relative to (see `resolveNote`: a kit slot is played as stored, anything else is the patch). */
export const lockReference = (note: number): Sound => (lab.kitOn && lab.kit[note] ? lab.kit[note].sound : lab.base);

export function setEdit(e: Edit | { kind: 'lockstep'; pattern: number; step: number }) {
  syncLocks(); // keep what was edited in the context being left
  if (e.kind === 'lockstep') {
    const st = lab.seq.patterns[e.pattern].steps[e.step];
    // The sound the step's locks are relative to: the kit slot of its key, else the patch. The view is a
    // copy of it with the locks on; later changes to the base (e.g. adopting a note) do not turn into locks.
    const ref = cloneSound(lockReference(st.note));
    lab.edit = { kind: 'lock', pattern: e.pattern, step: e.step, ref, view: cloneSound(applyLocks(lab.spec, ref, st.locks)) };
  } else lab.edit = e;
  lab.sel = Math.min(lab.sel, editing().patch.length - 1);
  changed();
}

/** What the preview shows: the sound being edited, as it plays. */
export function previewSound(): Sound {
  const e = lab.edit;
  if (e.kind === 'slot') return editing();
  if (e.kind === 'lock') {
    syncLocks();
    const st = lab.seq.patterns[e.pattern].steps[e.step];
    const nt = stepNote(lab.seq, e.pattern, Math.max(0, chainOf(lab.seq).indexOf(e.pattern)), e.step);
    return noteSound(nt.note, st.locks, st.ghost, nt.morph);
  }
  return lab.aphex.on ? noteSound(lab.chord[0]) : effectiveBase();
}

// ---- change hub ----------------------------------------------------------------------------------
const listeners: (() => void)[] = [];
export const onChange = (f: () => void) => { listeners.push(f); };
/** Record the lock view's differences from the base on its step (no-op outside lock mode). Called by
 *  `changed()` and `setEdit()`, and by every reader of step locks (transport, exports, save, the lock
 *  buttons), so a lock edit is never lost even if a code path forgets to call `changed()`. */
export function syncLocks() {
  const e = lab.edit;
  if (e.kind !== 'lock') return;
  const st = lab.seq.patterns[e.pattern].steps[e.step];
  const locks = diffLocks(lab.spec, e.ref, e.view);
  st.locks = Object.keys(locks).length ? locks : undefined;
}
/** Call after any change to `lab`: records p-locks, then notifies listeners (audio, preview, panels). */
export function changed() {
  syncLocks();
  for (const f of listeners) f();
}
