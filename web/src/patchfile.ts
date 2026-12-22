// The lab's saved file (format v2). The top level (master, beater, reverb, voice, patch) is the part
// crates/kd-host reads (PatchFile); the rest is lab state. Version 1 files (no voice / kit / patterns) load too.
// No DOM: callers refresh the panels after `applyPatchFile`.
import { Sound, defaultBeater, defaultReverb, grainFrom, mathFrom, racksFrom, tuneFrom } from './engine';
import { kitFromJson, kitToJson } from './kit';
import { modTableFromJson, wheelFromJson } from './mods';
import { normaliseSeq } from './seq';
import { Lab, syncLocks } from './state';
import { clamp } from './util';

export function toPatchFile(lab: Lab) {
  syncLocks();
  return {
    version: 2, name: lab.name, master: lab.master,
    beater: lab.base.beater, reverb: lab.bus.reverb, granular: { ...lab.bus.granular, freeze: undefined }, tune: lab.bus.tune, math: lab.bus.math,
    racks: lab.bus.racks.map(r => ({ ...r, granular: { ...r.granular, freeze: undefined } })),
    voice: { choke: lab.base.choke, steal: lab.bus.steal, duck: lab.bus.duck },
    patch: lab.base.patch,
    aphex: lab.aphex, pitch_scale: lab.pitchScale, seq: lab.seq,
    kit: kitToJson(lab.kit), kit_on: lab.kitOn,
    mods: { seed: lab.modSeed, knob: lab.knob, entries: lab.mods }, wheel: { ...lab.wheel, knob: lab.wheelKnob },
    midimap: lab.midiMap,
  };
}

/** Load a parsed file into `lab`; false (and `lab` untouched) if it is not a patch file. */
export function applyPatchFile(lab: Lab, j: any): boolean {
  if (!j || !Array.isArray(j.patch)) return false;
  const patch = (j.patch as Sound['patch']).map(e => ({ ...e, attack_ms: e.attack_ms ?? 0 }));
  lab.base = { patch, beater: { ...defaultBeater(), ...(j.beater ?? {}) }, choke: +j.voice?.choke || 0 };
  lab.bus = { reverb: { ...defaultReverb(), ...(j.reverb ?? {}) }, granular: grainFrom(j.granular), tune: tuneFrom(j.tune), math: mathFrom(j.math), racks: racksFrom(j.racks), steal: j.voice?.steal === 'quietest' ? 'quietest' : 'oldest', duck: clamp(+j.voice?.duck || 0, 0, 1) };
  if (Number.isFinite(j.master)) lab.master = j.master;
  if (typeof j.name === 'string') lab.name = j.name;
  if (j.aphex) Object.assign(lab.aphex, j.aphex);
  if (Number.isFinite(j.pitch_scale)) lab.pitchScale = j.pitch_scale > 4 ? j.pitch_scale / 100 : j.pitch_scale; // v1 stored percent
  lab.seq = normaliseSeq(j.seq) ?? lab.seq;
  if (j.kit) lab.kit = kitFromJson(j.kit);
  if (typeof j.kit_on === 'boolean') lab.kitOn = j.kit_on;
  const t = j.mods ? modTableFromJson(j, patch.length) : null;
  if (t) { lab.mods = t.mods; lab.modSeed = t.seed; lab.knob = t.knob ?? 0; }
  if (j.wheel) { const w = wheelFromJson(j); lab.wheel = w.wheel; lab.wheelKnob = w.knob ?? 0; }
  if (j.midimap && typeof j.midimap === 'object') lab.midiMap = Object.fromEntries(Object.entries(j.midimap as Record<string, unknown>).filter(([, v]) => Number.isInteger(v) && (v as number) >= 0 && (v as number) <= 127)) as Record<string, number>;
  return true;
}
