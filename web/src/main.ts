import { Offline, Patch, Spec, defaults, emptyPatch, pack } from './engine';
import { drawSpec, drawWave } from './viz';

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const base = import.meta.env.BASE_URL;
const status = (s: string) => ($('status').textContent = s);

const wasmBytes = await (await fetch(base + 'kd_wasm.wasm')).arrayBuffer();
const spec: Spec = await (await fetch(base + 'methods.json')).json();
const methodNames = Object.keys(spec.methods);
const PREVIEW_SR = 24000;

let patch: Patch = emptyPatch(spec);
let sel = 0;
const offline = await Offline.create(wasmBytes, PREVIEW_SR);

let ctx: AudioContext | null = null;
let node: AudioWorkletNode | null = null;
async function audio() {
  if (node) return node;
  ctx = new AudioContext({ latencyHint: 'interactive' });
  await ctx.audioWorklet.addModule(base + 'worklet.js');
  node = new AudioWorkletNode(ctx, 'kd', { outputChannelCount: [1] });
  node.connect(ctx.destination);
  node.port.postMessage({ type: 'init', module: wasmBytes });
  sync();
  return node;
}
function sync() {
  node?.port.postMessage({ type: 'patch', data: pack(spec, patch) });
  node?.port.postMessage({ type: 'master', value: +$<HTMLInputElement>('master').value });
}

let timer = 0;
function changed() {
  sync();
  clearTimeout(timer);
  timer = window.setTimeout(preview, 120);
}
function preview() {
  const t0 = performance.now();
  const out = offline.render(spec, patch, +$<HTMLInputElement>('master').value, +$<HTMLInputElement>('vel').value, 0.4, PREVIEW_SR);
  drawWave($('wave'), out); drawSpec($('spec'), out, PREVIEW_SR);
  status(`preview ${(performance.now() - t0).toFixed(1)} ms · 0.4 s @ ${PREVIEW_SR} Hz`);
}

function num(v: string, fb: number) { const n = parseFloat(v); return Number.isFinite(n) ? n : fb; }

function cell(td: HTMLElement, el: HTMLElement) { td.appendChild(el); return td; }

function renderElements() {
  const t = $<HTMLTableElement>('elements');
  t.innerHTML = '<tr><th>#</th><th>on</th><th>method</th><th>gain</th><th>delay ms</th><th>dur ms</th></tr>';
  patch.forEach((e, i) => {
    const tr = t.insertRow(); tr.className = i === sel ? 'sel' : '';
    tr.insertCell().textContent = String(i);
    tr.cells[0].className = 'name'; tr.cells[0].onclick = () => { sel = i; renderAll(); };
    const on = document.createElement('input'); on.type = 'checkbox'; on.checked = e.enabled;
    on.onchange = () => { e.enabled = on.checked; changed(); };
    cell(tr.insertCell(), on);
    const m = document.createElement('select');
    methodNames.forEach(n => m.add(new Option(n, n, false, n === e.method)));
    m.onchange = () => { e.method = m.value; e.params = defaults(spec, m.value); sel = i; renderAll(); changed(); };
    cell(tr.insertCell(), m);
    for (const k of ['gain', 'delay_ms', 'dur_ms'] as const) {
      const inp = document.createElement('input'); inp.value = String(e[k]);
      inp.onfocus = () => { sel = i; renderParams(); };
      inp.onchange = () => { e[k] = Math.max(0, num(inp.value, e[k])); inp.value = String(e[k]); changed(); };
      cell(tr.insertCell(), inp);
    }
  });
}

function renderParams() {
  const e = patch[sel], ps = spec.methods[e.method];
  $('ptitle').textContent = `Parameters · element ${sel} · ${e.method}`;
  const t = $<HTMLTableElement>('params');
  t.innerHTML = '<tr><th>name</th><th>value</th><th>lo</th><th>hi</th><th>scale</th><th></th></tr>';
  ps.forEach((p, k) => {
    const tr = t.insertRow();
    tr.insertCell().textContent = p.name; tr.cells[0].className = 'name';
    const inp = document.createElement('input'); inp.value = String(+e.params[k].toPrecision(5));
    const frac = () => {
      const v = Math.min(p.hi, Math.max(p.lo, e.params[k]));
      return p.scale === 'log' ? Math.log(v / p.lo) / Math.log(p.hi / p.lo) : (v - p.lo) / (p.hi - p.lo);
    };
    const bar = tr.insertCell(); bar.className = 'bar';
    const fill = document.createElement('i'); bar.appendChild(fill);
    const upd = () => (fill.style.width = `${100 * frac()}%`);
    upd();
    inp.onchange = () => { e.params[k] = num(inp.value, e.params[k]); inp.value = String(+e.params[k].toPrecision(5)); upd(); changed(); };
    inp.onkeydown = ev => {
      if (ev.key !== 'ArrowUp' && ev.key !== 'ArrowDown') return;
      ev.preventDefault();
      const d = (ev.key === 'ArrowUp' ? 1 : -1) * (ev.shiftKey ? 0.1 : 0.02);
      const f = Math.min(1, Math.max(0, frac() + d));
      e.params[k] = p.scale === 'log' ? p.lo * Math.pow(p.hi / p.lo, f) : p.lo + f * (p.hi - p.lo);
      inp.value = String(+e.params[k].toPrecision(5)); upd(); changed();
    };
    tr.insertBefore(cell(document.createElement('td'), inp), bar);
    for (const v of [p.lo, p.hi, p.scale]) { const c = tr.insertCell(); c.className = 'name'; c.textContent = String(v); }
    tr.appendChild(bar); // keep bar last
  });
}

function renderAll() { renderElements(); renderParams(); }

// ---- TSV / JSON exchange --------------------------------------------------
function toTSV(): string {
  return patch.map(e => [e.enabled ? 1 : 0, e.method, e.gain, e.delay_ms, e.dur_ms, ...e.params].join('\t')).join('\n');
}
function fromTSV(s: string) {
  const rows = s.trim().split('\n').slice(0, 10);
  rows.forEach((r, i) => {
    const f = r.split('\t'); const m = methodNames.includes(f[1]) ? f[1] : methodNames[0];
    const d = defaults(spec, m);
    patch[i] = { enabled: f[0] === '1', method: m, gain: num(f[2], 1), delay_ms: num(f[3], 0), dur_ms: num(f[4], 400),
      params: d.map((v, k) => num(f[5 + k], v)) };
  });
}
$('copy').onclick = async () => { await navigator.clipboard.writeText(toTSV()); status('copied TSV'); };
$('paste').onclick = async () => { fromTSV(await navigator.clipboard.readText()); renderAll(); changed(); };
$('save').onclick = () => {
  const a = document.createElement('a');
  a.href = URL.createObjectURL(new Blob([JSON.stringify({ version: 1, master: +$<HTMLInputElement>('master').value, patch }, null, 1)], { type: 'application/json' }));
  a.download = 'patch.json'; a.click();
};
$('load').onclick = () => {
  const f = document.createElement('input'); f.type = 'file'; f.accept = '.json';
  f.onchange = async () => {
    const j = JSON.parse(await f.files![0].text());
    patch = j.patch; if (j.master) $<HTMLInputElement>('master').value = j.master;
    renderAll(); changed();
  };
  f.click();
};

// ---- presets ---------------------------------------------------------------
interface Preset { name: string; inspiration: string; master: number; patch: Patch }
const presets: Preset[] = (await (await fetch(base + 'presets.json')).json()).presets;
const presetSel = $<HTMLSelectElement>('preset');
presetSel.add(new Option('— presets —', ''));
presets.forEach((p, i) => presetSel.add(new Option(p.name, String(i))));
presetSel.onchange = () => {
  const p = presets[+presetSel.value]; if (!p) return;
  patch = emptyPatch(spec).map((blank, i) => p.patch[i] ?? { ...blank, enabled: false });
  sel = 0; $<HTMLInputElement>('master').value = String(p.master);
  presetSel.title = p.inspiration; status(p.inspiration);
  renderAll(); changed();
};

// ---- triggering -----------------------------------------------------------
async function hit() { const n = await audio(); await ctx!.resume(); n.port.postMessage({ type: 'trigger', velocity: +$<HTMLInputElement>('vel').value }); }
$('hit').onclick = hit;
addEventListener('keydown', e => { if (e.code === 'Space' && !(e.target instanceof HTMLInputElement) && !(e.target instanceof HTMLSelectElement)) { e.preventDefault(); hit(); } });
$('master').onchange = changed; $('vel').onchange = changed;

renderAll(); preview();
