// Every preset must render finite, audible, non-clipping audio through the WASM engine.
import fs from 'node:fs';
const root = new URL('../../', import.meta.url);
const spec = JSON.parse(fs.readFileSync(new URL('spec/methods.json', root)));
const { presets } = JSON.parse(fs.readFileSync(new URL('web/public/presets.json', root)));
const names = Object.keys(spec.methods);
const { instance } = await WebAssembly.instantiate(fs.readFileSync(new URL('target/wasm32-unknown-unknown/release/kd_wasm.wasm', root)), {});
const x = instance.exports; x.kd_init(48000);
let bad = 0;
for (const p of presets) {
  const a = new Float64Array(x.memory.buffer, x.kd_patch_ptr(), x.kd_patch_len()); a.fill(0);
  p.patch.forEach((e, i) => { a.set([e.enabled ? 1 : 0, names.indexOf(e.method), e.gain, e.delay_ms, e.dur_ms, ...e.params], i * 39); a[i * 39 + 38] = e.attack_ms ?? 0; });
  x.kd_commit_patch(); x.kd_set_master(p.master);
  while (x.kd_active_voices()) x.kd_process(4096);
  x.kd_trigger(0.9);
  let peak = 0, finite = true, e2 = 0;
  for (let k = 0; k < 24; k++) { x.kd_process(4096); for (const v of new Float32Array(x.memory.buffer, x.kd_out_ptr(), 4096)) { if (!Number.isFinite(v)) finite = false; peak = Math.max(peak, Math.abs(v)); e2 += v * v; } }
  const ok = finite && peak > 0.05 && peak <= 1.0;
  if (!ok) bad++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${p.name.padEnd(36)} peak ${peak.toFixed(3)} rms ${Math.sqrt(e2 / (24 * 4096)).toFixed(3)}`);
}
console.log(`${presets.length} presets, ${bad} bad`); process.exit(bad ? 1 : 0);
