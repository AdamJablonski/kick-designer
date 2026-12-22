// Mod panel (big knob + random table over the base patch) and beater wheel (second knob + table).
import { isLfo } from '../engine';
import { CURVES, Curve, ModEntry, modApplies, targetsOf, modTableFromJson, modTableToJson, randomMods, randomWheel, wheelFromJson } from '../mods';
import { changed, lab } from '../state';
import { $, attachDrag, cell, clamp, downloadJson, linDrag, makeKnob, num, pickJson, status } from '../ui';

let knobs: { knob: ReturnType<typeof makeKnob>; wheel: ReturnType<typeof makeKnob> } | null = null;
/** Turn both knobs to the positions in `lab` (after loading a file). */
export function showKnobs() { knobs?.knob.set(lab.knob); knobs?.wheel.set(lab.wheelKnob); }
/** Turn the mod knob (-1..1), as if by hand. */
export const setModKnob = (v: number) => knobs?.knob.set(v);
/** Turn the beater wheel knob (-1..1). */
export const setWheelKnob = (v: number) => knobs?.wheel.set(v);

function curveSelect(cur: Curve, set: (c: Curve) => void) {
  const c = document.createElement('select');
  CURVES.forEach(n => c.add(new Option(n, n, false, n === cur)));
  c.onchange = () => { set(c.value as Curve); changed(); };
  return c;
}
function depthInput(get: () => number, set: (v: number) => void) {
  const d = document.createElement('input'); d.value = String(get());
  d.onchange = () => { set(clamp(num(d.value, get()), -1, 1)); d.value = String(get()); changed(); };
  attachDrag(d, linDrag(-1, 1));
  return d;
}

function select(options: [string, string][], cur: string, set: (v: string) => void) {
  const c = document.createElement('select');
  options.forEach(([v, label]) => c.add(new Option(label, v, false, v === cur)));
  c.onchange = () => { set(c.value); renderMods(); changed(); };
  return c;
}

const lfos = () => lab.base.patch.flatMap((e, i) => (e.enabled && isLfo(e) ? [i] : []));
/** The first element a new row can move: a sounding one. */
const firstTarget = () => Math.max(0, lab.base.patch.findIndex(e => e.enabled && !isLfo(e)));
function newRow(src?: number): ModEntry {
  const el = firstTarget(), e = lab.base.patch[el];
  return { src, el, target: lab.spec.methods[e.method][0].name, depth: 0.3, curve: 'lin' };
}

/** An element was just switched to LFO: give it a row, so it is heard at once. */
export function lfoAdded(i: number) {
  if (!lab.mods.some(m => m.src === i)) lab.mods.push(newRow(i));
  renderMods();
}

export function renderMods() {
  const t = $<HTMLTableElement>('modtable');
  t.innerHTML = '<tr><th>el</th><th>target</th><th>depth</th><th>curve</th><th>source</th><th></th></tr>';
  lab.mods.forEach((m, i) => {
    const tr = t.insertRow(), e = lab.base.patch[m.el];
    // knob rows are drawn at random; an LFO row is set up by hand, so its element and target can be picked
    if (m.src === undefined) {
      tr.insertCell().textContent = String(m.el); tr.cells[0].className = 'name';
      tr.insertCell().textContent = `${e?.method ?? '?'}.${m.target}`; tr.cells[1].className = 'name';
    } else {
      const els = new Set([...lab.base.patch.flatMap((x, n) => (x.enabled ? [n] : [])), m.el]);
      cell(tr.insertCell(), select([...els].map(n => [String(n), String(n)]), String(m.el), v => (m.el = +v)));
      const targets = new Set([...(e ? targetsOf(lab.spec, e) : []), m.target]);
      cell(tr.insertCell(), select([...targets].map(n => [n, `${e?.method ?? '?'}.${n}`]), m.target, v => (m.target = v)));
    }
    cell(tr.insertCell(), depthInput(() => m.depth, v => (m.depth = v)));
    cell(tr.insertCell(), curveSelect(m.curve, c => (m.curve = c)));
    const sources = new Set([...lfos(), ...(m.src === undefined ? [] : [m.src])]);
    cell(tr.insertCell(), select([['', 'knob'], ...[...sources].map((n): [string, string] => [String(n), `LFO ${n}`])],
      m.src === undefined ? '' : String(m.src), v => (m.src = v === '' ? undefined : +v)));
    const x = document.createElement('button'); x.textContent = '×';
    x.onclick = () => { lab.mods.splice(i, 1); renderMods(); changed(); };
    cell(tr.insertCell(), x);
  });
  refreshModState();
}

/** Re-mark entries that do nothing with the current patch (e.g. after a method change) without
 *  rebuilding the table, so it is safe to call on every change. */
export function refreshModState() {
  const rows = document.querySelectorAll<HTMLTableRowElement>('#modtable tr');
  lab.mods.forEach((m, i) => {
    const tr = rows[i + 1]; if (!tr) return;
    const ok = modApplies(lab.spec, lab.base.patch, m), method = lab.base.patch[m.el]?.method ?? '?';
    tr.classList.toggle('stale', !ok);
    tr.title = ok ? '' : m.src !== undefined && !isLfo(lab.base.patch[m.src]) ? `element ${m.src} is not an LFO: this entry does nothing`
      : `this entry does nothing with element ${m.el} (${method}) as it is now`;
    const target = tr.cells[1].querySelector('select');
    if (target) for (const o of Array.from(target.options)) o.text = `${method}.${o.value}`;
    else tr.cells[1].textContent = `${method}.${m.target}`;
  });
  const idle = lab.mods.filter(m => !modApplies(lab.spec, lab.base.patch, m)).length;
  $('mseed').textContent = lab.mods.length
    ? `seed ${lab.modSeed} · ${lab.mods.length} entries${idle ? ` · ${idle} not in this patch (greyed)` : ''}` : 'table empty: press Randomize';
}

export function renderWheel() {
  const w = lab.wheel, t = $<HTMLTableElement>('bmodtable');
  t.innerHTML = '<tr><th>wheel</th><th>value</th><th>curve</th></tr>';
  if (w.kinds.length) {
    const tr = t.insertRow();
    tr.insertCell().textContent = 'beaters (left → right)'; tr.cells[0].className = 'name';
    const c = tr.insertCell(); c.colSpan = 2; c.className = 'name'; c.textContent = w.kinds.join(' → ');
  }
  w.entries.forEach(m => {
    const tr = t.insertRow();
    tr.insertCell().textContent = m.target; tr.cells[0].className = 'name';
    cell(tr.insertCell(), depthInput(() => m.depth, v => (m.depth = v)));
    cell(tr.insertCell(), curveSelect(m.curve, c => (m.curve = c)));
  });
  $('bseed').textContent = w.kinds.length ? `seed ${w.seed}` : 'press Randomize beater wheel';
}

export function bindMods() {
  const knob = makeKnob('knob', 'kneedle', 'kval', v => { lab.knob = v; changed(); });
  const wheel = makeKnob('bknob', 'bkneedle', 'bkval', v => { lab.wheelKnob = v; changed(); });
  $('rnd').onclick = () => {
    lab.modSeed = (Math.random() * 1e9) | 0;
    // the knob rows are redrawn; rows set up for LFOs stay
    lab.mods = [...lab.mods.filter(m => m.src !== undefined), ...randomMods(lab.spec, lab.base.patch, +$<HTMLInputElement>('nmod').value, +$<HTMLInputElement>('dmod').value, lab.modSeed)];
    renderMods(); changed();
  };
  $('madd').onclick = () => {
    const [src] = lfos();
    if (src === undefined) { status('switch an osc element to LFO first'); return; }
    lab.mods.push(newRow(src)); renderMods(); changed();
  };
  $('mzero').onclick = () => knob.set(0);
  $('msave').onclick = () => downloadJson(modTableToJson(lab.mods, lab.modSeed, lab.knob), 'modtable.json');
  $('mload').onclick = () => pickJson(j => {
    const t = modTableFromJson(j, lab.base.patch.length);
    if (!t) { status('no mod table in that file'); return; }
    lab.mods = t.mods; lab.modSeed = t.seed;
    renderMods();
    if (t.knob !== undefined) knob.set(t.knob); else changed();
    status(`mod table: ${t.mods.length} entries${t.dropped ? `, ${t.dropped} invalid dropped` : ''}${t.knob !== undefined ? `, knob ${t.knob.toFixed(2)}` : ''}`);
  });
  attachDrag($<HTMLInputElement>('nmod'), (v0, dy) => clamp(Math.round(v0 + dy / 8), 1, 60));
  attachDrag($<HTMLInputElement>('dmod'), linDrag(0.05, 1, 2));

  $('brnd').onclick = () => {
    lab.wheel = randomWheel(+$<HTMLInputElement>('bnk').value, +$<HTMLInputElement>('bdepth').value, (Math.random() * 1e9) | 0);
    renderWheel(); changed();
  };
  $('bzero').onclick = () => wheel.set(0);
  $('bsave').onclick = () => downloadJson({ version: 2, type: 'beater-wheel', ...lab.wheel, knob: lab.wheelKnob }, 'beater-wheel.json');
  $('bload').onclick = () => pickJson(j => {
    const w = wheelFromJson(j);
    lab.wheel = w.wheel; renderWheel();
    if (w.knob !== undefined) wheel.set(w.knob); else changed();
  });
  knobs = { knob, wheel };
}
