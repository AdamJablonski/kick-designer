// Submarine console skin, for the browser lab and the plugin's editor (the MPC draws its own screens). It only decorates the existing DOM: every control stays the same
// element with the same listeners, so audio, MIDI and patch logic are untouched.
import '@fontsource/oswald/latin-500.css';
import '@fontsource/share-tech-mono/latin-400.css';
import './submarine.css';
import { setModKnob, setWheelKnob } from '../panels/mods';
import { perFrame } from '../ui';
import { fft } from '../viz';

const $ = (id: string) => document.getElementById(id)!;
const el = (html: string) => { const t = document.createElement('template'); t.innerHTML = html.trim(); return t.content.firstChild as HTMLElement; };

/** Call `show` whenever the app or the user changes a field's value. */
function watch(inp: HTMLInputElement | HTMLSelectElement, show: () => void) {
  const proto = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(inp), 'value')!;
  Object.defineProperty(inp, 'value', { get: () => proto.get!.call(inp), set: v => { proto.set!.call(inp, v); show(); } });
  inp.addEventListener('change', show); inp.addEventListener('input', show);
  new MutationObserver(show).observe(inp, { attributes: true, attributeFilter: ['disabled'] });
  show();
}

/** A fader: drag or click along the track. Travel is linear in the value except `curve` (position = fraction^(1/curve)). */
function fader(lo: number, hi: number, step: number, get: () => number, set: (v: number) => void, vertical = false, curve = 1) {
  const f = el(`<span class="fader${vertical ? ' v' : ''}" tabindex="0" role="slider" aria-valuemin="${lo}" aria-valuemax="${hi}"><i></i><b></b></span>`);
  const digits = (String(step).split('.')[1] ?? '').length;
  const put = (v: number) => set(+Math.min(hi, Math.max(lo, Math.round(v / step) * step)).toFixed(digits));
  const from = (e: PointerEvent) => {
    const r = f.getBoundingClientRect();
    const u = vertical ? (r.bottom - 7 - e.clientY) / (r.height - 14) : (e.clientX - r.left - 7) / (r.width - 14);
    put(lo + (hi - lo) * Math.pow(Math.min(1, Math.max(0, u)), curve));
  };
  const drag = perFrame(from);
  f.addEventListener('pointerdown', e => { e.preventDefault(); f.setPointerCapture(e.pointerId); f.focus(); from(e); });
  f.addEventListener('pointermove', e => { if (f.hasPointerCapture(e.pointerId)) drag(e); });
  for (const t of ['pointerup', 'pointercancel']) f.addEventListener(t, () => drag.flush());
  f.addEventListener('click', e => e.preventDefault());
  f.addEventListener('keydown', e => {
    const d = ({ ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1 } as Record<string, number>)[e.key];
    if (d) { e.preventDefault(); e.stopPropagation(); put(get() + d * step); }
  });
  const show = () => {
    f.style.setProperty('--p', String(Math.pow(Math.min(1, Math.max(0, (get() - lo) / (hi - lo))), 1 / curve)));
    f.setAttribute('aria-valuenow', String(get()));
  };
  return { f, show };
}

/** Wrap a label's leading words so they can sit in their own column. */
function caption(label: HTMLElement) {
  const n = label.firstChild;
  if (n && n.nodeType === 3) { const s = el('<span class="nm"></span>'); s.textContent = n.textContent!.trim(); n.replaceWith(s); }
}

/** A fader in front of a number field. */
function slide(id: string, vertical = false) {
  const inp = $(id) as HTMLInputElement, label = inp.closest('label')!;
  caption(label); label.classList.add('kd-s'); if (vertical) label.classList.add('v');
  const x = fader(+inp.min, +inp.max, +inp.step || 0.01, () => +inp.value,
    v => { inp.value = String(v); inp.dispatchEvent(new Event('change')); }, vertical, id === 'rvmix' ? 2 : 1);
  x.f.setAttribute('aria-label', label.querySelector('.nm')?.textContent ?? id);
  label.insertBefore(x.f, inp);
  watch(inp, x.show);
}

/** A row of lamp keys standing in for a select or a small whole-number field. */
function positions(id: string) {
  const src = $(id) as HTMLInputElement | HTMLSelectElement;
  const opts = src instanceof HTMLSelectElement ? Array.from(src.options).map(o => [o.value, o.text])
    : Array.from({ length: +src.max - +src.min + 1 }, (_, i) => [String(+src.min + i), String(+src.min + i)]);
  const bank = el('<span class="pos" role="radiogroup"></span>');
  for (const [v, t] of opts) {
    const b = el('<button type="button" role="radio"></button>') as HTMLButtonElement;
    b.textContent = t; b.dataset.v = v;
    b.addEventListener('click', e => { e.preventDefault(); src.value = v; src.dispatchEvent(new Event('change', { bubbles: true })); });
    bank.appendChild(b);
  }
  const label = src.closest('label');
  if (label) { caption(label); label.classList.add('kd-p'); }
  src.after(bank); src.classList.add('kd-hidden'); src.tabIndex = -1;
  watch(src, () => bank.querySelectorAll('button').forEach(b => {
    const on = b.dataset.v === src.value; b.classList.toggle('on', on); b.setAttribute('aria-checked', String(on)); b.disabled = src.disabled;
  }));
}

// ---- textures: generated once ----------------------------------------------------------------
function noise(w: number, h: number, sx: number, alpha: number) {
  const c = document.createElement('canvas'); c.width = w; c.height = h;
  const g = c.getContext('2d')!;
  for (let y = 0; y < h; y++) for (let x = sx > 1 ? -Math.floor(Math.random() * sx) : 0; x < w; x += sx) {
    const v = Math.random(); g.fillStyle = v > 0.5 ? `rgba(255,255,255,${(v - 0.5) * alpha})` : `rgba(0,0,0,${(0.5 - v) * alpha * 2})`;
    g.fillRect(x, y, sx, 1);
  }
  return `url(${c.toDataURL()})`;
}
document.documentElement.style.setProperty('--brushed', noise(1024, 256, 256, 0.09));
document.documentElement.style.setProperty('--grain', noise(128, 128, 1, 0.16));

// ---- bridge: sonar, sea floor, scopes, gauge, throttles ---------------------------------------
const station = el(`<section class="wide" id="station">
<div class="bay"><h2>Active sonar</h2><div class="scope"><canvas></canvas><div class="sweep"></div><div class="ping"></div></div></div>
<div class="bay grow"><h2>Sea floor · 3D spectrum</h2><div class="crt"><canvas id="floor"></canvas></div></div>
<div class="bay grow" id="traces"><h2>Waveform · spectrogram</h2></div>
<div class="bay gauge"><h2>Hull pressure</h2><svg viewBox="0 0 200 130"></svg>
<label class="lamp"><input type="checkbox" id="calm"> still water</label></div>
<div class="bay console" id="console"></div></section>`);
document.querySelector('main')!.prepend(station);

for (const id of ['wave', 'spec']) {
  const c = $(id), w = el('<div class="crt"></div>');
  c.previousElementSibling?.remove(); w.appendChild(c); $('traces').appendChild(w);
}
const con = $('console');
con.appendChild($('hit')); $('hit').textContent = 'Fire';
for (const id of ['master', 'vel']) { con.appendChild($(id).closest('label')!); slide(id); }
const keys = el('<div class="keys"></div>'); con.appendChild(keys);
for (const id of ['oct', 'pscale']) keys.appendChild($(id).closest('label')!);
positions('oct'); slide('pscale');
$('tnnote').closest('label')!.appendChild($('tnname'));
for (const id of ['bpm', 'swing', 'apdepth', 'gramt', 'grsize', 'grdens', 'grspray', 'grjit', 'grrev', 'groct',
  'tnamt', 'tnnote', 'tnring', 'rvtime', 'rvmix', 'rvdamp', 'duck', 'bhard', 'blayer', 'btone', 'nmod', 'dmod', 'bdepth']) slide(id);
for (const id of ['choke', 'bnk', 'beater', 'fxtarget', 'steal']) positions(id);
queueMicrotask(() => positions('rvkind'));

// the two big knobs become centre-zero levers
for (const [svg, name, set] of [['knob', 'mod', setModKnob], ['bknob', 'wheel', setWheelKnob]] as const) {
  const s = $(svg), get = () => +s.getAttribute('aria-valuenow')!;
  const x = fader(-1, 1, 0.01, get, set);
  const row = el(`<div class="lever"><span class="nm">${name}</span><span class="nm">−1</span><span class="nm">+1</span><output></output></div>`);
  x.f.title = s.getAttribute('title') ?? '';
  x.f.setAttribute('aria-label', s.getAttribute('aria-label')!);
  row.insertBefore(x.f, row.children[2]);
  s.parentElement!.prepend(row); s.classList.add('kd-hidden'); s.setAttribute('tabindex', '-1');
  // as on the knob it replaces: double click or Home centres, the wheel nudges
  x.f.addEventListener('dblclick', () => set(0));
  x.f.addEventListener('keydown', e => { if (e.key === 'Home') set(0); });
  x.f.addEventListener('wheel', e => { e.preventDefault(); set(get() - Math.sign(e.deltaY) * (e.shiftKey ? 0.01 : 0.05)); }, { passive: false });
  const show = () => { x.show(); row.querySelector('output')!.textContent = get().toFixed(2); };
  new MutationObserver(show).observe(s, { attributes: true, attributeFilter: ['aria-valuenow'] });
  show();
}

// the sample-math knobs (built on first opening) read their position from the hidden needle
new MutationObserver(list => {
  for (const m of list) {
    const k = (m.target as Element).closest?.('.mknob') as HTMLElement | null;
    const a = /rotate\((-?[\d.]+)/.exec(k?.querySelector('.kp')?.getAttribute('transform') ?? '');
    if (k && a) k.style.setProperty('--p', String((+a[1] + 135) / 270));
  }
}).observe($('mathpanel'), { subtree: true, attributes: true, attributeFilter: ['transform'] });

// ---- gauge ---------------------------------------------------------------------------------------
const gsvg = station.querySelector('.gauge svg')!;
const ang = (db: number) => -60 + 120 * Math.min(1, Math.max(0, (db + 48) / 54)); // -48 .. +6 dB
const pt = (a: number, r: number) => [100 + r * Math.sin(a * Math.PI / 180), 105 - r * Math.cos(a * Math.PI / 180)];
let face = '<rect x="2" y="2" width="196" height="126" rx="14" fill="#2a353a" stroke="#6b7d84" stroke-width="3"/><rect x="11" y="11" width="178" height="108" rx="8" fill="#e8dfc4"/>';
for (const db of [-48, -36, -24, -12, -6, 0, 6]) {
  const a = ang(db), [x1, y1] = pt(a, 70), [x2, y2] = pt(a, 78), [tx, ty] = pt(a, 87);
  face += `<line x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}" stroke="${db >= 0 ? '#c22' : '#222'}" stroke-width="2"/><text x="${tx}" y="${ty + 3}" font-size="8" text-anchor="middle" fill="${db >= 0 ? '#c22' : '#222'}">${db}</text>`;
}
const [ax, ay] = pt(ang(0), 70), [bx, by] = pt(ang(6), 70);
face += `<path d="M${ax} ${ay}A70 70 0 0 1 ${bx} ${by}" fill="none" stroke="#c22" stroke-width="5"/>
<text x="100" y="82" text-anchor="middle" font-size="9" fill="#444" letter-spacing="2">dB PEAK</text>
<line class="needle" x1="100" y1="105" x2="100" y2="30" stroke="#8a1408" stroke-width="2.5"/><circle cx="100" cy="105" r="9" fill="#222" stroke="#999"/>`;
gsvg.innerHTML = face;
const needle = gsvg.querySelector<SVGLineElement>('.needle')!;
const level = () => {
  const db = parseFloat($('peaktxt').textContent!.replace('CLIP ', ''));
  needle.style.transform = `rotate(${Number.isFinite(db) ? ang(db) : -60}deg)`;
};
new MutationObserver(level).observe($('peaktxt'), { childList: true, characterData: true, subtree: true });
level();

// ---- sonar ---------------------------------------------------------------------------------------
// The scope shows the current sound: one turn clockwise from 12 o'clock is 0.4 s, distance is level.
const scope = station.querySelector<HTMLCanvasElement>('canvas')!, ping = station.querySelector<HTMLElement>('.ping')!;
let samples: Float32Array | null = null;
function draw() {
  const s = 460, c = s / 2, g = scope.getContext('2d')!;
  scope.width = scope.height = s;
  g.strokeStyle = '#5ff2c230'; g.lineWidth = 1;
  for (let r = 1; r <= 4; r++) { g.beginPath(); g.arc(c, c, r * c / 4.2, 0, 7); g.stroke(); }
  for (let a = 0; a < 12; a++) { g.beginPath(); g.moveTo(c, c); g.lineTo(c + c * Math.cos(a * Math.PI / 6), c + c * Math.sin(a * Math.PI / 6)); g.stroke(); }
  if (!samples) return;
  const N = 360, per = Math.floor(samples.length / N), env: number[] = [];
  for (let i = 0; i < N; i++) { let m = 0; for (let k = 0; k < per; k++) m = Math.max(m, Math.abs(samples[i * per + k])); env.push(m); }
  g.beginPath();
  env.forEach((v, i) => {
    const a = i / N * 2 * Math.PI - Math.PI / 2, r = 14 + Math.sqrt(Math.min(1, v)) * (c - 34);
    g.lineTo(c + r * Math.cos(a), c + r * Math.sin(a));
  });
  g.closePath(); g.fillStyle = '#5ff2c238'; g.strokeStyle = '#8dffd8'; g.lineWidth = 2; g.fill(); g.stroke();
}
// ---- sea floor: the sound's spectrum over time as a 3D landscape, newest ridge at the back ----
const floor = $('floor') as HTMLCanvasElement;
const strips = new Map<string, HTMLCanvasElement>();
/** A ridge's fill, top to bottom, painted once: Safari is slow at painting gradients over and over. */
function strip(row: number, z: number, peak: number) {
  const step = Math.round(peak * 24), key = `${row} ${step}`;
  let c = strips.get(key);
  if (!c) {
    c = document.createElement('canvas'); c.width = 1; c.height = 64;
    const g = c.getContext('2d')!, fill = g.createLinearGradient(0, 0, 0, 64);
    fill.addColorStop(0, `hsl(${160 - 130 * step / 24},80%,${22 + 22 * z}%)`); fill.addColorStop(1, '#03181c');
    g.fillStyle = fill; g.fillRect(0, 0, 1, 64);
    strips.set(key, c);
  }
  return c;
}
function drawFloor(s: Float32Array) {
  const W = (floor.width = 560), H = (floor.height = 300), g = floor.getContext('2d')!;
  const N = 512, R = 34, B = 72, re = new Float64Array(N), im = new Float64Array(N);
  const sky = g.createLinearGradient(0, 0, 0, H); sky.addColorStop(0, '#02090c'); sky.addColorStop(1, '#063036');
  g.fillStyle = sky; g.fillRect(0, 0, W, H);
  for (let r = 0; r < R; r++) {
    // back row = start of the hit, front row = the tail
    const at = Math.floor(r / R * Math.max(0, s.length - N));
    for (let i = 0; i < N; i++) { re[i] = (s[at + i] ?? 0) * (0.5 - 0.5 * Math.cos(2 * Math.PI * i / N)); im[i] = 0; }
    fft(re, im);
    const z = r / (R - 1), sc = 0.62 + 0.38 * z, base = 92 + 196 * z, half = W * 0.47 * sc;
    const pts: [number, number, number][] = [];
    for (let b = 0; b < B; b++) {
      const k = 1 + Math.pow(b / (B - 1), 2) * 90, i = Math.floor(k), t = k - i;
      const mag = Math.hypot(re[i], im[i]) * (1 - t) + Math.hypot(re[i + 1], im[i + 1]) * t;
      const v = Math.max(0, Math.min(1, (20 * Math.log10(mag / N * 4 + 1e-9) + 66) / 60));
      pts.push([W / 2 - half + 2 * half * b / (B - 1), base - v * 92 * sc, v]);
    }
    g.beginPath(); g.moveTo(pts[0][0], base + 6);
    for (const p of pts) g.lineTo(p[0], p[1]);
    g.lineTo(pts[B - 1][0], base + 6); g.closePath();
    const peak = Math.max(...pts.map(p => p[2]));
    const top = base - 92 * sc;
    g.save(); g.clip();
    g.drawImage(strip(r, z, peak), W / 2 - half, top, 2 * half, base - top);
    g.fillStyle = '#03181c'; g.fillRect(W / 2 - half, base, 2 * half, 6); // below the gradient's end
    g.restore();
    g.strokeStyle = `rgba(140,255,215,${0.15 + 0.6 * z})`; g.lineWidth = 1;
    g.beginPath(); for (const p of pts) g.lineTo(p[0], p[1]); g.stroke();
  }
}
$('wave').addEventListener('kdwave', e => { samples = (e as CustomEvent<Float32Array>).detail; draw(); drawFloor(samples); });
const sweep = station.querySelector<HTMLElement>('.sweep')!;
const fire = () => {
  if (ping.getAnimations().length) return; // one sweep at a time: a roll must not restart it on every hit
  for (const e of [ping, sweep]) { e.classList.remove('go'); void e.offsetWidth; e.classList.add('go'); }
};
$('hit').addEventListener('click', fire);
new MutationObserver(fire).observe($('status'), { childList: true });
($('calm') as HTMLInputElement).addEventListener('change', e => document.body.classList.toggle('calm', (e.target as HTMLInputElement).checked));
draw();
