// Writes what the lab's own note logic produces, so crates/kd-mpc (its Rust port for the MPC) can be
// checked against it:  node test/mpc_fixtures.mjs   (from web/)
import { build } from 'esbuild';
import { readFileSync, writeFileSync } from 'node:fs';

const src = `
export { pack, defaultBus } from './src/engine';
export { transpose, aphexVary, ghost, morphSound } from './src/notes';
export { randomMods, applyMods, randomWheel, applyWheel } from './src/mods';
`;
const out = await build({ stdin: { contents: src, resolveDir: '.', loader: 'ts' }, bundle: true, format: 'esm', write: false, platform: 'node' });
const lab = await import('data:text/javascript;base64,' + Buffer.from(out.outputFiles[0].text).toString('base64'));
const spec = JSON.parse(readFileSync('../spec/methods.json', 'utf8'));
const presets = JSON.parse(readFileSync('public/presets.json', 'utf8')).presets;

const sound = p => ({
  patch: p.patch.map(e => ({ ...e, params: [...e.params], attack_ms: e.attack_ms ?? 0 })),
  beater: { kind: 'none', hardness: 0.5, layer: 0.25, tone: 1, ...(p.beater ?? {}) },
  choke: p.choke ?? 0,
});
const bus = lab.defaultBus();
// the first ten-element slots only; bus globals are left out of the comparison
const pack = s => Array.from(lab.pack(spec, s, bus));

const cases = [];
const tine = presets.findIndex(p => p.patch.some(e => e.method === 'tine'));
for (const i of [0, 7, 23, 51, 88, 120, 160, tine]) {
  const base = sound(presets[i]);
  const t = { ...base, patch: lab.transpose(spec, base.patch, 7, 1) };
  cases.push({ preset: i, op: 'transpose', note: 7, out: pack(t) });
  cases.push({ preset: i, op: 'aphex', note: 5, out: pack(lab.aphexVary(spec, base, 5, { on: true, seed: 42, depth: 0.5, beaters: true })) });
  cases.push({ preset: i, op: 'ghost', note: -3, out: pack(lab.ghost(spec, base, -3)) });
  const mods = lab.randomMods(spec, base.patch, 6, 0.5, 1234);
  cases.push({ preset: i, op: 'mods', note: 0, out: pack({ ...base, patch: lab.applyMods(spec, base.patch, mods, 0.6) }) });
  const wheel = lab.randomWheel(3, 0.5, 99);
  cases.push({ preset: i, op: 'wheel', note: 0, out: pack({ ...base, beater: lab.applyWheel(base.beater, wheel, -0.7) }) });
  const other = lab.aphexVary(spec, base, 9, { on: true, seed: 7, depth: 0.4, beaters: true });
  cases.push({ preset: i, op: 'morph', note: 9, out: pack(lab.morphSound(spec, base, other, 0.3)) });
}
writeFileSync('../crates/kd-mpc/tests/lab_fixtures.json', JSON.stringify(cases));
console.log(cases.length, 'cases');
