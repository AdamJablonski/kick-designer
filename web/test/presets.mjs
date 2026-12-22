// Every preset must render finite, audible, non-clipping audio through the WASM engine.
import fs from 'node:fs';
const root = new URL('../../', import.meta.url);
const spec = JSON.parse(fs.readFileSync(new URL('spec/methods.json', root)));
const { presets } = JSON.parse(fs.readFileSync(new URL('web/public/presets.json', root)));
const names = Object.keys(spec.methods);
const { instance } = await WebAssembly.instantiate(fs.readFileSync(new URL('target/wasm32-unknown-unknown/release/kd_wasm.wasm', root)), {});
const x = instance.exports; x.kd_init(48000);
let bad = 0;
const bright = {};
for (const p of presets) {
  const a = new Float64Array(x.memory.buffer, x.kd_patch_ptr(), x.kd_patch_len()); a.fill(0);
  // layout (crates/kd-wasm): [enabled, method, gain, delay, dur, params[32], norm, attack, shape kind, shape amount, pan, width] x 10, then 19 globals (granular left at zero = off)
  const S = 43, SHAPES = ['off', 'fold', 'crush', 'decimate', 'asym'];
  p.patch.forEach((e, i) => {
    a.set([e.enabled ? 1 : 0, names.indexOf(e.method), e.gain, e.delay_ms, e.dur_ms, ...e.params], i * S);
    a.set([0, e.attack_ms ?? 0, Math.max(0, SHAPES.indexOf(e.shape?.kind ?? 'off')), e.shape?.amount ?? 0, e.pan ?? 0], i * S + 37);
  });
  const B = ['none', 'felt', 'metal ball', 'plastic', 'wood stick', 'brush'];
  const bt = { kind: 'none', hardness: 0.5, layer: 0.25, tone: 1, ...(p.beater ?? {}) };
  if (B.indexOf(bt.kind) < 0) { console.log('FAIL unknown beater', p.name, bt.kind); bad++; }
  const R = ['off', 'room', 'hall', 'plate'];
  const rv = { kind: 'hall', time: 4, mix: 0.04, damp: 0.4, ...(p.reverb ?? {}) };
  a.set([B.indexOf(bt.kind), bt.hardness, bt.layer, bt.tone, R.indexOf(rv.kind), rv.time, rv.mix, rv.damp, p.choke ?? 0, 0, 0], 10 * S);
  x.kd_commit_patch(); x.kd_set_master(p.master);
  while (x.kd_active_voices()) x.kd_process(4096);
  x.kd_trigger(0.9);
  let peak = 0, finite = true, e2 = 0, d2 = 0, prev = 0;
  for (let k = 0; k < 24; k++) { x.kd_process(4096); for (const v of new Float32Array(x.memory.buffer, x.kd_out_ptr(), 4096)) { if (!Number.isFinite(v)) finite = false; d2 += (v - prev) ** 2; prev = v; peak = Math.max(peak, Math.abs(v)); e2 += v * v; } }
  bright[p.name] = d2 / e2;
  const ok = finite && peak > 0.05 && peak <= 1.0;
  if (!ok) bad++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${p.name.padEnd(36)} peak ${peak.toFixed(3)} rms ${Math.sqrt(e2 / (24 * 4096)).toFixed(3)}`);
}
// the same tom struck with different beaters: felt dullest, metal ball brightest (brush is noise, so not ordered)
const t = n => bright['Tom · ' + n];
const mono = t('felt mallet') < Math.min(t('wood stick'), t('plastic tip'), t('metal ball'))
  && t('metal ball') > Math.max(t('wood stick'), t('plastic tip'));
console.log('beater brightness', ['felt mallet', 'brush', 'wood stick', 'plastic tip', 'metal ball'].map(n => `${n} ${t(n).toFixed(4)}`).join(' | '), mono ? 'ok' : 'FAIL');
if (!mono) bad++;
console.log(`${presets.length} presets, ${bad} bad`); process.exit(bad ? 1 : 0);
