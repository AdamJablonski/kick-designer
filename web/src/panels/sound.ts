// Sound panels: element table, parameter table, beater row and choke. They edit `editing()`, which is the
// base patch, a kit slot or a step's lock view; in lock mode structural fields (method, shape kind) are locked.
import { BEATERS, ELEMENTS, SHAPES, defaults } from '../engine';
import { fromUnit, toUnit } from '../notes';
import { changed, editing, lab, lockEditing } from '../state';
import { $, attachDrag, cell, clamp, linDrag, num } from '../ui';

export function renderElements() {
  const s = editing(), methodNames = Object.keys(lab.spec.methods), locked = lockEditing();
  const t = $<HTMLTableElement>('elements');
  t.innerHTML = '<tr><th>#</th><th>on</th><th>method</th><th>gain</th><th>delay ms</th><th>dur ms</th><th>attack ms</th><th>shape</th><th>amt</th><th>pan</th></tr>';
  s.patch.slice(0, ELEMENTS).forEach((e, i) => {
    const tr = t.insertRow(); tr.className = i === lab.sel ? 'sel' : '';
    tr.insertCell().textContent = String(i);
    tr.cells[0].className = 'name'; tr.cells[0].onclick = () => { lab.sel = i; renderSoundPanels(); };
    const on = document.createElement('input'); on.type = 'checkbox'; on.checked = e.enabled;
    on.onchange = () => { e.enabled = on.checked; changed(); };
    cell(tr.insertCell(), on);
    const m = document.createElement('select'); m.disabled = locked;
    methodNames.forEach(n => m.add(new Option(n, n, false, n === e.method)));
    m.onchange = () => { e.method = m.value; e.params = defaults(lab.spec, m.value); lab.sel = i; renderSoundPanels(); changed(); };
    cell(tr.insertCell(), m);
    for (const k of ['gain', 'delay_ms', 'dur_ms', 'attack_ms'] as const) {
      const inp = document.createElement('input'); inp.value = String(e[k] ?? 0);
      inp.onfocus = () => { lab.sel = i; renderParams(); };
      inp.onchange = () => { e[k] = clamp(num(inp.value, e[k] ?? 0), 0, k === 'attack_ms' ? 5 : Infinity); inp.value = String(e[k]); changed(); };
      attachDrag(inp, (v0, dy, fine) => {
        const f = fine ? 0.2 : 1;
        if (k === 'attack_ms') return +clamp(v0 + dy * 0.02 * f, 0, 5).toFixed(2);
        if (k === 'delay_ms') return +Math.max(0, v0 + dy * 0.5 * f).toFixed(2);
        return +Math.max(k === 'gain' ? 0 : 1, v0 * Math.pow(2, (dy * f) / 120)).toPrecision(4);
      });
      cell(tr.insertCell(), inp);
    }
    const sk = document.createElement('select'); sk.disabled = locked;
    SHAPES.forEach(n => sk.add(new Option(n, n, false, n === (e.shape?.kind ?? 'off'))));
    sk.onchange = () => { e.shape = { kind: sk.value, amount: e.shape?.amount ?? 0.3 }; renderElements(); changed(); };
    cell(tr.insertCell(), sk);
    for (const [key, lo, hi] of [['amt', 0, 1], ['pan', -1, 1]] as const) {
      const inp = document.createElement('input');
      const get = () => key === 'amt' ? e.shape?.amount ?? 0 : e.pan ?? 0;
      inp.value = String(get());
      inp.onchange = () => {
        const v = clamp(num(inp.value, get()), lo, hi);
        if (key === 'amt') e.shape = { kind: e.shape?.kind ?? 'off', amount: v }; else e.pan = v;
        inp.value = String(get()); changed();
      };
      attachDrag(inp, linDrag(lo, hi, 2));
      cell(tr.insertCell(), inp);
    }
  });
}

export function renderParams() {
  const s = editing();
  lab.sel = Math.min(lab.sel, s.patch.length - 1);
  const e = s.patch[lab.sel], ps = lab.spec.methods[e.method];
  $('ptitle').textContent = `Parameters · element ${lab.sel} · ${e.method}`;
  const t = $<HTMLTableElement>('params');
  t.innerHTML = '<tr><th>name</th><th>value</th><th>lo</th><th>hi</th><th>scale</th><th></th></tr>';
  ps.forEach((p, k) => {
    const tr = t.insertRow();
    tr.insertCell().textContent = p.name + (p.pitch ? ' ♪' : ''); tr.cells[0].className = 'name';
    if (p.pitch) tr.cells[0].title = 'follows the played note';
    const inp = document.createElement('input'); inp.value = String(+e.params[k].toPrecision(5));
    const bar = tr.insertCell(); bar.className = 'bar';
    const fill = document.createElement('i'); bar.appendChild(fill);
    const upd = () => (fill.style.width = `${100 * toUnit(p, e.params[k])}%`);
    upd();
    const show = () => { inp.value = String(+e.params[k].toPrecision(5)); upd(); };
    inp.onchange = () => { e.params[k] = num(inp.value, e.params[k]); show(); changed(); };
    inp.onkeydown = ev => {
      if (ev.key !== 'ArrowUp' && ev.key !== 'ArrowDown') return;
      ev.preventDefault();
      e.params[k] = fromUnit(p, toUnit(p, e.params[k]) + (ev.key === 'ArrowUp' ? 1 : -1) * (ev.shiftKey ? 0.1 : 0.02));
      show(); changed();
    };
    attachDrag(inp, (v0, dy, fine) => +fromUnit(p, toUnit(p, v0) + dy / (fine ? 1000 : 200)).toPrecision(5));
    tr.insertBefore(cell(document.createElement('td'), inp), bar);
    for (const v of [p.lo, p.hi, p.scale]) { const c = tr.insertCell(); c.className = 'name'; c.textContent = String(v); }
    tr.appendChild(bar); // keep bar last
  });
}

// ---- beater row + choke -----------------------------------------------------------------------
const bSel = () => $<HTMLSelectElement>('beater');
const fields = { hardness: 'bhard', layer: 'blayer', tone: 'btone' } as const;
export function showBeater() {
  const s = editing();
  bSel().value = s.beater.kind;
  bSel().disabled = lockEditing();
  for (const [k, id] of Object.entries(fields)) $<HTMLInputElement>(id).value = String((s.beater as any)[k]);
  $<HTMLInputElement>('choke').value = String(s.choke ?? 0);
}
export function bindBeater() {
  BEATERS.forEach(n => bSel().add(new Option(n, n)));
  bSel().onchange = () => { editing().beater.kind = bSel().value; changed(); };
  const limits = { hardness: [0, 1, 0.5], layer: [0, 4, 0.25], tone: [0, 1, 1] } as const;
  for (const [k, id] of Object.entries(fields) as [keyof typeof fields, string][]) {
    const inp = $<HTMLInputElement>(id), [lo, hi, d] = limits[k];
    inp.onchange = () => { editing().beater[k] = clamp(num(inp.value, d), lo, hi); showBeater(); changed(); };
    attachDrag(inp, linDrag(lo, hi));
  }
  const ch = $<HTMLInputElement>('choke');
  ch.onchange = () => { editing().choke = Math.round(clamp(num(ch.value, 0), 0, 8)); showBeater(); changed(); };
  attachDrag(ch, (v0, dy) => Math.round(clamp(v0 + dy / 15, 0, 8)));
}

export function renderSoundPanels() { renderElements(); renderParams(); showBeater(); }
