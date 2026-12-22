// LFO elements: an osc element that is not heard and drives mod table rows while the sound plays.
import { build } from 'esbuild';
import os from 'node:os'; import path from 'node:path'; import fs from 'node:fs';
const out = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'kdlfo-')), 'm.mjs');
fs.writeFileSync(out.replace('m.mjs', 'in.ts'), ['mods', 'notes', 'engine', 'kit']
  .map(f => `export * from '${new URL(`../src/${f}.ts`, import.meta.url).pathname}';`).join('\n'));
await build({ entryPoints: [out.replace('m.mjs', 'in.ts')], bundle: true, format: 'esm', outfile: out, logLevel: 'error' });
const m = await import(out);
const spec = JSON.parse(fs.readFileSync(new URL('../../spec/methods.json', import.meta.url)));
const wasm = fs.readFileSync(new URL('../../target/wasm32-unknown-unknown/release/kd_wasm.wasm', import.meta.url));
const fail = []; const check = (n, c) => { if (!c) fail.push(n); else console.log('ok  ', n); };

const engine = await m.Offline.create(wasm, 48000);
const render = sound => engine.renderMany(spec, [sound], m.defaultBus(), 0.5, 0.8, 0.5).l;
const differ = (a, b) => a.some((v, i) => Math.abs(v - b[i]) > 1e-3);

const patch = m.emptyPatch(spec);
const plain = { patch, beater: m.defaultBeater(), choke: 0 };
const lfoPatch = patch.map((e, i) => (i === 1 ? { ...e, params: [...e.params], enabled: true, lfo: true, lfo_mult: 0.1 } : e));
const row = { el: 0, target: 'f_end', depth: 0.4, curve: 'lin', src: 1 };
const withLfo = mods => ({ ...plain, patch: lfoPatch, routes: m.lfoRoutes(mods) });

const dry = render(plain);
check('an LFO element is not heard', !differ(dry, render(withLfo([]))));
check('a row driven by it changes the sound', differ(dry, render(withLfo([row]))));
const other = withLfo([row]); other.patch = other.patch.map((e, i) => (i === 1 ? { ...e, lfo_mult: 1 } : e));
check('the speed multiplier changes it', differ(render(withLfo([row])), render(other)));
check('a gain row works', differ(dry, render(withLfo([{ ...row, target: 'gain' }]))));
check('the mod knob leaves LFO rows alone', m.applyMods(spec, lfoPatch, [row], 1)[0].params[0] === lfoPatch[0].params[0]);
const up = m.transpose(spec, lfoPatch, 12);
check('a played note does not change the LFO speed', up[1].params[0] === lfoPatch[1].params[0] && up[0].params[0] !== lfoPatch[0].params[0]);
const kit = {}; m.assign(kit, 3, 'x', withLfo([row]));
check('a kit slot keeps its rows', m.kitFromJson(JSON.parse(JSON.stringify(m.kitToJson(kit))))[3].sound.routes?.length === 1);
check('rows survive a saved mod table', m.modTableFromJson(JSON.parse(JSON.stringify(m.modTableToJson([row], 1, 0))), 10).mods[0].src === 1);
check('a row is idle once its source is a normal element', !m.modApplies(spec, patch, row) && m.modApplies(spec, lfoPatch, row));

console.log(`${fail.length} failed`, fail);
process.exit(fail.length ? 1 : 0);
