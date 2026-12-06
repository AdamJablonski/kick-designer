// Renders each golden case through the WASM engine and compares to the Python reference.
import fs from 'node:fs';
const root = new URL('../../', import.meta.url);
const wasmPath = process.argv[2] ?? new URL('target/wasm32-unknown-unknown/release/kd_wasm.wasm', root);
const golden = JSON.parse(fs.readFileSync(new URL('spec/golden.json', root), 'utf8'));
const { instance } = await WebAssembly.instantiate(fs.readFileSync(wasmPath), {});
const x = instance.exports;
const names = Object.keys(golden.methods);
const G = 0.003; // small gain keeps tanh in its linear region
x.kd_init(golden.sr);
x.kd_set_master(1.0);
let failed = 0;
for (const [mi, name] of names.entries()) {
  golden.methods[name].cases.forEach((c, ci) => {
    const patch = new Float64Array(x.memory.buffer, x.kd_patch_ptr(), x.kd_patch_len());
    patch.fill(0);
    patch.set([1, mi, G, 0, 1000], 0);
    patch.set(c.params, 5);
    x.kd_commit_patch();
    x.kd_trigger(1.0);
    x.kd_process(256);
    const out = new Float32Array(x.memory.buffer, x.kd_out_ptr(), 256);
    let err = 0;
    for (let i = 0; i < 256; i++) err = Math.max(err, Math.abs(out[i] / G - c.head[i]));
    const ok = err < 2e-3;
    if (!ok) failed++;
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name.padEnd(11)} case ${ci} head err ${err.toExponential(2)}`);
    for (let k = 0; k < 400 && x.kd_active_voices(); k++) x.kd_process(4096); // drain
  });
}
console.log(`wasm size ${fs.statSync(wasmPath).size} bytes; ${failed} failures`);
process.exit(failed ? 1 : 0);
