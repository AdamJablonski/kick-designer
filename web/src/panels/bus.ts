// Bus panel (granular and reverb FX, ducking, voice stealing) and the note panel (Aphex mode, pitch scaling).
// Both edit engine-wide / note-level settings in `lab`, never the sound being edited.
import { DEFAULT_TIMES, GRAIN_FIELDS, REVERBS } from '../engine';
import { fx, target } from './fxtarget';
import { showMath } from './math';
import { aphexVary, noteLabel } from '../notes';
import { changed, lab, setEdit } from '../state';
import { $, attachDrag, clamp, linDrag, num, status } from '../ui';

const rvSel = () => $<HTMLSelectElement>('rvkind');
/** Input ids of the granular settings, in the order of `GRAIN_FIELDS`. */
const GRAIN_IDS = ['gramt', 'grsize', 'grdens', 'grspray', 'grjit', 'grrev', 'groct'];
function showGrain() {
  const g = fx().granular;
  GRAIN_FIELDS.forEach(([k], i) => ($<HTMLInputElement>(GRAIN_IDS[i]).value = String(g[k])));
  const f = $('grfreeze');
  f.classList.toggle('go', g.freeze); f.setAttribute('aria-pressed', String(g.freeze));
}
export function setFreeze(on: boolean) {
  if (fx().granular.freeze === on) return;
  fx().granular.freeze = on; showGrain(); changed();
}
const NOTE_NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
const TUNE: [string, 'amount' | 'note' | 'ring', number, number, number][] = [['tnamt', 'amount', 0, 1, 2], ['tnnote', 'note', 24, 84, 0], ['tnring', 'ring', 0, 1, 2]];
function showTune() {
  const t = fx().tune;
  for (const [id, k] of TUNE) $<HTMLInputElement>(id).value = String(t[k]);
  $('tnname').textContent = `${NOTE_NAMES[Math.round(t.note) % 12]}${Math.floor(Math.round(t.note) / 12) - 1}`;
}
function bindTune() {
  for (const [id, k, lo, hi, digits] of TUNE) {
    const el = $<HTMLInputElement>(id);
    el.onchange = () => { fx().tune[k] = clamp(num(el.value, fx().tune[k]), lo, hi); showTune(); changed(); };
    attachDrag(el, linDrag(lo, hi, digits));
  }
}
function bindGrain() {
  GRAIN_FIELDS.forEach(([k, lo, hi], i) => {
    const el = $<HTMLInputElement>(GRAIN_IDS[i]), whole = hi > 1;
    el.onchange = () => { fx().granular[k] = clamp(num(el.value, fx().granular[k]), lo, hi); showGrain(); changed(); };
    attachDrag(el, linDrag(lo, hi, whole ? 0 : 2));
  });
  $('grfreeze').onclick = () => setFreeze(!fx().granular.freeze);
}
/** Run `f` with the panel on the whole sound's effects: MIDI controllers always move those. */
export function onWhole(f: () => void) {
  const n = target.n;
  if (n) { target.n = 0; showBus(); }
  f();
  if (n) { target.n = n; showBus(); }
}
/** A rack with no element sent to it is silent: say so, or its reverb seems broken. */
export function showRackHint() {
  const n = target.n, key = n === 1 ? 'a' : 'b', name = key.toUpperCase();
  const used = [lab.base, ...Object.values(lab.kit).map(k => k.sound)].some(s => s.patch.some(e => e.enabled && e.fx === key));
  $('rackhint').textContent = n && !used ? `No element uses rack ${name} yet: pick ${name} in the fx column of the element table.` : '';
}
export function showBus() {
  showRackHint();
  $<HTMLSelectElement>('fxtarget').value = String(target.n);
  $<HTMLInputElement>('duck').disabled = target.n > 0;
  showGrain();
  showTune();
  showMath();
  const r = fx().reverb;
  rvSel().value = r.kind;
  $<HTMLInputElement>('rvtime').value = String(r.time);
  $<HTMLInputElement>('rvmix').value = String(r.mix);
  $<HTMLInputElement>('rvdamp').value = String(r.damp);
  $('rvdb').textContent = r.mix > 0 ? `${(20 * Math.log10(r.mix)).toFixed(1)} dB` : '−∞ dB';
  $<HTMLInputElement>('duck').value = String(lab.bus.duck);
  $<HTMLSelectElement>('steal').value = lab.bus.steal;
}

export function bindBus() {
  $<HTMLSelectElement>('fxtarget').onchange = e => { target.n = +(e.target as HTMLSelectElement).value; showBus(); };
  bindGrain();
  bindTune();
  REVERBS.forEach(n => rvSel().add(new Option(n, n)));
  const time = $<HTMLInputElement>('rvtime'), mix = $<HTMLInputElement>('rvmix'), damp = $<HTMLInputElement>('rvdamp');
  // turning mix or time up while the type is off picks one, so the knob is never dead
  const read = (typeChanged = false, turned?: HTMLInputElement) => {
    let kind = rvSel().value;
    if (kind === 'off' && (turned === time || (turned === mix && num(mix.value, 0) > 0))) {
      kind = target.n ? 'room' : 'hall';
      rvSel().value = kind;
    }
    if (typeChanged && kind !== 'off' && num(mix.value, 0) <= 0) mix.value = target.n ? '0.25' : '0.15';
    fx().reverb = {
      kind,
      time: typeChanged && DEFAULT_TIMES[kind] ? DEFAULT_TIMES[kind] : clamp(num(time.value, 4), 0.1, 12),
      mix: clamp(num(mix.value, 0.04), 0, 1),
      damp: clamp(num(damp.value, 0.4), 0, 0.98),
    };
    showBus(); changed();
  };
  rvSel().onchange = () => read(true);
  for (const el of [time, mix, damp]) el.onchange = () => read(false, el);
  attachDrag(time, (v0, dy, fine) => +clamp(v0 * Math.pow(2, (dy * (fine ? 0.2 : 1)) / 100), 0.1, 12).toFixed(2));
  // logarithmic: 60 px = x2 (6 dB); from 0 it starts at -60 dB, and dragging below -60 dB turns it off
  attachDrag(mix, (v0, dy, fine) => {
    const v = (v0 > 0 ? v0 : 0.001) * Math.pow(2, dy / (fine ? 300 : 60));
    return v < 0.001 ? 0 : +clamp(v, 0.001, 1).toPrecision(3);
  });
  attachDrag(damp, linDrag(0, 0.98));
  const duck = $<HTMLInputElement>('duck');
  duck.onchange = () => { lab.bus.duck = clamp(num(duck.value, 0), 0, 1); showBus(); changed(); };
  attachDrag(duck, linDrag(0, 1, 2));
  $<HTMLSelectElement>('steal').onchange = e => { lab.bus.steal = (e.target as HTMLSelectElement).value === 'quietest' ? 'quietest' : 'oldest'; changed(); };
}

// ---- Aphex mode + pitch scaling ------------------------------------------------------------
export function showNotes() {
  const a = lab.aphex;
  $<HTMLInputElement>('aphex').checked = a.on;
  $<HTMLInputElement>('apdepth').value = String(a.depth);
  $<HTMLInputElement>('apbeat').checked = a.beaters;
  $('apseed').textContent = `seed ${a.seed}`;
  $<HTMLInputElement>('pscale').value = String(Math.round(lab.pitchScale * 100));
}
export function bindNotes() {
  const a = () => lab.aphex;
  $<HTMLInputElement>('aphex').onchange = e => { a().on = (e.target as HTMLInputElement).checked; changed(); };
  $<HTMLInputElement>('apbeat').onchange = e => { a().beaters = (e.target as HTMLInputElement).checked; changed(); };
  const depth = $<HTMLInputElement>('apdepth');
  depth.onchange = () => { a().depth = clamp(num(depth.value, 0.35), 0, 1); showNotes(); changed(); };
  attachDrag(depth, linDrag(0, 1));
  $('apreroll').onclick = () => { a().seed = ((Math.random() * 1e9) | 0) + 1; showNotes(); changed(); };
  $('apadopt').onclick = () => {
    // the last played note's variation becomes the base sound (pitch stays as edited)
    lab.base = aphexVary(lab.spec, lab.base, lab.chord[0], a());
    a().on = false; showNotes(); setEdit({ kind: 'base' });
    status(`adopted the variation of ${noteLabel([lab.chord[0]])}; Aphex mode off`);
  };
  const ps = $<HTMLInputElement>('pscale');
  ps.onchange = () => { lab.pitchScale = clamp(num(ps.value, 100), -400, 400) / 100; showNotes(); changed(); };
  attachDrag(ps, (v0, dy, fine) => Math.round(clamp(v0 + dy / (fine ? 5 : 1), -400, 400)));
}
