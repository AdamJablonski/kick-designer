// Results sheet: render every preset offline and tabulate objective metrics (sortable, CSV export,
// click a name to load the preset).
import { Offline, defaultGrain, defaultMath, defaultTune } from '../engine';
import { Metrics, analyse } from '../metrics';
import { Preset, lab } from '../state';
import { presetSound } from './kit';
import { $, download, status } from '../ui';

const SR = 24000, SECONDS = 1.5;
interface Row extends Metrics { i: number; name: string; group: string; methods: string }
const COLS: [keyof Row, string, (v: any) => string][] = [
  ['name', 'preset', String], ['group', 'group', String], ['methods', 'methods', String],
  ['peak', 'peak dB', v => (20 * Math.log10(Math.max(v, 1e-9))).toFixed(1)],
  ['rms', 'rms dB', v => (20 * Math.log10(Math.max(v, 1e-9))).toFixed(1)],
  ['attack_ms', 'attack ms', v => v.toFixed(1)], ['centroid', 'centroid Hz', v => v.toFixed(0)],
  ['t60', 'T60 s', v => v.toFixed(2)], ['f_start', 'f start', v => (v ? v.toFixed(0) : '–')], ['f_end', 'f end', v => (v ? v.toFixed(0) : '–')],
];
let rows: Row[] = [];
let sortKey: keyof Row = 'i', sortDir = 1;

function render(load: (p: Preset, i: number) => void) {
  const t = $<HTMLTableElement>('results');
  t.innerHTML = '';
  if (!rows.length) return;
  const head = t.insertRow();
  for (const [k, label] of COLS) {
    const th = document.createElement('th'); th.textContent = label + (sortKey === k ? (sortDir > 0 ? ' ▲' : ' ▼') : '');
    th.onclick = () => { sortDir = sortKey === k ? -sortDir : 1; sortKey = k; render(load); };
    head.appendChild(th);
  }
  const sorted = [...rows].sort((a, b) => (a[sortKey] > b[sortKey] ? 1 : a[sortKey] < b[sortKey] ? -1 : 0) * sortDir);
  for (const r of sorted) {
    const tr = t.insertRow();
    COLS.forEach(([k, , f], c) => {
      const td = tr.insertCell(); td.textContent = f(r[k]);
      if (c === 0) { td.className = 'name'; td.title = 'Load this preset'; td.onclick = () => load(lab.presets[r.i], r.i); }
    });
  }
}

export function bindResults(wasm: ArrayBuffer, load: (p: Preset, i: number) => void) {
  let off: Offline | null = null;
  $('analyse').onclick = async () => {
    off ??= await Offline.create(wasm, SR);
    rows = []; const t0 = performance.now();
    for (const [i, p] of lab.presets.entries()) {
      // dry, centred, velocity 0.9: the sound itself, not the room
      const out = off.renderMany(lab.spec, [presetSound(p)], { ...lab.bus, reverb: { ...lab.bus.reverb, kind: 'off' }, granular: defaultGrain(), tune: defaultTune(), math: defaultMath() }, p.master, 0.9, SECONDS);
      const mono = out.l.map((v, k) => 0.5 * (v + out.r[k]));
      rows.push({ i, name: p.name, group: p.group ?? '', methods: [...new Set(p.patch.filter(e => e.enabled).map(e => e.method))].join('+'), ...analyse(mono, SR) });
      if (i % 8 === 7) { $('rstat').textContent = `${i + 1} / ${lab.presets.length}`; await new Promise(r => setTimeout(r)); }
    }
    $('rstat').textContent = `${rows.length} presets · ${((performance.now() - t0) / 1000).toFixed(1)} s · dry, ${SR} Hz`;
    render(load);
  };
  $('csv').onclick = () => {
    if (!rows.length) { status('press Analyse presets first'); return; }
    const esc = (s: string) => (/[",\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s);
    const lines = [COLS.map(c => c[0]).join(','), ...rows.map(r => COLS.map(([k]) => esc(String(r[k]))).join(','))];
    download(new Blob([lines.join('\n') + '\n'], { type: 'text/csv' }), 'preset-metrics.csv');
  };
}
