// Small DOM helpers shared by every panel. No lab state lives here. Pure helpers live in util.ts.
import { clamp, num } from './util';
export { clamp, num, rng } from './util';

export const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
export function cell(td: HTMLElement, el: HTMLElement) { td.appendChild(el); return td; }
export const status = (s: string) => ($('status').textContent = s);


/** Drag vertically over a number input to change it (up = more; Shift = fine). A plain click still edits. */
/** For drags: run `f` with the latest arguments at most once per screen frame. The pointer reports much
 *  faster than a change can be applied to a heavy sound, and queued changes would pile up as lag.
 *  `flush` applies what is pending at once (at the end of the drag). */
export function perFrame<A extends unknown[]>(f: (...a: A) => void) {
  let next: A | null = null, id = 0;
  const flush = () => {
    cancelAnimationFrame(id); id = 0;
    const a = next; next = null;
    if (a) f(...a);
  };
  const run = (...a: A) => { next = a; id ||= requestAnimationFrame(flush); };
  return Object.assign(run, { flush });
}

export function attachDrag(inp: HTMLInputElement, adjust: (v0: number, dy: number, fine: boolean) => number) {
  inp.addEventListener('pointerdown', e => {
    if (e.button !== 0) return;
    const y0 = e.clientY, v0 = parseFloat(inp.value);
    let active = false;
    const apply = perFrame((v: number) => { inp.value = String(v); inp.dispatchEvent(new Event('change')); });
    const move = (m: PointerEvent) => {
      const dy = y0 - m.clientY;
      if (!active) {
        if (Math.abs(dy) < 4) return;
        active = true; document.body.classList.add('dragging'); inp.blur(); getSelection()?.removeAllRanges();
      }
      m.preventDefault();
      const v = adjust(Number.isFinite(v0) ? v0 : 0, dy, m.shiftKey);
      if (Number.isFinite(v)) apply(v);
    };
    const up = () => {
      apply.flush();
      removeEventListener('pointermove', move); removeEventListener('pointerup', up);
      document.body.classList.remove('dragging');
    };
    addEventListener('pointermove', move); addEventListener('pointerup', up);
  });
}

/** A number input bound to a getter/setter, with drag. `fmt` formats the shown value. */
export function numberField(inp: HTMLInputElement, get: () => number, set: (v: number) => void,
  drag: (v0: number, dy: number, fine: boolean) => number, fmt: (v: number) => string = String) {
  inp.value = fmt(get());
  inp.onchange = () => { set(num(inp.value, get())); inp.value = fmt(get()); };
  attachDrag(inp, drag);
}

/** Linear drag in [lo, hi]: 200 px for the full range (1000 px with Shift). */
export const linDrag = (lo: number, hi: number, digits = 3) => (v0: number, dy: number, fine: boolean) =>
  +clamp(v0 + (dy * (hi - lo)) / (fine ? 1000 : 200), lo, hi).toFixed(digits);

/** Big rotary control, -1..1: drag up/down, wheel, arrow keys (Shift = fine), double-click or Home = 0. */
export function makeKnob(svgId: string, needleId: string, valId: string, on: (v: number) => void) {
  let v = 0;
  const kn = $(svgId);
  const set = (x: number) => {
    v = clamp(x, -1, 1);
    $(needleId).setAttribute('transform', `rotate(${v * 135})`);
    $(valId).textContent = v.toFixed(2); kn.setAttribute('aria-valuenow', v.toFixed(2));
    on(v);
  };
  let drag: { y: number; v: number } | null = null;
  const dragTo = perFrame(set);
  kn.onpointerdown = e => { kn.setPointerCapture(e.pointerId); drag = { y: e.clientY, v }; kn.focus(); };
  kn.onpointermove = e => { if (drag) dragTo(drag.v + (drag.y - e.clientY) / (e.shiftKey ? 800 : 160)); };
  kn.onpointerup = () => { dragTo.flush(); drag = null; };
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

export function download(blob: Blob, name: string) {
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob); a.download = name; a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 5000);
}
export const downloadJson = (obj: unknown, name: string) =>
  download(new Blob([JSON.stringify(obj, null, 1)], { type: 'application/json' }), name);
/** Ask for a JSON file and hand its parsed content to `on`. */
export function pickJson(on: (j: any) => void) {
  const f = document.createElement('input'); f.type = 'file'; f.accept = '.json';
  f.onchange = async () => { try { on(JSON.parse(await f.files![0].text())); } catch (e) { status('could not load: ' + e); } };
  f.click();
}
/** File-name-safe version of a label. */
export const safeName = (s: string) => s.replace(/[^\w.-]+/g, '_');
