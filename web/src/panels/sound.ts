// Sound panels: element table, parameter table, beater row and choke. They edit `editing()`, which is the
// base patch, a kit slot or a step's lock view; in lock mode structural fields (method, shape kind) are locked.
import { BEATERS, ELEMENTS, LFO_MULT, SHAPES, Element, defaults, isLfo, lfoHz } from '../engine';
import { FIELDS } from '../fields';
import { fromUnit, toUnit } from '../notes';
import { changed, editing, lab, lockEditing } from '../state';
import { $, attachDrag, cell, clamp, linDrag, num } from '../ui';

export function renderElements() {
  const s = editing(), methodNames = Object.keys(lab.spec.methods), locked = lockEditing();
  const t = $<HTMLTableElement>('elements');
  const cols = ['#', ...FIELDS.flatMap(f => f.key === 'enabled' ? [f.label, 'method'] : f.key === 'shape.amount' ? ['shape', f.label] : [f.label]), 'LFO', '× speed', 'fx'];
  t.innerHTML = `<tr>${cols.map(c => `<th>${c}</th>`).join('')}</tr>`;
  s.patch.slice(0, ELEMENTS).forEach((e, i) => {
    const tr = t.insertRow(); tr.className = i === lab.sel ? 'sel' : '';
    tr.insertCell().textContent = String(i);
    tr.cells[0].className = 'name'; tr.cells[0].onclick = () => { lab.sel = i; renderSoundPanels(); };
    for (const f of FIELDS) {
      if (f.key === 'shape.amount') { // structural select first
        const sk = document.createElement('select'); sk.disabled = locked;
        SHAPES.forEach(n => sk.add(new Option(n, n, false, n === (e.shape?.kind ?? 'off'))));
        sk.onchange = () => { e.shape = { kind: sk.value, amount: e.shape?.amount ?? 0.3 }; renderElements(); changed(); };
        cell(tr.insertCell(), sk);
      }
      const inp = document.createElement('input');
      if (f.ui === 'check') {
        inp.type = 'checkbox'; inp.checked = f.get(e) !== 0;
        inp.onchange = () => { f.set(e, inp.checked ? 1 : 0); changed(); };
      } else {
        inp.value = String(f.get(e));
        inp.onfocus = () => { lab.sel = i; renderParams(); };
        inp.onchange = () => { f.set(e, clamp(num(inp.value, f.get(e)), f.lo, f.hi)); inp.value = String(f.get(e)); changed(); };
        if (f.drag) attachDrag(inp, f.drag);
      }
      cell(tr.insertCell(), inp);
      if (f.key === 'enabled') { // method select after the on/off box
        const m = document.createElement('select'); m.disabled = locked;
        methodNames.forEach(n => m.add(new Option(n, n, false, n === e.method)));
        m.onchange = () => { e.method = m.value; e.params = defaults(lab.spec, m.value); lab.sel = i; renderSoundPanels(); changed(); };
        cell(tr.insertCell(), m);
      }
    }
    lfoCells(tr, e, i, locked);
    const rack = document.createElement('select'); rack.disabled = locked || isLfo(e); // an LFO is not heard rack.className = 'fxsel';
    rack.title = 'Effect rack for this element (set it up under FX, "effects on")';
    ([['', '–'], ['a', 'A'], ['b', 'B']] as const).forEach(([v, n]) => rack.add(new Option(n, v, false, v === (e.fx ?? ''))));
    rack.onchange = () => { e.fx = (rack.value || undefined) as typeof e.fx; changed(); };
    cell(tr.insertCell(), rack);
  });
}

/** Set when an element becomes an LFO (the mod panel adds a row for it). */
let onLfo: (i: number) => void = () => {};
export const bindLfo = (f: (i: number) => void) => { onLfo = f; };

/** The LFO switch and speed multiplier: oscillator elements only, patch only (not lockable). */
function lfoCells(tr: HTMLTableRowElement, e: Element, i: number, locked: boolean) {
  const on = tr.insertCell(), speed = tr.insertCell();
  if (e.method !== 'osc') return;
  const box = document.createElement('input'); box.type = 'checkbox'; box.checked = !!e.lfo; box.disabled = locked;
  box.title = 'Silent: drives mod table rows while the sound plays';
  box.onchange = () => {
    e.lfo = box.checked;
    if (box.checked) { e.lfo_mult ??= LFO_MULT.def; onLfo(i); }
    renderElements(); changed();
  };
  cell(on, box);
  if (!isLfo(e)) return;
  const inp = document.createElement('input'); inp.value = String(e.lfo_mult ?? LFO_MULT.def); inp.disabled = locked;
  const show = () => (inp.title = `${+lfoHz(e).toPrecision(3)} Hz = f_end × ${e.lfo_mult}`);
  show();
  inp.onchange = () => { e.lfo_mult = clamp(num(inp.value, e.lfo_mult ?? LFO_MULT.def), LFO_MULT.lo, LFO_MULT.hi); inp.value = String(e.lfo_mult); show(); changed(); };
  attachDrag(inp, (v0, dy, fine) => +clamp(v0 * Math.pow(2, (dy * (fine ? 0.2 : 1)) / 40), LFO_MULT.lo, LFO_MULT.hi).toPrecision(3));
  cell(speed, inp);
}

/** What the `kind` number of a source stands for (the order of the tables in crates/kd-dsp). */
const KINDS: Record<string, string[]> = {
  cymbal: ['closed hat', 'half-open hat', 'open hat', 'ride', 'ride bell', 'crash', 'sizzle crash', 'flat ride', 'pedal hat'],
  shaker: ['large shaker', 'small shaker', 'small, high and fast', 'small, low and fast', 'cabasa', 'tambourine', 'orchestral tambourine', 'sleigh bells'],
};

export function renderParams() {
  const s = editing();
  lab.sel = Math.min(lab.sel, s.patch.length - 1);
  const e = s.patch[lab.sel], ps = lab.spec.methods[e.method];
  $('ptitle').textContent = `Parameters · element ${lab.sel} · ${e.method}${isLfo(e) ? ` · LFO ${+lfoHz(e).toPrecision(3)} Hz` : ''}`;
  const t = $<HTMLTableElement>('params');
  t.innerHTML = '<tr><th>name</th><th>value</th><th>lo</th><th>hi</th><th>scale</th><th></th></tr>';
  ps.forEach((p, k) => {
    const tr = t.insertRow();
    tr.insertCell().textContent = p.name + (p.pitch ? ' ♪' : ''); tr.cells[0].className = 'name';
    if (p.pitch) tr.cells[0].title = 'follows the played note';
    const names = p.name === 'kind' ? KINDS[e.method] : undefined;
    if (names) {
      const pick = document.createElement('select');
      names.forEach((n, i) => pick.add(new Option(n, String(i))));
      pick.value = String(Math.round(e.params[k]));
      pick.onchange = () => { e.params[k] = +pick.value; changed(); };
      (tr.appendChild(cell(document.createElement('td'), pick)) as HTMLTableCellElement).colSpan = 5;
      return;
    }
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
