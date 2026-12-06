import { BEATERS, Beater, DEFAULT_TIMES, Offline, Patch, REVERBS, Reverb, Spec, defaultBeater, defaultReverb, defaults, emptyPatch, pack } from './engine';
import { drawSpec, drawWave } from './viz';
import { encodeAiff, encodeWav, trimTail } from './audio_file';

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const base = import.meta.env.BASE_URL;
const status = (s: string) => ($('status').textContent = s);

const wasmBytes = await (await fetch(base + 'kd_wasm.wasm')).arrayBuffer();
const spec: Spec = await (await fetch(base + 'methods.json')).json();
const methodNames = Object.keys(spec.methods);
const PREVIEW_SR = 24000;

let patch: Patch = emptyPatch(spec);
let beater: Beater = defaultBeater();
let reverb: Reverb = defaultReverb();

// ---- mod table + big knob ------------------------------------------------------
type Curve = 'lin' | 'sq' | 'sin' | 'step';
interface ModEntry { el: number; target: string; depth: number; curve: Curve }
let mods: ModEntry[] = [];
let modSeed = 0;
let knob = 0; // -1..1, 0 = patch as edited
const CURVES: Curve[] = ['lin', 'sq', 'sin', 'step'];
const curveFn = (c: Curve, k: number) =>
  c === 'lin' ? k : c === 'sq' ? Math.sign(k) * k * k : c === 'sin' ? Math.sin(Math.PI * k) : Math.round(k * 3) / 3;
function rng(seed: number) { // mulberry32
  let a = seed >>> 0;
  return () => { a = (a + 0x6d2b79f5) >>> 0; let t = a; t = Math.imul(t ^ (t >>> 15), t | 1); t ^= t + Math.imul(t ^ (t >>> 7), t | 61); return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
}
function randomizeMods(n: number, maxDepth: number, seed: number) {
  const r = rng(seed);
  const targets: { el: number; target: string }[] = [];
  patch.forEach((e, i) => { if (!e.enabled) return; targets.push({ el: i, target: 'gain' }, { el: i, target: 'attack_ms' }); spec.methods[e.method].forEach(p => targets.push({ el: i, target: p.name })); });
  mods = [];
  for (let k = 0; k < n && targets.length; k++) {
    const t = targets.splice(Math.floor(r() * targets.length), 1)[0];
    const depth = (r() * 2 - 1) * maxDepth;
    mods.push({ ...t, depth: +depth.toFixed(3), curve: CURVES[Math.floor(r() * CURVES.length)] });
  }
}
// Beater wheel: its own random table. The wheel sweeps through a random list of beaters (centre = the
// beater you set) and moves hardness / tick / tone by random amounts.
type BTarget = 'hardness' | 'layer' | 'tone';
interface BEntry { target: BTarget; depth: number; curve: Curve }
let bmods: { seed: number; kinds: string[]; entries: BEntry[] } = { seed: 0, kinds: [], entries: [] };
let bknob = 0;
function randomizeBeaterWheel(nKinds: number, maxDepth: number, seed: number) {
  const r = rng(seed);
  const pool = BEATERS.filter(k => k !== 'none');
  const kinds: string[] = [];
  while (kinds.length < Math.min(nKinds, pool.length)) {
    const k = pool[Math.floor(r() * pool.length)];
    if (!kinds.includes(k)) kinds.push(k);
  }
  const entries: BEntry[] = (['hardness', 'layer', 'tone'] as BTarget[]).map(target => ({
    target, depth: +((r() * 2 - 1) * maxDepth).toFixed(3), curve: CURVES[Math.floor(r() * CURVES.length)],
  }));
  bmods = { seed, kinds, entries };
}
function effectiveBeater(): Beater {
  if (bknob === 0 || (!bmods.kinds.length && !bmods.entries.length)) return beater;
  const b = { ...beater };
  if (bmods.kinds.length && Math.abs(bknob) > 0.05) {
    b.kind = bmods.kinds[Math.min(bmods.kinds.length - 1, Math.floor(((bknob + 1) / 2) * bmods.kinds.length))];
  }
  for (const m of bmods.entries) {
    const d = m.depth * curveFn(m.curve, bknob);
    if (m.target === 'hardness') b.hardness = clamp(b.hardness + d, 0, 1);
    else if (m.target === 'layer') b.layer = clamp(b.layer + d * 2, 0, 4);
    else b.tone = clamp(b.tone + d, 0, 1);
  }
  return b;
}
function effective(): Patch {
  if (!mods.length || knob === 0) return patch;
  const eff: Patch = patch.map(e => ({ ...e, params: [...e.params] }));
  for (const m of mods) {
    if (m.el < 0) continue;
    const e = eff[m.el]; if (!e) continue;
    const d = m.depth * curveFn(m.curve, knob);
    if (m.target === 'gain') { e.gain *= Math.pow(2, 2 * d); continue; }
    if (m.target === 'attack_ms') { e.attack_ms = clamp((e.attack_ms ?? 0) + 5 * d, 0, 5); continue; }
    const k = spec.methods[e.method].findIndex(p => p.name === m.target); if (k < 0) continue;
    const p = spec.methods[e.method][k];
    const v = Math.min(p.hi, Math.max(p.lo, e.params[k]));
    const n = p.scale === 'log' ? Math.log(v / p.lo) / Math.log(p.hi / p.lo) : (v - p.lo) / (p.hi - p.lo);
    const n2 = Math.min(1, Math.max(0, n + d));
    e.params[k] = p.scale === 'log' ? p.lo * Math.pow(p.hi / p.lo, n2) : p.lo + n2 * (p.hi - p.lo);
  }
  return eff;
}
let sel = 0;
const offline = await Offline.create(wasmBytes, PREVIEW_SR);
let normer: Offline | null = null; // runs at the AudioContext rate; probes happen here, not in the worklet

// ---- level meter / clipping indicator ------------------------------------------
let peakHold = 0, peakAt = 0;
function showPeak(p: number) {
  const now = performance.now();
  if (p <= 0.0005 && now - peakAt < 1500) return;          // keep showing the recent peak
  if (p >= peakHold || now - peakAt > 1500) { peakHold = p; peakAt = now; }
  paintMeter();
}
function paintMeter() {
  const p = peakHold, led = $('led'), txt = $('peaktxt');
  led.className = 'led ' + (p > 1 ? 'clip' : p > 0.7 ? 'hot' : p > 0.0005 ? 'ok' : '');
  txt.textContent = p > 0.0005 ? `${p > 1 ? 'CLIP ' : ''}${(20 * Math.log10(p)).toFixed(1)} dB` : '— dB';
  txt.className = p > 1 ? 'clip' : '';
}
setInterval(() => { if (peakHold > 0 && performance.now() - peakAt > 1500) { peakHold = 0; paintMeter(); } }, 250);

let ctx: AudioContext | null = null;
let node: AudioWorkletNode | null = null;
async function audio() {
  if (node) return node;
  ctx = new AudioContext({ latencyHint: 'interactive' });
  await ctx.audioWorklet.addModule(base + 'worklet.js');
  node = new AudioWorkletNode(ctx, 'kd', { outputChannelCount: [1] });
  node.connect(ctx.destination);
  node.port.onmessage = e => { if (e.data?.type === 'peak') showPeak(e.data.value); };
  normer = await Offline.create(wasmBytes, ctx.sampleRate);
  node.port.postMessage({ type: 'init', module: wasmBytes });
  sync();
  return node;
}
function sync() {
  node?.port.postMessage({ type: 'patch', data: pack(spec, effective(), normer && ctx ? normer.norms(spec, effective(), ctx.sampleRate) : [], effectiveBeater(), reverb) });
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
  const out = offline.render(spec, effective(), +$<HTMLInputElement>('master').value, +$<HTMLInputElement>('vel').value, 0.4, PREVIEW_SR, effectiveBeater(), reverb);
  drawWave($('wave'), out); drawSpec($('spec'), out, PREVIEW_SR);
  showPeak(offline.lastPeak);
  status(`preview ${(performance.now() - t0).toFixed(1)} ms · 0.4 s @ ${PREVIEW_SR} Hz`);
}

function num(v: string, fb: number) { const n = parseFloat(v); return Number.isFinite(n) ? n : fb; }

/** Drag vertically over a number input to change it (up = more; Shift = fine). A plain click still edits. */
function attachDrag(inp: HTMLInputElement, adjust: (v0: number, dy: number, fine: boolean) => number) {
  inp.addEventListener('pointerdown', e => {
    if (e.button !== 0) return;
    const y0 = e.clientY, v0 = parseFloat(inp.value);
    let active = false;
    const move = (m: PointerEvent) => {
      const dy = y0 - m.clientY;
      if (!active) {
        if (Math.abs(dy) < 4) return;
        active = true; document.body.classList.add('dragging'); inp.blur(); getSelection()?.removeAllRanges();
      }
      m.preventDefault();
      const v = adjust(Number.isFinite(v0) ? v0 : 0, dy, m.shiftKey);
      if (Number.isFinite(v)) { inp.value = String(v); inp.dispatchEvent(new Event('change')); }
    };
    const up = () => {
      removeEventListener('pointermove', move); removeEventListener('pointerup', up);
      document.body.classList.remove('dragging');
    };
    addEventListener('pointermove', move); addEventListener('pointerup', up);
  });
}
const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

function cell(td: HTMLElement, el: HTMLElement) { td.appendChild(el); return td; }

function renderElements() {
  const t = $<HTMLTableElement>('elements');
  t.innerHTML = '<tr><th>#</th><th>on</th><th>method</th><th>gain</th><th>delay ms</th><th>dur ms</th><th>attack ms</th></tr>';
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
    for (const k of ['gain', 'delay_ms', 'dur_ms', 'attack_ms'] as const) {
      const inp = document.createElement('input'); inp.value = String(e[k] ?? 0);
      inp.onfocus = () => { sel = i; renderParams(); };
      inp.onchange = () => { e[k] = clamp(num(inp.value, e[k] ?? 0), 0, k === 'attack_ms' ? 5 : Infinity); inp.value = String(e[k]); changed(); };
      attachDrag(inp, (v0, dy, fine) => {
        const f = fine ? 0.2 : 1;
        if (k === 'attack_ms') return +clamp(v0 + dy * 0.02 * f, 0, 5).toFixed(2);
        if (k === 'delay_ms') return +Math.max(0, v0 + dy * 0.5 * f).toFixed(2);
        return +Math.max(k === 'gain' ? 0 : 1, v0 * Math.pow(2, (dy * f) / 120)).toPrecision(4);
      });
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
    attachDrag(inp, (v0, dy, fine) => {
      const v = clamp(v0, p.lo, p.hi);
      const n = p.scale === 'log' ? Math.log(v / p.lo) / Math.log(p.hi / p.lo) : (v - p.lo) / (p.hi - p.lo);
      const f = clamp(n + dy / (fine ? 1000 : 200), 0, 1);
      return +(p.scale === 'log' ? p.lo * Math.pow(p.hi / p.lo, f) : p.lo + f * (p.hi - p.lo)).toPrecision(5);
    });
    tr.insertBefore(cell(document.createElement('td'), inp), bar);
    for (const v of [p.lo, p.hi, p.scale]) { const c = tr.insertCell(); c.className = 'name'; c.textContent = String(v); }
    tr.appendChild(bar); // keep bar last
  });
}

function renderMods() {
  const t = $<HTMLTableElement>('modtable');
  t.innerHTML = '<tr><th>el</th><th>target</th><th>depth</th><th>curve</th><th></th></tr>';
  mods.forEach((m, i) => {
    const tr = t.insertRow();
    tr.insertCell().textContent = String(m.el); tr.cells[0].className = 'name';
    tr.insertCell().textContent = `${patch[m.el]?.method ?? '?'}.${m.target}`; tr.cells[1].className = 'name';
    const d = document.createElement('input'); d.value = String(m.depth);
    d.onchange = () => { m.depth = Math.max(-1, Math.min(1, num(d.value, m.depth))); d.value = String(m.depth); changed(); };
    attachDrag(d, (v0, dy, fine) => +clamp(v0 + dy / (fine ? 1000 : 200), -1, 1).toFixed(3));
    cell(tr.insertCell(), d);
    const c = document.createElement('select'); CURVES.forEach(n => c.add(new Option(n, n, false, n === m.curve)));
    c.onchange = () => { m.curve = c.value as Curve; changed(); };
    cell(tr.insertCell(), c);
    const x = document.createElement('button'); x.textContent = '×'; x.onclick = () => { mods.splice(i, 1); renderMods(); changed(); };
    cell(tr.insertCell(), x);
  });
  $('mseed').textContent = mods.length ? `seed ${modSeed} · ${mods.length} entries` : 'table empty: press Randomize';
}
/** Big rotary control, -1..1: drag up/down, wheel, arrow keys (Shift = fine), double-click or Home = 0. */
function makeKnob(svgId: string, needleId: string, valId: string, on: (v: number) => void) {
  let v = 0;
  const kn = $(svgId);
  const set = (x: number) => {
    v = clamp(x, -1, 1);
    $(needleId).setAttribute('transform', `rotate(${v * 135})`);
    $(valId).textContent = v.toFixed(2); kn.setAttribute('aria-valuenow', v.toFixed(2));
    on(v);
  };
  let drag: { y: number; v: number } | null = null;
  kn.onpointerdown = e => { kn.setPointerCapture(e.pointerId); drag = { y: e.clientY, v }; kn.focus(); };
  kn.onpointermove = e => { if (drag) set(drag.v + (drag.y - e.clientY) / (e.shiftKey ? 800 : 160)); };
  kn.onpointerup = () => (drag = null);
  kn.ondblclick = () => set(0);
  kn.onwheel = e => { e.preventDefault(); set(v - Math.sign(e.deltaY) * (e.shiftKey ? 0.01 : 0.05)); };
  kn.onkeydown = e => {
    const st = e.shiftKey ? 0.01 : 0.05;
    if (e.key === 'ArrowUp' || e.key === 'ArrowRight') { e.preventDefault(); set(v + st); }
    else if (e.key === 'ArrowDown' || e.key === 'ArrowLeft') { e.preventDefault(); set(v - st); }
    else if (e.key === 'Home') set(0);
  };
  return { set, get: () => v };
}
const mainKnob = makeKnob('knob', 'kneedle', 'kval', v => { knob = v; changed(); });
const setKnob = (v: number) => mainKnob.set(v);
const beaterKnob = makeKnob('bknob', 'bkneedle', 'bkval', v => { bknob = v; changed(); });
$('rnd').onclick = () => {
  modSeed = (Math.random() * 1e9) | 0;
  randomizeMods(+$<HTMLInputElement>('nmod').value, +$<HTMLInputElement>('dmod').value, modSeed);
  renderMods(); changed();
};
$('mzero').onclick = () => setKnob(0);
$('msave').onclick = () => {
  const a = document.createElement('a');
  a.href = URL.createObjectURL(new Blob([JSON.stringify({ version: 1, seed: modSeed, mods }, null, 1)], { type: 'application/json' }));
  a.download = 'modtable.json'; a.click();
};
$('mload').onclick = () => {
  const f = document.createElement('input'); f.type = 'file'; f.accept = '.json';
  f.onchange = async () => {
    const j = JSON.parse(await f.files![0].text());
    mods = (j.mods as ModEntry[]).filter(m => CURVES.includes(m.curve) && Number.isFinite(m.depth) && Number.isInteger(m.el) && m.el >= 0 && m.el < patch.length && typeof m.target === 'string');
    modSeed = j.seed ?? 0; renderMods(); changed();
  };
  f.click();
};

function renderAll() { renderElements(); renderParams(); renderMods(); }

// ---- reverb controls -----------------------------------------------------------
const rvSel = $<HTMLSelectElement>('rvkind'), rvTime = $<HTMLInputElement>('rvtime'), rvMix = $<HTMLInputElement>('rvmix'), rvDamp = $<HTMLInputElement>('rvdamp');
REVERBS.forEach(n => rvSel.add(new Option(n, n)));
function showReverb() {
  rvSel.value = reverb.kind; rvTime.value = String(reverb.time); rvMix.value = String(reverb.mix); rvDamp.value = String(reverb.damp);
  $('rvdb').textContent = reverb.mix > 0 ? `${(20 * Math.log10(reverb.mix)).toFixed(1)} dB` : '−∞ dB';
}
function readReverb(typeChanged = false) {
  const kind = rvSel.value;
  const time = typeChanged && DEFAULT_TIMES[kind] ? DEFAULT_TIMES[kind] : clamp(num(rvTime.value, 4), 0.1, 12);
  reverb = { kind, time, mix: clamp(num(rvMix.value, 0.12), 0, 1), damp: clamp(num(rvDamp.value, 0.4), 0, 0.98) };
  showReverb(); changed();
}
rvSel.onchange = () => readReverb(true);
for (const el of [rvTime, rvMix, rvDamp]) el.onchange = () => readReverb();
attachDrag(rvTime, (v0, dy, fine) => +clamp(v0 * Math.pow(2, (dy * (fine ? 0.2 : 1)) / 100), 0.1, 12).toFixed(2));
// logarithmic: 60 px = x2 (6 dB), 300 px for fine; from 0 it starts at -60 dB, and dragging down to -60 dB turns it off
attachDrag(rvMix, (v0, dy, fine) => {
  const v = (v0 > 0 ? v0 : 0.001) * Math.pow(2, dy / (fine ? 300 : 60));
  return v < 0.001 ? 0 : +clamp(v, 0.001, 1).toPrecision(3);
});
attachDrag(rvDamp, (v0, dy, fine) => +clamp(v0 + dy / (fine ? 1000 : 200), 0, 0.98).toFixed(3));

// ---- beater controls ------------------------------------------------------------
const bSel = $<HTMLSelectElement>('beater'), bHard = $<HTMLInputElement>('bhard'), bLayer = $<HTMLInputElement>('blayer'), bTone = $<HTMLInputElement>('btone');
BEATERS.forEach(n => bSel.add(new Option(n, n)));
function showBeater() { bSel.value = beater.kind; bHard.value = String(beater.hardness); bLayer.value = String(beater.layer); bTone.value = String(beater.tone); }
function readBeater() {
  beater = { kind: bSel.value, hardness: clamp(num(bHard.value, 0.5), 0, 1), layer: clamp(num(bLayer.value, 0.25), 0, 4), tone: clamp(num(bTone.value, 1), 0, 1) };
  changed();
}
for (const el of [bSel, bHard, bLayer, bTone]) el.onchange = readBeater;
attachDrag(bHard, (v0, dy, fine) => +clamp(v0 + dy / (fine ? 1000 : 200), 0, 1).toFixed(3));
attachDrag(bLayer, (v0, dy, fine) => +clamp(v0 + dy / (fine ? 500 : 100), 0, 4).toFixed(3));
attachDrag(bTone, (v0, dy, fine) => +clamp(v0 + dy / (fine ? 1000 : 200), 0, 1).toFixed(3));

function renderBeaterMods() {
  const t = $<HTMLTableElement>('bmodtable');
  t.innerHTML = '<tr><th>wheel</th><th>value</th><th>curve</th></tr>';
  if (bmods.kinds.length) {
    const tr = t.insertRow();
    tr.insertCell().textContent = 'beaters (left → right)'; tr.cells[0].className = 'name';
    const c = tr.insertCell(); c.colSpan = 2; c.className = 'name'; c.textContent = bmods.kinds.join(' → ');
  }
  bmods.entries.forEach(m => {
    const tr = t.insertRow();
    tr.insertCell().textContent = m.target; tr.cells[0].className = 'name';
    const d = document.createElement('input'); d.value = String(m.depth);
    d.onchange = () => { m.depth = clamp(num(d.value, m.depth), -1, 1); d.value = String(m.depth); changed(); };
    attachDrag(d, (v0, dy, fine) => +clamp(v0 + dy / (fine ? 1000 : 200), -1, 1).toFixed(3));
    cell(tr.insertCell(), d);
    const c = document.createElement('select'); CURVES.forEach(n => c.add(new Option(n, n, false, n === m.curve)));
    c.onchange = () => { m.curve = c.value as Curve; changed(); };
    cell(tr.insertCell(), c);
  });
  $('bseed').textContent = bmods.kinds.length ? `seed ${bmods.seed}` : 'press Randomize beater wheel';
}
$('brnd').onclick = () => {
  const seed = (Math.random() * 1e9) | 0;
  randomizeBeaterWheel(+$<HTMLInputElement>('bnk').value, +$<HTMLInputElement>('bdepth').value, seed);
  renderBeaterMods(); changed();
};
$('bzero').onclick = () => beaterKnob.set(0);
$('bsave').onclick = () => {
  const a = document.createElement('a');
  a.href = URL.createObjectURL(new Blob([JSON.stringify({ version: 1, type: 'beater-wheel', ...bmods }, null, 1)], { type: 'application/json' }));
  a.download = 'beater-wheel.json'; a.click();
};
$('bload').onclick = () => {
  const f = document.createElement('input'); f.type = 'file'; f.accept = '.json';
  f.onchange = async () => {
    const j = JSON.parse(await f.files![0].text());
    bmods = {
      seed: j.seed ?? 0,
      kinds: (j.kinds ?? []).filter((k: string) => BEATERS.includes(k as (typeof BEATERS)[number])),
      entries: (j.entries ?? []).filter((m: BEntry) => ['hardness', 'layer', 'tone'].includes(m.target) && CURVES.includes(m.curve) && Number.isFinite(m.depth)),
    };
    renderBeaterMods(); changed();
  };
  f.click();
};

// ---- TSV / JSON exchange --------------------------------------------------
function toTSV(): string {
  return patch.map(e => [e.enabled ? 1 : 0, e.method, e.gain, e.delay_ms, e.dur_ms, e.attack_ms ?? 0, ...e.params].join('\t')).join('\n');
}
function fromTSV(s: string) {
  const rows = s.trim().split('\n').slice(0, 10);
  rows.forEach((r, i) => {
    const f = r.split('\t'); const m = methodNames.includes(f[1]) ? f[1] : methodNames[0];
    const d = defaults(spec, m);
    patch[i] = { enabled: f[0] === '1', method: m, gain: num(f[2], 1), delay_ms: num(f[3], 0), dur_ms: num(f[4], 400),
      attack_ms: clamp(num(f[5], 0), 0, 5), params: d.map((v, k) => num(f[6 + k], v)) };
  });
}
$('copy').onclick = async () => { await navigator.clipboard.writeText(toTSV()); status('copied TSV'); };
$('paste').onclick = async () => { fromTSV(await navigator.clipboard.readText()); renderAll(); changed(); };
$('save').onclick = () => {
  const a = document.createElement('a');
  a.href = URL.createObjectURL(new Blob([JSON.stringify({ version: 1, master: +$<HTMLInputElement>('master').value, beater, reverb, patch }, null, 1)], { type: 'application/json' }));
  a.download = 'patch.json'; a.click();
};
$('load').onclick = () => {
  const f = document.createElement('input'); f.type = 'file'; f.accept = '.json';
  f.onchange = async () => {
    const j = JSON.parse(await f.files![0].text());
    beater = { ...defaultBeater(), ...(j.beater ?? {}) }; showBeater();
    reverb = { ...defaultReverb(), ...(j.reverb ?? {}) }; showReverb();
    patch = (j.patch as Patch).map(e => ({ ...e, attack_ms: e.attack_ms ?? 0 }));
    if (typeof j.master === 'number' && Number.isFinite(j.master)) $<HTMLInputElement>('master').value = String(j.master);
    renderAll(); changed();
  };
  f.click();
};

// ---- presets ---------------------------------------------------------------
interface Preset { name: string; inspiration: string; master: number; beater?: Partial<Beater>; reverb?: Partial<Reverb>; patch: Patch }
const presets: Preset[] = (await (await fetch(base + 'presets.json')).json()).presets;
const presetSel = $<HTMLSelectElement>('preset');
presetSel.add(new Option('— presets —', ''));
presets.forEach((p, i) => presetSel.add(new Option(p.name, String(i))));
presetSel.onchange = () => {
  const p = presets[+presetSel.value]; if (!p) return;
  patch = emptyPatch(spec).map((blank, i) => p.patch[i] ? { ...p.patch[i], attack_ms: p.patch[i].attack_ms ?? 0 } : { ...blank, enabled: false });
  beater = { ...defaultBeater(), ...(p.beater ?? {}) }; showBeater();
  reverb = { ...defaultReverb(), ...(p.reverb ?? {}) }; showReverb();
  sel = 0; $<HTMLInputElement>('master').value = String(p.master);
  currentName = p.name; presetSel.title = p.inspiration; status(p.inspiration);
  renderAll(); changed();
};

// ---- triggering + chromatic keyboard -------------------------------------------
/** Frequency parameters scaled when transposing (a synthesis-level transpose, not resampling). */
const FREQ_PARAMS: Record<string, string[]> = {
  osc: ['f_end'], duffing: ['f0'], dispersion: ['tail_f'], cycle: ['f_start', 'f_end'], modal: ['f0'], reson: ['f0'],
};
function transposed(p: Patch, semitones: number): Patch {
  if (!semitones) return p;
  const r = Math.pow(2, semitones / 12);
  return p.map(e => {
    const names = FREQ_PARAMS[e.method] ?? [];
    const ps = spec.methods[e.method];
    return { ...e, params: e.params.map((v, k) => (names.includes(ps[k].name) ? v * r : v)) };
  });
}
function sendPatch(semitones: number) {
  if (!node) return;
  const eff = transposed(effective(), semitones);
  node.port.postMessage({ type: 'patch', data: pack(spec, eff, normer && ctx ? normer.norms(spec, eff, ctx.sampleRate) : [], effectiveBeater(), reverb) });
  node.port.postMessage({ type: 'master', value: +$<HTMLInputElement>('master').value });
}
const NOTE_NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
/** Notes of the last played note or chord (semitones above the patch pitch), sorted. */
let chord: number[] = [0];
let lastOnset = 0;
const held = new Set<string>();
const CHORD_MS = 150; // notes pressed within this window, or while others are held, form one chord
const noteName = (st: number) => NOTE_NAMES[((st % 12) + 12) % 12];
const fmt = (st: number) => `${st >= 0 ? '+' : ''}${st}`;
const noteLabel = (c: number[]) => c.length === 1
  ? `${noteName(c[0])} (${fmt(c[0])} st)`
  : `${c.map(noteName).join(' ')} (${c.map(fmt).join(' ')} st)`;
function showLastNote() { $('lastnote').textContent = noteLabel(chord); }
/** Record a note-on for the "last played" export, grouping near-simultaneous notes into a chord. */
function trackNote(semi: number, code: string) {
  const now = performance.now();
  if ((held.size > 0 || now - lastOnset < CHORD_MS) && chord.length > 0 && lastOnset > 0) {
    if (!chord.includes(semi)) chord = [...chord, semi].sort((a, b) => a - b);
  } else chord = [semi];
  lastOnset = now; held.add(code); showLastNote();
}
async function hit(semitones = 0) {
  const n = await audio(); await ctx!.resume();
  if (semitones) sendPatch(semitones); else sync();
  n.port.postMessage({ type: 'trigger', velocity: +$<HTMLInputElement>('vel').value });
}
$('hit').onclick = () => { chord = [0]; lastOnset = 0; held.clear(); showLastNote(); hit(); };
// Ableton-style layout: a w s e d f t g y h u j k o l = C C# D D# E F F# G G# A A# B C C# D
const KEYS = 'awsedftgyhujkol';
const octInput = $<HTMLInputElement>('oct');
/** Only real text entry swallows the play keys; number fields, selects and buttons let them through. */
const isTextEntry = (t: EventTarget | null) =>
  t instanceof HTMLTextAreaElement || (t instanceof HTMLInputElement && ['text', 'search', 'email', 'url', 'tel', 'password'].includes(t.type));
function setOctave(o: number) {
  octInput.value = String(clamp(o, -3, 3));
  status(`octave ${+octInput.value >= 0 ? '+' : ''}${octInput.value}`);
}
addEventListener('keydown', e => {
  if (isTextEntry(e.target) || e.ctrlKey || e.metaKey || e.altKey) return;
  const key = e.key.toLowerCase();
  if (e.code === 'Space') { e.preventDefault(); if (!e.repeat) { chord = [0]; lastOnset = 0; held.clear(); showLastNote(); hit(); } return; }
  if (key === 'z' || key === 'x') {            // octave down / up (Ableton)
    e.preventDefault();
    setOctave((Math.round(+octInput.value) || 0) + (key === 'x' ? 1 : -1));
    return;
  }
  const k = KEYS.indexOf(key);
  if (k >= 0) {
    e.preventDefault();
    if (e.repeat) return;
    const semi = k + 12 * (Math.round(+octInput.value) || 0);
    trackNote(semi, e.code);
    status(`${NOTE_NAMES[k % 12]} · ${semi >= 0 ? '+' : ''}${semi} st`);
    hit(semi);
  }
});
// A focused button would otherwise also "click" on Space release (e.g. re-download a file).
addEventListener('keyup', e => { held.delete(e.code); if (e.code === 'Space' && !isTextEntry(e.target)) e.preventDefault(); });
addEventListener('blur', () => held.clear());
// Leave fields after committing so the play keys always reach the keyboard handler.
addEventListener('change', e => { if (e.target instanceof HTMLSelectElement) e.target.blur(); });
addEventListener('keydown', e => {
  if ((e.key === 'Enter' || e.key === 'Escape') && e.target instanceof HTMLInputElement) e.target.blur();
});
attachDrag(octInput, (v0, dy) => clamp(Math.round(v0 + dy / 25), -3, 3));

// ---- export ------------------------------------------------------------------------
const EXPORT_SR = 48000;
/** Long enough for the reverb tail to die away (trailing silence is trimmed afterwards). */
const exportSeconds = () => 4 + (reverb.kind !== 'off' && reverb.mix > 0 ? Math.min(14, reverb.time * 1.5) : 0);
let exporter: Offline | null = null;
let currentName = 'kick';
async function exportAudio(kind: 'wav' | 'aiff') {
  status('rendering…');
  exporter ??= await Offline.create(wasmBytes, EXPORT_SR);
  const notes = [...chord];
  const patches = notes.map(st => transposed(effective(), st));
  let s = trimTail(exporter.renderMany(spec, patches, +$<HTMLInputElement>('master').value, +$<HTMLInputElement>('vel').value, exportSeconds(), EXPORT_SR, effectiveBeater(), reverb), EXPORT_SR);
  const peak = exporter.lastPeak;
  showPeak(peak);
  if ($<HTMLInputElement>('norm').checked) {
    let pk = 0; for (const v of s) pk = Math.max(pk, Math.abs(v));
    if (pk > 0) { const g = 0.891 / pk; s = s.map(v => v * g); }
  }
  const blob = kind === 'wav' ? encodeWav(s, EXPORT_SR) : encodeAiff(s, EXPORT_SR);
  const suffix = notes.length > 1
    ? `_chord_${notes.map(noteName).join('-').replace(/#/g, 's')}`
    : notes[0] ? `_${noteName(notes[0]).replace('#', 's')}${fmt(notes[0])}st` : '';
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = `${currentName.replace(/[^\\w.-]+/g, '_')}${suffix}.${kind}`;
  a.click(); setTimeout(() => URL.revokeObjectURL(a.href), 5000);
  status(`exported ${a.download} · ${(s.length / EXPORT_SR * 1000).toFixed(0)} ms · 24-bit ${EXPORT_SR} Hz mono · ${notes.length > 1 ? 'chord ' : 'note '}${noteLabel(notes)}${peak > 1 ? ' · CLIPPED: limiter saturating (lower master/velocity, or tick "norm")' : ''}`);
}
$('wav').onclick = () => exportAudio('wav');
$('aiff').onclick = () => exportAudio('aiff');

$('master').onchange = changed; $('vel').onchange = changed;
attachDrag($<HTMLInputElement>('vel'), (v0, dy, fine) => +clamp(v0 + dy / (fine ? 1000 : 200), 0.05, 1).toFixed(3));
attachDrag($<HTMLInputElement>('master'), (v0, dy, fine) => +clamp(v0 + dy / (fine ? 1000 : 200), 0.05, 2).toFixed(3));
attachDrag($<HTMLInputElement>('nmod'), (v0, dy) => clamp(Math.round(v0 + dy / 8), 1, 60));
attachDrag($<HTMLInputElement>('dmod'), (v0, dy, fine) => +clamp(v0 + dy / (fine ? 1000 : 200), 0.05, 1).toFixed(2));

showReverb(); showBeater(); showLastNote(); renderAll(); renderBeaterMods(); preview();
