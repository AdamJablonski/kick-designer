// The plugin's host parameters, seen from the page: every control the DAW can automate or map, how to read
// it from `lab` and how to write it back. The ids are those of crates/kd-host/src/expose.rs
// (spec/host_params.txt keeps the two in step).
//
// Page -> host: after a change, the controls whose value differs from what the host was last told.
// Host -> page: moved values are written into `lab`; the native side already plays all of them except the
// note controls (`editor: true`), which need a fresh bake from here.
import { Fx, OPS, QUIRKS, REVERBS, SOURCES } from './engine';
import { connected, send } from './hostbridge';
import { PATTERN_NAMES, STEPS, Step } from './seq';
import { Lab, syncLocks } from './state';

interface Control { get(l: Lab): number; set(l: Lab, v: number): void; editor?: boolean }

/** Held by the plugin's parameters, not by the saved patch: the sequencer switch, and which pattern plays
 *  (0 = the chain, 1-4 = only that one). */
export const hostSeq = { on: true, pattern: 0 };

const at = <T>(list: readonly T[], v: number) => list[Math.max(0, Math.min(list.length - 1, Math.round(v)))];
const num = (get: (l: Lab) => number, set: (l: Lab, v: number) => void): Control => ({ get, set });
const note = (get: (l: Lab) => number, set: (l: Lab, v: number) => void): Control => ({ get, set, editor: true });

function controls(): [string, Control][] {
  const out: [string, Control][] = [];
  ['', 'a_', 'b_'].forEach((prefix, rack) => {
    const fx = (l: Lab): Fx => (rack ? l.bus.racks[rack - 1] : l.bus);
    const add = (id: string, get: (f: Fx) => number, set: (f: Fx, v: number) => void) =>
      out.push([prefix + id, num(l => get(fx(l)), (l, v) => set(fx(l), v))]);
    add('rv_kind', f => Math.max(0, (REVERBS as readonly string[]).indexOf(f.reverb.kind)), (f, v) => (f.reverb.kind = at(REVERBS, v)));
    add('rv_time', f => f.reverb.time, (f, v) => (f.reverb.time = v));
    add('rv_mix', f => f.reverb.mix, (f, v) => (f.reverb.mix = v));
    add('rv_damp', f => f.reverb.damp, (f, v) => (f.reverb.damp = v));
    for (const [id, key] of [['amount', 'amount'], ['size', 'size_ms'], ['density', 'density'], ['spray', 'spray_ms'], ['jitter', 'jitter_ct'], ['reverse', 'reverse'], ['octave', 'octave']] as const)
      add(`gr_${id}`, f => f.granular[key], (f, v) => (f.granular[key] = v));
    add('gr_freeze', f => (f.granular.freeze ? 1 : 0), (f, v) => (f.granular.freeze = v >= 0.5));
    for (const k of ['amount', 'note', 'ring'] as const) add(`tn_${k}`, f => f.tune[k], (f, v) => (f.tune[k] = v));
    add('q_kind', f => Math.max(0, QUIRKS.indexOf(f.math.quirk.kind)), (f, v) => (f.math.quirk.kind = at(QUIRKS, v)));
    for (const k of ['amount', 'speed', 'mix'] as const) add(`q_${k}`, f => f.math.quirk[k], (f, v) => (f.math.quirk[k] = v));
    for (let s = 0; s < 4; s++) {
      add(`m${s + 1}_op`, f => Math.max(0, OPS.indexOf(f.math.stages[s].op)), (f, v) => (f.math.stages[s].op = at(OPS, v)));
      add(`m${s + 1}_src`, f => Math.max(0, SOURCES.indexOf(f.math.stages[s].src)), (f, v) => (f.math.stages[s].src = at(SOURCES, v)));
      add(`m${s + 1}_k`, f => f.math.stages[s].k, (f, v) => (f.math.stages[s].k = Math.round(v)));
      add(`m${s + 1}_amount`, f => f.math.stages[s].amount, (f, v) => (f.math.stages[s].amount = v));
    }
  });
  out.push(
    ['master', num(l => l.master, (l, v) => (l.master = v))],
    ['duck', num(l => l.bus.duck, (l, v) => (l.bus.duck = v))],
    ['steal', num(l => (l.bus.steal === 'quietest' ? 1 : 0), (l, v) => (l.bus.steal = v >= 0.5 ? 'quietest' : 'oldest'))],
    ['seq_on', num(() => (hostSeq.on ? 1 : 0), (_, v) => (hostSeq.on = v >= 0.5))],
    ['seq_pattern', num(() => hostSeq.pattern, (_, v) => (hostSeq.pattern = Math.round(v)))],
    ['swing', num(l => l.seq.swing, (l, v) => (l.seq.swing = v))],
    ['knob', note(l => l.knob, (l, v) => (l.knob = v))],
    ['wheel', note(l => l.wheelKnob, (l, v) => (l.wheelKnob = v))],
    ['aphex', note(l => (l.aphex.on ? 1 : 0), (l, v) => (l.aphex.on = v >= 0.5))],
    ['aphex_depth', note(l => l.aphex.depth, (l, v) => (l.aphex.depth = v))],
    ['aphex_beaters', note(l => (l.aphex.beaters ? 1 : 0), (l, v) => (l.aphex.beaters = v >= 0.5))],
    ['pitch', note(l => l.pitchScale * 100, (l, v) => (l.pitchScale = v / 100))],
    ['kit_on', note(l => (l.kitOn ? 1 : 0), (l, v) => (l.kitOn = v >= 0.5))],
  );
  [...PATTERN_NAMES].forEach((letter, p) => {
    for (let i = 0; i < STEPS; i++) {
      const step = (l: Lab): Step => l.seq.patterns[p].steps[i];
      const add = (id: string, get: (s: Step) => number, set: (s: Step, v: number) => void) =>
        out.push([`s${letter}${i + 1}_${id}`, num(l => get(step(l)), (l, v) => set(step(l), v))]);
      add('on', s => (s.on ? 1 : 0), (s, v) => (s.on = v >= 0.5));
      // a new note from the DAW replaces a chord or a morph, as typing one does
      add('note', s => s.note, (s, v) => { s.note = Math.round(v); s.chord = undefined; s.morph = undefined; });
      add('vel', s => s.vel, (s, v) => (s.vel = v));
      add('prob', s => s.prob, (s, v) => (s.prob = v));
      add('rat', s => s.ratchet, (s, v) => (s.ratchet = Math.round(v)));
      add('nudge', s => s.nudge, (s, v) => (s.nudge = v));
    }
  });
  return out;
}

const table = new Map(controls());
/** What the host was last told, or told us. */
const told = new Map<string, number>();
/** Nothing is sent until the host has said what its parameters hold (after `hello`). */
let ready = false;

const differs = (a: number | undefined, b: number) => a === undefined || Math.abs(a - b) > 1e-6 * Math.max(1, Math.abs(b));

/** Tell the host about every control that moved since the last time. */
export function syncParams(lab: Lab) {
  if (!ready || !connected()) return;
  syncLocks();
  const values: Record<string, number> = {};
  let any = false;
  for (const [id, c] of table) {
    const v = c.get(lab);
    if (differs(told.get(id), v)) { told.set(id, v); values[id] = v; any = true; }
  }
  if (any) send({ type: 'params', values });
}

/** Write the host's values into `lab`. `editor` = a note control moved, so the sounds need a new bake.
 *  On the first message `restored` says whether `lab` holds the project's saved session: if so the host
 *  is then told what it does not know yet; if not, the page's starting values are not pushed over it. */
export function applyParams(lab: Lab, values: Record<string, number>, restored: boolean) {
  if (!ready && !restored) for (const [id, c] of table) told.set(id, c.get(lab));
  let moved = false, editor = false;
  for (const [id, raw] of Object.entries(values)) {
    const c = table.get(id);
    if (!c || !Number.isFinite(raw)) continue;
    const v = +raw.toPrecision(6); // the host keeps 32-bit floats
    if (differs(c.get(lab), v)) {
      c.set(lab, v);
      moved = true;
      editor ||= !!c.editor;
    }
    told.set(id, c.get(lab));
  }
  ready = true;
  return { moved, editor };
}
