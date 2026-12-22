// Modulation on the tine voice (mod table, note variation, ghost notes, step locks): every setting of the
// method can be moved, the moves are heard in the engine, and they never add or remove the damper.
import { build } from 'esbuild';
import os from 'node:os'; import path from 'node:path'; import fs from 'node:fs';
const out = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'kdtine-')), 'm.mjs');
fs.writeFileSync(out.replace('m.mjs', 'in.ts'), ['mods', 'notes', 'engine']
  .map(f => `export * from '${new URL(`../src/${f}.ts`, import.meta.url).pathname}';`).join('\n'));
await build({ entryPoints: [out.replace('m.mjs', 'in.ts')], bundle: true, format: 'esm', outfile: out, logLevel: 'error' });
const m = await import(out);
const spec = JSON.parse(fs.readFileSync(new URL('../../spec/methods.json', import.meta.url)));
const wasm = fs.readFileSync(new URL('../../target/wasm32-unknown-unknown/release/kd_wasm.wasm', import.meta.url));
const { presets } = JSON.parse(fs.readFileSync(new URL('../public/presets.json', import.meta.url)));
const fail = []; const check = (n, c, i) => { if (!c) fail.push(`${n}: ${JSON.stringify(i)}`); else console.log('ok  ', n); };

const engine = await m.Offline.create(wasm, 48000);
const render = sound => engine.renderMany(spec, [sound], m.defaultBus(), 0.5, 0.8, 0.5).l;
const differ = (a, b) => a.some((v, i) => Math.abs(v - b[i]) > 1e-3);
const sound = name => ({ patch: presets.find(p => p.name === name).patch, beater: m.defaultBeater(), choke: 0 });
const names = spec.methods.tine.map(p => p.name), at = n => names.indexOf(n);
const piano = sound('Velour · suitcase'), drum = sound('Tine · kick');

// each sound setting of the tine, moved by the mod knob, changes what is heard
// (release_ms acts on key release, vel_sens only away from the nominal velocity 0.8)
const silent = ['release_ms', 'vel_sens', 'click_ms', 'drop_ms'];
const unheard = names.filter(n => !silent.includes(n)).filter(n => {
  const p = spec.methods.tine[at(n)], v = piano.patch[0].params[at(n)];
  const depth = m.toUnit(p, v) > 0.5 ? -0.4 : 0.4;
  const patch = m.applyMods(spec, piano.patch, [{ el: 0, target: n, depth, curve: 'lin' }], 1);
  return !differ(render(piano), render({ ...piano, patch }));
});
check('mod table moves every tine setting', !unheard.length, unheard);

const release = s => s.patch[0].params[at('release_ms')];
const down = [{ el: 0, target: 'release_ms', depth: -1, curve: 'lin' }], up = [{ ...down[0], depth: 1 }];
check('mod keeps the damper', m.applyMods(spec, piano.patch, down, 1)[0].params[at('release_ms')] >= 20, 0);
check('mod adds no damper to a drum', m.applyMods(spec, drum.patch, up, 1)[0].params[at('release_ms')] === 0, 0);
const notes = Array.from({ length: 48 }, (_, i) => i - 24);
const vary = (s, n) => m.aphexVary(spec, s, n, { on: true, seed: 3, depth: 1, beaters: true });
check('variation keeps the damper', notes.every(n => release(vary(piano, n)) >= 20), 0);
check('variation and ghost add no damper to a drum', notes.every(n => release(vary(drum, n)) === 0 && release(m.ghost(spec, drum, n)) === 0), 0);
check('variation is heard', differ(render(piano), render(vary(piano, 5))), 0);
check('a step lock on a tine setting is heard', differ(render(piano), render(m.applyLocks(spec, piano, { '0:offset': 1.2 }))), 0);

// the organ: its settings move with the mod table, and it is a held sound like the tine
const organ = sound('Amber · velvet mask'), oNames = spec.methods.organ.map(p => p.name);
const bar = m.applyMods(spec, organ.patch, [{ el: 0, target: 'b4', depth: 0.6, curve: 'lin' }], 1);
check('mod table moves an organ drawbar', differ(render(organ), render({ ...organ, patch: bar })), 0);
check('the organ is a held sound', m.damped(spec, organ.patch) && !m.damped(spec, drum.patch), 0);

console.log(`${fail.length} failed`, fail); process.exit(fail.length ? 1 : 0);
