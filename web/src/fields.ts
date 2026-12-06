// The per-element value fields, defined once. `pack()` (WASM layout), p-locks (notes.ts) and the element
// table (panels/sound.ts) all read this table, so a new per-element value is one entry here plus the Rust
// side (crates/kd-wasm reads the slot, crates/kd-engine uses it). Structural fields (method, shape kind,
// parameters, normalisation) are not here: they are packed explicitly and cannot be locked.
import type { Element } from './engine';
import { clamp } from './util';

export interface ElField {
  /** Lock key suffix (`"<element>:<key>"`) and display name. */
  key: string;
  label: string;
  /** Offset in the element's block of the WASM patch layout (crates/kd-wasm/src/lib.rs). */
  slot: number;
  lo: number; hi: number;
  /** Checkbox (0/1) or number input. */
  ui: 'check' | 'number';
  get(e: Element): number;
  set(e: Element, v: number): void;
  /** Drag rule for the number input: start value, pixels moved up, Shift held. */
  drag?(v0: number, dy: number, fine: boolean): number;
}

const lin = (lo: number, hi: number, digits = 2) => (v0: number, dy: number, fine: boolean) =>
  +clamp(v0 + (dy * (hi - lo)) / (fine ? 1000 : 200), lo, hi).toFixed(digits);
/** Multiplicative: 120 px = x2 (Shift: 600 px). */
const exp2 = (lo: number) => (v0: number, dy: number, fine: boolean) =>
  +Math.max(lo, v0 * Math.pow(2, (dy * (fine ? 0.2 : 1)) / 120)).toPrecision(4);

/** In element-table column order (the shape-kind select goes before `shape.amount`). */
export const FIELDS: ElField[] = [
  { key: 'enabled', label: 'on', slot: 0, lo: 0, hi: 1, ui: 'check', get: e => (e.enabled ? 1 : 0), set: (e, v) => { e.enabled = v !== 0; } },
  { key: 'gain', label: 'gain', slot: 2, lo: 0, hi: 64, ui: 'number', get: e => e.gain, set: (e, v) => { e.gain = v; }, drag: exp2(0) },
  { key: 'delay_ms', label: 'delay ms', slot: 3, lo: 0, hi: 2000, ui: 'number', get: e => e.delay_ms, set: (e, v) => { e.delay_ms = v; },
    drag: (v0, dy, fine) => +clamp(v0 + dy * 0.5 * (fine ? 0.2 : 1), 0, 2000).toFixed(2) },
  { key: 'dur_ms', label: 'dur ms', slot: 4, lo: 1, hi: 20000, ui: 'number', get: e => e.dur_ms, set: (e, v) => { e.dur_ms = v; }, drag: exp2(1) },
  { key: 'attack_ms', label: 'attack ms', slot: 38, lo: 0, hi: 5, ui: 'number', get: e => e.attack_ms ?? 0, set: (e, v) => { e.attack_ms = v; },
    drag: (v0, dy, fine) => +clamp(v0 + dy * 0.02 * (fine ? 0.2 : 1), 0, 5).toFixed(2) },
  { key: 'shape.amount', label: 'amt', slot: 40, lo: 0, hi: 1, ui: 'number', get: e => e.shape?.amount ?? 0,
    set: (e, v) => { e.shape = { kind: e.shape?.kind ?? 'off', amount: v }; }, drag: lin(0, 1) },
  { key: 'pan', label: 'pan', slot: 41, lo: -1, hi: 1, ui: 'number', get: e => e.pan ?? 0, set: (e, v) => { e.pan = v; }, drag: lin(-1, 1) },
  { key: 'width', label: 'width', slot: 42, lo: 0, hi: 1, ui: 'number', get: e => e.width ?? 0, set: (e, v) => { e.width = v; }, drag: lin(0, 1) },
];
export const fieldByKey = (key: string) => FIELDS.find(f => f.key === key);
