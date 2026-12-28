// The hidden sample-math panel (double tap the FX title): four math columns and a quirk column, four
// knobs each, plus a tape to choose how far back a column looks. No keyboard needed (arrows work too).
// The sound is made by the engine (crates/kd-dsp/src/samplefx.rs); this only edits `lab.bus.math`.
import { Fx, FIRST_PHYSICS, MAX_K, OPS, QUIRKS, SOURCES, SampleMath, Stage, defaultMath, mathOn, offStage } from '../engine';
import { fx } from './fxtarget';
import { changed, lab } from '../state';
import { perFrame, $, clamp } from '../ui';

const COLS = ['A', 'B', 'C', 'D'];
const BINARY = (op: string) => OPS.indexOf(op) >= 1 && OPS.indexOf(op) <= 7;
const usesPast = (s: Stage) => s.op === 'hold' || (BINARY(s.op) && (s.src === 'input' || s.src === 'output'));

const stage = (op: string, src = 'input', k = 1, amount = 0.5): Stage => ({ op, src, k, amount });
const STARTS: Record<string, Stage[]> = {
  Clear: [],
  Difference: [stage('−', 'input', 1, 1), stage('gain', 'input', 1, 0.75)],
  Fuzz: [stage('curve', 'input', 1, 0.12)],
  'Tail cutter': [stage('curve', 'input', 1, 0.9), stage('gain', 'input', 1, 0.25)],
  Fold: [stage('fold', 'input', 1, 0.4)],
  Edge: [stage('−', 'output', 1, 0.95)],
  'Tuned comb': [stage('+', 'output', 436, 0.9), stage('mix', 'input', 1, 0.5)],
  Dust: [stage('hold', 'input', 12, 0.5), stage('crush', 'input', 1, 0.3), stage('xor', 'input', 97, 0.35)],
};
const math = () => fx().math;
const stagesFrom = (list: Stage[]) => [0, 1, 2, 3].map(i => ({ ...(list[i] ?? offStage()) }));

let selected = 0, built = false;
let before: { of: Fx; math: SampleMath } | null = null;

/** One knob: its value as 0..1, what it shows, and how it is set. */
interface Knob { col: number; label: string; get(): number; set(u: number): void; text(): string; step: number; tap?(): void; el?: HTMLElement }
const knobs: Knob[] = [];
const cycle = <T>(list: T[], v: T) => list[(list.indexOf(v) + 1) % list.length];
const listKnob = (col: number, label: string, list: string[], get: () => string, set: (v: string) => void, text: () => string): Knob => ({
  col, label, text, step: 1 / (list.length - 1),
  get: () => list.indexOf(get()) / (list.length - 1),
  set: u => set(list[Math.round(u * (list.length - 1))]),
  tap: () => set(cycle(list, get())),
});

function stageKnobs(i: number): Knob[] {
  const s = () => math().stages[i];
  const percent = (v: number) => v.toFixed(2);
  const amountText = () => {
    const { op, amount: a } = s();
    if (op === 'off' || op === 'hold') return '—';
    if (op === 'curve') return `^${Math.pow(2, (a - 0.5) * 4).toFixed(2)}`;
    if (op === 'gain') return `×${Math.pow(16, a).toFixed(1)}`;
    if (op === 'crush') return `${1 + Math.round((1 - a) * 11)} bit`;
    if (op === 'fold') return `×${(1 + 4 * a).toFixed(1)}`;
    if (op === 'expo') return ((a - 0.5) * 10).toFixed(1);
    return percent(a);
  };
  return [
    listKnob(i, 'What', OPS, () => s().op, v => (s().op = v), () => s().op),
    listKnob(i, 'From', SOURCES, () => s().src, v => (s().src = v), () => (BINARY(s().op) ? s().src : '—')),
    { col: i, label: 'Back k', step: 1 / 300,
      get: () => Math.log(1 + s().k) / Math.log(1 + MAX_K),
      set: u => (s().k = Math.round(Math.exp(u * Math.log(1 + MAX_K)) - 1)),
      text: () => (usesPast(s()) ? (s().k === 0 && s().src === 'input' ? 'now' : `${Math.max(1, s().k)} smp`) : '—') },
    { col: i, label: 'Amount', step: 0.01, get: () => s().amount, set: u => (s().amount = +u.toFixed(3)), text: amountText },
  ];
}
function quirkKnobs(): Knob[] {
  const q = () => math().quirk;
  const unit = (label: string, k: 'amount' | 'speed' | 'mix'): Knob => ({
    col: 4, label, step: 0.01, get: () => q()[k], set: u => (q()[k] = +u.toFixed(3)), text: () => (q().kind === 'off' ? '—' : q()[k].toFixed(2)),
  });
  return [listKnob(4, 'Quirk', QUIRKS, () => q().kind, v => (q().kind = v), () => q().kind), unit('Amount', 'amount'), unit('Speed', 'speed'), unit('Mix', 'mix')];
}

const edit = (f: () => void) => { f(); showMath(); changed(); };

function knobElement(k: Knob, name: string): HTMLElement {
  const el = document.createElement('div');
  el.className = 'mknob'; el.tabIndex = 0;
  el.setAttribute('role', 'slider'); el.setAttribute('aria-label', `${name} ${k.label}`);
  el.innerHTML = '<svg viewBox="-30 -30 60 60"><path class="kb" d="M-17 17A24 24 0 1 1 17 17"/><path class="kv"/><line class="kp" x1="0" y1="-4" x2="0" y2="-18"/></svg><b></b><span></span>';
  el.querySelector('span')!.textContent = k.label;
  let y0: number | null = null, u0 = 0, moved = false;
  const turn = perFrame((u: number) => edit(() => k.set(u)));
  el.onpointerdown = e => { el.setPointerCapture(e.pointerId); y0 = e.clientY; u0 = k.get(); moved = false; selected = k.col; showMath(); };
  el.onpointermove = e => {
    if (y0 === null) return;
    const dy = y0 - e.clientY;
    if (Math.abs(dy) > 4) moved = true;
    if (moved) turn(clamp(u0 + dy / (e.shiftKey ? 900 : 180), 0, 1));
  };
  el.onpointerup = () => { turn.flush(); if (y0 !== null && !moved && k.tap) edit(k.tap); y0 = null; };
  el.onpointercancel = () => { turn.flush(); y0 = null; };
  el.onkeydown = e => {
    const dir = ({ ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1 } as Record<string, number>)[e.key];
    if (!dir) return;
    e.preventDefault(); e.stopPropagation(); selected = k.col;
    edit(() => k.set(clamp(k.get() + dir * k.step, 0, 1)));
  };
  return el;
}

const button = (box: HTMLElement, text: string, onclick: () => void) => {
  const b = document.createElement('button');
  b.textContent = text; b.onclick = onclick; box.appendChild(b);
  return b;
};
const bar = (box: HTMLElement, label: string) => {
  const d = document.createElement('div');
  d.className = 'mbar';
  if (label) d.appendChild(Object.assign(document.createElement('span'), { textContent: label }));
  box.appendChild(d);
  return d;
};

function build() {
  built = true;
  const box = $('mathpanel');
  box.innerHTML = '<h2>Sample math</h2>';
  const top = bar(box, '');
  button(top, 'Dice', () => edit(() => {
    before = { of: fx(), math: structuredClone(math()) };
    const R = Math.random, used = 1 + Math.floor(R() * 3);
    math().stages = [0, 1, 2, 3].map(i => (i < used
      ? stage(OPS[1 + Math.floor(R() * (OPS.length - 1))], SOURCES[Math.floor(R() * 3)], Math.round(Math.exp(R() * Math.log(1500))), +(0.2 + R() * 0.7).toFixed(2))
      : offStage()));
    math().quirk = { kind: QUIRKS[Math.floor(R() * QUIRKS.length)], amount: +(0.2 + R() * 0.7).toFixed(2), speed: +R().toFixed(2), mix: +(0.5 + R() * 0.5).toFixed(2) };
  }));
  button(top, 'Undo dice', () => { if (before) edit(() => { before!.of.math = before!.math; before = null; }); });
  button(top, 'All off', () => edit(() => (fx().math = defaultMath())));
  const starts = bar(box, 'start from');
  for (const [name, list] of Object.entries(STARTS)) button(starts, name, () => edit(() => { math().stages = stagesFrom(list); selected = 0; }));
  const screen = document.createElement('div');
  screen.className = 'mscreen';
  screen.innerHTML = '<canvas id="mcurve" title="Input to output, without the memory"></canvas><pre id="mformula" aria-live="polite"></pre>';
  box.appendChild(screen);
  const tape = document.createElement('canvas');
  tape.id = 'mtape'; tape.tabIndex = 0; tape.title = 'How far back the selected column looks: touch or drag';
  tape.setAttribute('aria-label', 'Memory tape');
  box.appendChild(tape);
  let down = false;
  const touch = (e: PointerEvent) => edit(() => {
    if (selected > 3) selected = 0;
    const r = tape.getBoundingClientRect(), s = math().stages[selected];
    if (!usesPast(s)) { s.op = '+'; s.src = 'input'; }
    s.k = Math.round(Math.exp(clamp((r.right - 6 - e.clientX) / (r.width - 12), 0, 1) * Math.log(1 + MAX_K)) - 1);
  });
  tape.onpointerdown = e => { down = true; tape.setPointerCapture(e.pointerId); touch(e); };
  const slideTape = perFrame(touch);
  tape.onpointermove = e => { if (down) slideTape(e); };
  tape.onpointerup = tape.onpointercancel = () => { slideTape.flush(); down = false; };
  tape.onkeydown = e => {
    const dir = ({ ArrowLeft: 1, ArrowRight: -1 } as Record<string, number>)[e.key];
    if (!dir || selected > 3) return;
    e.preventDefault(); e.stopPropagation();
    edit(() => { const s = math().stages[selected]; s.k = clamp(s.k + dir, 0, MAX_K); });
  };
  const cols = document.createElement('div');
  cols.className = 'mcols';
  [0, 1, 2, 3, 4].forEach(i => {
    const col = document.createElement('div');
    col.className = i === 4 ? 'mcol quirk' : 'mcol';
    const name = i === 4 ? 'E quirk' : COLS[i];
    col.appendChild(Object.assign(document.createElement('h2'), { textContent: name }));
    col.onpointerdown = () => { selected = i; showMath(); };
    for (const k of i === 4 ? quirkKnobs() : stageKnobs(i)) { k.el = knobElement(k, name); col.appendChild(k.el); knobs.push(k); }
    cols.appendChild(col);
  });
  box.appendChild(cols);
  const quirks = bar(box, 'quirks'), physics = bar(box, 'physics');
  QUIRKS.forEach((name, i) => {
    button(i < FIRST_PHYSICS ? quirks : physics, name, () => edit(() => { math().quirk.kind = name; math().quirk.mix ||= 1; selected = 4; })).dataset.quirk = name;
  });
}

function formula(): string {
  let prev = 'x[n]';
  const lines: string[] = [];
  math().stages.forEach((s, i) => {
    if (s.op === 'off') return;
    const k = Math.max(s.src === 'output' ? 1 : 0, s.k), a = s.amount.toFixed(2);
    const v = s.src === 'input' ? (k ? `x[n−${k}]` : 'x[n]') : s.src === 'output' ? `y[n−${k}]` : s.src === 'itself' ? prev : '1';
    const e = s.op === '+' || s.op === '−' ? `${prev} ${s.op} ${a}·${v}` : s.op === 'mix' ? `mix(${prev}, ${v}, ${a})`
      : s.op === '×' ? `mix(${prev}, 2·${prev}·${v}, ${a})` : BINARY(s.op) ? `${s.op}(${prev}, ${a}·${v})`
      : s.op === 'hold' ? `hold(${prev}, ${Math.max(1, s.k)})` : `${s.op}(${prev}, ${knobs[i * 4 + 3].text()})`;
    lines.push(`${COLS[i]} = ${e}`);
    prev = COLS[i];
  });
  const q = math().quirk;
  lines.push(`y[n] = clamp(${prev})${q.kind === 'off' ? '' : `  →  ${q.kind}`}`);
  const comb = math().stages.find(s => BINARY(s.op) && s.src === 'output' && s.k > 20);
  if (comb) lines.push(`feedback loop rings near ${Math.round(48000 / comb.k)} Hz`);
  return lines.join('\n');
}

/** The memoryless part of the chain (earlier samples taken as silent), for the curve. */
function curveAt(x: number): number {
  let r = x;
  for (const { op, src, k, amount: a } of math().stages) {
    if (op === 'off' || op === 'hold') continue;
    const v = src === 'itself' ? r : src === 'constant' ? 1 : src === 'input' && k === 0 ? x : 0;
    if (op === '+') r += a * v; else if (op === '−') r -= a * v; else if (op === '×') r = (1 - a) * r + a * r * v * 2;
    else if (op === 'mix') r = (1 - a) * r + a * v; else if (op === 'min') r = Math.min(r, a * v); else if (op === 'max') r = Math.max(r, a * v);
    else if (op === 'xor') r = (((r * 32767) | 0) ^ ((a * v * 32767) | 0)) / 32768;
    else if (op === 'curve') r = Math.sign(r) * Math.pow(Math.abs(r), Math.pow(2, (a - 0.5) * 4));
    else if (op === 'expo') { const e = (a - 0.5) * 10; if (Math.abs(e) >= 0.01) r = (Math.sign(r) * (Math.exp(e * Math.abs(r)) - 1)) / (Math.exp(e) - 1); }
    else if (op === 'gain') r *= Math.pow(16, a);
    else if (op === 'fold') r = Math.sin(((r * Math.PI) / 2) * (1 + 4 * a));
    else if (op === 'crush') { const q = Math.pow(2, Math.round((1 - a) * 11)); r = Math.round(r * q) / q; }
    r = clamp(r, -1, 1);
  }
  return r;
}

function canvas(id: string) {
  const cv = $<HTMLCanvasElement>(id), ratio = window.devicePixelRatio || 1, w = cv.clientWidth, h = cv.clientHeight;
  cv.width = w * ratio; cv.height = h * ratio;
  const g = cv.getContext('2d')!;
  g.scale(ratio, ratio);
  return { g, w, h };
}
function drawScreens() {
  const css = getComputedStyle(document.body), acc = css.getPropertyValue('--acc'), dim = css.getPropertyValue('--dim'), line = css.getPropertyValue('--line');
  let { g, w, h } = canvas('mcurve');
  g.strokeStyle = line; g.beginPath(); g.moveTo(0, h / 2); g.lineTo(w, h / 2); g.moveTo(w / 2, 0); g.lineTo(w / 2, h); g.moveTo(0, h); g.lineTo(w, 0); g.stroke();
  g.strokeStyle = acc; g.lineWidth = 2; g.beginPath();
  for (let px = 0; px <= w; px++) { const y = h / 2 - curveAt((px / w) * 2 - 1) * (h / 2 - 3); if (px) g.lineTo(px, y); else g.moveTo(px, y); }
  g.stroke();
  ({ g, w, h } = canvas('mtape'));
  const xk = (k: number) => w - 6 - ((w - 12) * Math.log(1 + k)) / Math.log(1 + MAX_K);
  g.strokeStyle = line; g.beginPath(); g.moveTo(6, h / 2); g.lineTo(w - 6, h / 2); g.stroke();
  g.fillStyle = dim; g.font = '10px ui-monospace,monospace';
  for (const [k, text] of [[0, 'now'], [10, '10'], [100, '100'], [1000, '1000'], [MAX_K, `${MAX_K}`]] as [number, string][]) {
    g.textAlign = k === 0 ? 'right' : k === MAX_K ? 'left' : 'center';
    g.fillText(text, xk(k), h - 3);
  }
  math().stages.forEach((s, i) => {
    if (!usesPast(s)) return;
    const px = xk(s.k);
    g.fillStyle = i === selected ? acc : dim; g.fillRect(px - 1, 0, 2, h - 14);
    g.textAlign = 'center'; g.fillText(COLS[i], clamp(px, 8, w - 8) + (px > w - 14 ? -8 : 8), 11);
  });
}

/** Redraw from `lab` (nothing to do while the panel has never been opened). */
export function showMath() {
  $('fxtitle').textContent = [lab.bus, ...lab.bus.racks].some(f => mathOn(f.math)) ? 'FX ·' : 'FX'; // a dot says hidden math is on
  if (!built || $('mathpanel').hidden) return;
  document.querySelectorAll('.mcol').forEach((c, i) => c.classList.toggle('sel', i === selected));
  for (const k of knobs) {
    const u = k.get(), angle = ((-135 + 270 * u) * Math.PI) / 180, el = k.el!;
    const at = (a: number) => `${(24 * Math.sin(a)).toFixed(1)} ${(-24 * Math.cos(a)).toFixed(1)}`;
    el.querySelector('.kv')!.setAttribute('d', u > 0.005 ? `M${at((-135 * Math.PI) / 180)}A24 24 0 ${270 * u > 180 ? 1 : 0} 1 ${at(angle)}` : '');
    el.querySelector('.kp')!.setAttribute('transform', `rotate(${-135 + 270 * u})`);
    const text = k.text();
    el.querySelector('b')!.textContent = text;
    el.classList.toggle('na', text === '—');
    el.setAttribute('aria-valuetext', text);
  }
  document.querySelectorAll<HTMLElement>('[data-quirk]').forEach(b => {
    const on = b.dataset.quirk === math().quirk.kind;
    b.classList.toggle('go', on); b.setAttribute('aria-pressed', String(on));
  });
  $('mformula').textContent = formula();
  drawScreens();
}

/** Double tap (or double click) on the FX title shows and hides the panel. */
export function bindMath() {
  const title = $('fxtitle'), box = $('mathpanel');
  let last = 0;
  title.addEventListener('pointerup', () => {
    const now = performance.now();
    if (now - last < 450) {
      box.hidden = !box.hidden;
      if (!built) build();
      showMath();
      last = 0;
    } else last = now;
  });
  addEventListener('resize', showMath);
}
