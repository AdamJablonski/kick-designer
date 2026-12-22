// MIDI controllers -> lab parameters. The same map works wherever MIDI reaches the page: in a browser from
// Web MIDI (main.ts connectMidi), in the plugin from the host (the plugin forwards every CC except the
// sustain pedal as a `midi` event). Targets act on the lab's own controls, so a controller move is exactly a
// hand move (undo-free, saved with the patch, re-baked for the plugin). Learn: press "learn" on a row, then
// move a controller.
import { lab } from './state';
import { onWhole, setFreeze } from './panels/bus';
import { setModKnob, setWheelKnob } from './panels/mods';
import { $, clamp } from './ui';

export interface Target { id: string; label: string; set(u: number): void }
/** An input's own range (min/max attributes) driven by u in 0..1; the page's change handler does the rest. */
const input = (id: string, lo?: number, hi?: number) => (u: number) => {
  const el = $<HTMLInputElement>(id), a = lo ?? +el.min, b = hi ?? +el.max, step = +el.step || 0;
  let v = a + (b - a) * u;
  if (step >= 1) v = Math.round(v);
  el.value = String(+v.toFixed(3)); el.dispatchEvent(new Event('change'));
};
/** An FX control of the whole sound, whichever rack the panel shows. */
const wholeFx = (id: string) => { const set = input(id); return (u: number) => onWhole(() => set(u)); };
export const TARGETS: Target[] = [
  { id: 'knob', label: 'mod knob', set: u => setModKnob(u * 2 - 1) },
  { id: 'wheel', label: 'beater wheel', set: u => setWheelKnob(u * 2 - 1) },
  { id: 'master', label: 'master', set: input('master') },
  { id: 'vel', label: 'velocity', set: input('vel') },
  { id: 'bpm', label: 'BPM', set: input('bpm') },
  { id: 'swing', label: 'swing', set: input('swing') },
  { id: 'rvtime', label: 'reverb time', set: wholeFx('rvtime') },
  { id: 'rvmix', label: 'reverb mix', set: wholeFx('rvmix') },
  { id: 'gramt', label: 'grains', set: wholeFx('gramt') },
  { id: 'grfreeze', label: 'grain freeze', set: u => onWhole(() => setFreeze(u >= 0.5)) },
  { id: 'tnamt', label: 'tune', set: wholeFx('tnamt') },
];
/** Defaults a controller keyboard usually has: mod wheel, then the next two knobs. */
export const DEFAULT_MAP: Record<string, number> = { knob: 1, wheel: 2, master: 7 };

let learning: string | null = null;
const KEY = 'kd-midimap';
const save = () => { try { localStorage.setItem(KEY, JSON.stringify(lab.midiMap)); } catch { /* storage unavailable */ } };
const load = (): Record<string, number> | null => { try { const j = JSON.parse(localStorage.getItem(KEY) ?? 'null'); return j && typeof j === 'object' ? j : null; } catch { return null; } };
let onChangeUi: () => void = () => {};

/** Apply a controller move to every parameter mapped to it. Returns true if something is mapped. */
export function handleCC(cc: number, value: number): boolean {
  if (learning) {
    const id = learning; learning = null;
    lab.midiMap[id] = cc; save(); onChangeUi();
    return true;
  }
  let hit = false;
  for (const t of TARGETS) if (lab.midiMap[t.id] === cc) { t.set(clamp(value / 127, 0, 1)); hit = true; }
  return hit;
}
export const isLearning = () => learning !== null;

/** The CC map panel: one row per parameter with its controller number and a learn button. */
export function bindMidiMap() {
  if (!Object.keys(lab.midiMap).length) lab.midiMap = load() ?? { ...DEFAULT_MAP };
  const box = $('ccpanel'), tbl = $<HTMLTableElement>('cctable');
  const render = () => {
    tbl.innerHTML = '';
    for (const t of TARGETS) {
      const tr = tbl.insertRow(), th = document.createElement('th'); th.textContent = t.label; tr.appendChild(th);
      const inp = document.createElement('input'); inp.type = 'number'; inp.min = '0'; inp.max = '127'; inp.step = '1'; inp.style.width = '56px';
      inp.value = lab.midiMap[t.id] === undefined ? '' : String(lab.midiMap[t.id]);
      inp.title = 'MIDI controller number (CC), empty = not mapped';
      inp.onchange = () => {
        const v = parseInt(inp.value, 10);
        if (Number.isInteger(v) && v >= 0 && v <= 127) lab.midiMap[t.id] = v; else delete lab.midiMap[t.id];
        save(); render();
      };
      tr.insertCell().appendChild(inp);
      const b = document.createElement('button'); b.textContent = learning === t.id ? 'move a controller…' : 'learn';
      b.onclick = () => { learning = learning === t.id ? null : t.id; render(); };
      tr.insertCell().appendChild(b);
    }
  };
  onChangeUi = render;
  $('ccmap').onclick = () => { box.hidden = !box.hidden; if (!box.hidden) render(); };
  return render;
}
