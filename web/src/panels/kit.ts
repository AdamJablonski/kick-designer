// Kit panel: the key -> sound table, storing notes / presets on keys, auto-kit from a preset group, and
// editing a slot (the sound panels then edit that slot).
import { assign, kitFromJson, kitToJson, resolveNote } from '../kit';
import { noteLabel, noteName } from '../notes';
import { Preset, changed, lab, playContext, setEdit } from '../state';
import { $, cell, downloadJson, pickJson, status } from '../ui';

export const presetSound = (p: Preset) => ({
  patch: p.patch.map(e => ({ ...e, params: [...e.params], attack_ms: e.attack_ms ?? 0 })),
  beater: { kind: 'none', hardness: 0.5, layer: 0.25, tone: 1, ...(p.beater ?? {}) },
  choke: p.choke ?? 0,
});

export function renderKit(play: (note: number) => void) {
  const t = $<HTMLTableElement>('kittable');
  t.innerHTML = '<tr><th>key</th><th>sound</th><th>choke</th><th></th><th></th><th></th></tr>';
  const notes = Object.keys(lab.kit).map(Number).sort((a, b) => a - b);
  for (const n of notes) {
    const slot = lab.kit[n], tr = t.insertRow();
    const editingThis = lab.edit.kind === 'slot' && lab.edit.note === n;
    if (editingThis) tr.className = 'sel';
    tr.insertCell().textContent = noteLabel([n]); tr.cells[0].className = 'name';
    tr.insertCell().textContent = slot.name; tr.cells[1].className = 'name';
    tr.insertCell().textContent = String(slot.sound.choke || '–');
    const pb = document.createElement('button'); pb.textContent = '▶'; pb.title = 'Play'; pb.onclick = () => play(n);
    cell(tr.insertCell(), pb);
    const eb = document.createElement('button'); eb.textContent = editingThis ? 'done' : 'edit';
    eb.onclick = () => setEdit(editingThis ? { kind: 'base' } : { kind: 'slot', note: n });
    cell(tr.insertCell(), eb);
    const xb = document.createElement('button'); xb.textContent = '×';
    xb.onclick = () => { delete lab.kit[n]; if (editingThis) setEdit({ kind: 'base' }); else changed(); };
    cell(tr.insertCell(), xb);
  }
  if (!notes.length) { const tr = t.insertRow(); const c = tr.insertCell(); c.colSpan = 6; c.className = 'name'; c.textContent = 'empty: keys play the patch'; }
  $<HTMLInputElement>('kiton').checked = lab.kitOn;
}

export function bindKit() {
  const kp = $<HTMLSelectElement>('kitpreset'), kg = $<HTMLSelectElement>('kitgroup');
  lab.presets.forEach((p, i) => kp.add(new Option(p.name, String(i))));
  [...new Set(lab.presets.map(p => p.group ?? 'Presets'))].forEach(g => kg.add(new Option(g, g)));
  $<HTMLInputElement>('kiton').onchange = e => { lab.kitOn = (e.target as HTMLInputElement).checked; changed(); };
  $('kitstore').onclick = () => {
    // what the note sounds like without its slot: patch, Aphex variation and pitch, frozen
    const n = lab.chord[0];
    const s = resolveNote({ ...playContext(), kitOn: false }, n);
    assign(lab.kit, n, `${lab.name}${lab.aphex.on ? ' (aphex)' : ''} @ ${noteName(n)}`, s);
    status(`stored on ${noteLabel([n])}`); changed();
  };
  $('kitpresetbtn').onclick = () => {
    const p = lab.presets[+kp.value]; if (!p) return;
    assign(lab.kit, lab.chord[0], p.name, presetSound(p));
    status(`${p.name} → ${noteLabel([lab.chord[0]])}`); changed();
  };
  $('kitauto').onclick = () => {
    const ps = lab.presets.filter(p => (p.group ?? 'Presets') === kg.value);
    lab.kit = {};
    ps.slice(0, 24).forEach((p, i) => assign(lab.kit, i, p.name, presetSound(p)));
    if (lab.edit.kind === 'slot') setEdit({ kind: 'base' }); else changed();
    status(`kit: ${Math.min(24, ps.length)} presets of "${kg.value}" on keys C upwards`);
  };
  $('kitclear').onclick = () => { lab.kit = {}; if (lab.edit.kind === 'slot') setEdit({ kind: 'base' }); else changed(); };
  $('kitsave').onclick = () => downloadJson({ version: 1, type: 'kit', kit: kitToJson(lab.kit) }, 'kit.json');
  $('kitload').onclick = () => pickJson(j => { lab.kit = kitFromJson(j.kit ?? j); changed(); });
}
