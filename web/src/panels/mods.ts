// Mod panel (big knob + random table over the base patch) and beater wheel (second knob + table).
import { CURVES, Curve, randomMods, randomWheel, validMods, validWheel } from '../mods';
import { changed, lab } from '../state';
import { $, attachDrag, cell, clamp, downloadJson, linDrag, makeKnob, num, pickJson } from '../ui';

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

export function renderMods() {
  const t = $<HTMLTableElement>('modtable');
  t.innerHTML = '<tr><th>el</th><th>target</th><th>depth</th><th>curve</th><th></th></tr>';
  lab.mods.forEach((m, i) => {
    const tr = t.insertRow();
    tr.insertCell().textContent = String(m.el); tr.cells[0].className = 'name';
    tr.insertCell().textContent = `${lab.base.patch[m.el]?.method ?? '?'}.${m.target}`; tr.cells[1].className = 'name';
    cell(tr.insertCell(), depthInput(() => m.depth, v => (m.depth = v)));
    cell(tr.insertCell(), curveSelect(m.curve, c => (m.curve = c)));
    const x = document.createElement('button'); x.textContent = '×';
    x.onclick = () => { lab.mods.splice(i, 1); renderMods(); changed(); };
    cell(tr.insertCell(), x);
  });
  $('mseed').textContent = lab.mods.length ? `seed ${lab.modSeed} · ${lab.mods.length} entries` : 'table empty: press Randomize';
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
    lab.mods = randomMods(lab.spec, lab.base.patch, +$<HTMLInputElement>('nmod').value, +$<HTMLInputElement>('dmod').value, lab.modSeed);
    renderMods(); changed();
  };
  $('mzero').onclick = () => knob.set(0);
  $('msave').onclick = () => downloadJson({ version: 1, seed: lab.modSeed, mods: lab.mods }, 'modtable.json');
  $('mload').onclick = () => pickJson(j => { lab.mods = validMods(j.mods, lab.base.patch.length); lab.modSeed = j.seed ?? 0; renderMods(); changed(); });
  attachDrag($<HTMLInputElement>('nmod'), (v0, dy) => clamp(Math.round(v0 + dy / 8), 1, 60));
  attachDrag($<HTMLInputElement>('dmod'), linDrag(0.05, 1, 2));

  $('brnd').onclick = () => {
    lab.wheel = randomWheel(+$<HTMLInputElement>('bnk').value, +$<HTMLInputElement>('bdepth').value, (Math.random() * 1e9) | 0);
    renderWheel(); changed();
  };
  $('bzero').onclick = () => wheel.set(0);
  $('bsave').onclick = () => downloadJson({ version: 1, type: 'beater-wheel', ...lab.wheel }, 'beater-wheel.json');
  $('bload').onclick = () => pickJson(j => { lab.wheel = validWheel(j); renderWheel(); changed(); });
  return { knob, wheel };
}
