// Objective descriptors of one rendered hit, for the results sheet. Simplified JS versions of the
// kdeval metrics (experiments/kdeval/metrics.py): enough to sort and compare presets, not to fit.
import { fft } from './viz';

export interface Metrics {
  peak: number; rms: number;
  /** 10 % -> 90 % of the envelope peak, ms. */
  attack_ms: number;
  /** Spectral centroid of the first 300 ms, Hz. */
  centroid: number;
  /** Reverberation-style decay time from the Schroeder curve (-5 .. -25 dB, extrapolated), s. */
  t60: number;
  /** Lowest-partial pitch near the start (10-40 ms) and later (150-250 ms), Hz (0 = none found). */
  f_start: number; f_end: number;
}

export function analyse(x: Float32Array, sr: number): Metrics {
  let peak = 0, e2 = 0;
  for (const v of x) { peak = Math.max(peak, Math.abs(v)); e2 += v * v; }
  return {
    peak, rms: Math.sqrt(e2 / Math.max(1, x.length)),
    attack_ms: attack(x, sr), centroid: centroid(x, sr), t60: t60(x, sr),
    f_start: pitch(x, sr, 0.010, 0.040), f_end: pitch(x, sr, 0.150, 0.250),
  };
}

function envelope(x: Float32Array, sr: number): Float64Array {
  const a = Math.exp(-1 / (0.002 * sr)), out = new Float64Array(x.length);
  let e = 0;
  for (let i = 0; i < x.length; i++) { const v = Math.abs(x[i]); e = v > e ? v : a * e + (1 - a) * v; out[i] = e; }
  return out;
}
function attack(x: Float32Array, sr: number): number {
  const env = envelope(x, sr);
  let pk = 0, ipk = 0;
  env.forEach((v, i) => { if (v > pk) { pk = v; ipk = i; } });
  if (pk <= 0) return 0;
  const i10 = env.findIndex(v => v >= 0.1 * pk), i90 = env.findIndex(v => v >= 0.9 * pk);
  return (1000 * (Math.min(i90, ipk) - i10)) / sr;
}
function centroid(x: Float32Array, sr: number): number {
  const N = 1 << Math.min(15, Math.ceil(Math.log2(Math.max(256, Math.min(x.length, 0.3 * sr)))));
  const re = new Float64Array(N), im = new Float64Array(N);
  for (let i = 0; i < N && i < x.length; i++) re[i] = x[i] * (0.5 - 0.5 * Math.cos((2 * Math.PI * i) / N));
  fft(re, im);
  let num = 0, den = 0;
  for (let k = 1; k < N / 2; k++) { const m = Math.hypot(re[k], im[k]); num += m * (k * sr) / N; den += m; }
  return den > 0 ? num / den : 0;
}
function t60(x: Float32Array, sr: number): number {
  const sch = new Float64Array(x.length);
  let acc = 0;
  for (let i = x.length - 1; i >= 0; i--) { acc += x[i] * x[i]; sch[i] = acc; }
  if (acc <= 0) return 0;
  const db = (i: number) => 10 * Math.log10(sch[i] / acc + 1e-30);
  const i5 = sch.findIndex((_, i) => db(i) <= -5), i25 = sch.findIndex((_, i) => db(i) <= -25);
  if (i5 < 0 || i25 <= i5) return x.length / sr; // did not decay 25 dB inside the render
  return (3 * (i25 - i5)) / sr;
}
/** Autocorrelation pitch of a window, 25-1000 Hz; 0 if the window is silent or aperiodic. */
function pitch(x: Float32Array, sr: number, t0: number, t1: number): number {
  const a = Math.floor(t0 * sr), b = Math.min(x.length, Math.floor(t1 * sr));
  if (b - a < sr / 25) return 0;
  const w = x.subarray(a, b);
  let e0 = 0; for (const v of w) e0 += v * v;
  if (e0 < 1e-8) return 0;
  const lo = Math.floor(sr / 1000), hi = Math.min(Math.floor(sr / 25), w.length - 1);
  const r = (lag: number) => { let s = 0; for (let i = 0; i + lag < w.length; i++) s += w[i] * w[i + lag]; return s / (w.length - lag); };
  // local maxima of the autocorrelation; take the first one close to the highest (avoids picking a
  // multiple of the period)
  const peaks: [number, number][] = [];
  let prev = r(lo - 1), cur = r(lo);
  for (let lag = lo; lag < hi; lag++) {
    const next = r(lag + 1);
    if (cur > prev && cur >= next) peaks.push([lag, cur]);
    prev = cur; cur = next;
  }
  const best = Math.max(0, ...peaks.map(p => p[1]));
  const bestLag = peaks.find(p => p[1] >= 0.85 * best)?.[0] ?? 0;
  if (!bestLag || best < 0.3 * (e0 / w.length)) return 0;
  return sr / bestLag;
}
