// P-lock model (state.ts / kit.ts / notes.ts), no browser: a lock plays exactly, relative to the right
// sound (kit slot or patch), and changes to the base while a step is open do not turn into locks.
import { build } from 'esbuild';
import os from 'node:os'; import path from 'node:path'; import fs from 'node:fs';
const out = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'kdlock-')), 'm.mjs');
fs.writeFileSync(out.replace('m.mjs', 'in.ts'), `
export * from '${new URL('../src/state.ts', import.meta.url).pathname}';
export * from '${new URL('../src/kit.ts', import.meta.url).pathname}';
export * from '${new URL('../src/notes.ts', import.meta.url).pathname}';
export * from '${new URL('../src/engine.ts', import.meta.url).pathname}';`);
await build({ entryPoints: [out.replace('m.mjs', 'in.ts')], bundle: true, format: 'esm', outfile: out, logLevel: 'error' });
const m = await import(out);
const spec = JSON.parse(fs.readFileSync(new URL('../public/methods.json', import.meta.url)));
const fail = []; const check = (n, c, i) => { if (!c) fail.push(`${n}: ${JSON.stringify(i)}`); else console.log('ok  ', n); };

m.initLab(spec, []);
const { lab } = m;
lab.base = { patch: m.emptyPatch(spec).map((e, i) => (i === 0 ? { ...e, enabled: true, method: 'osc', params: m.defaults(spec, 'osc') } : e)), beater: m.defaultBeater(), choke: 0 };
const step = lab.seq.patterns[0].steps[0]; step.on = true;
const gain0 = lab.base.patch[0].gain;

// 1. editing a step's view records exactly that difference; the base is untouched
m.setEdit({ kind: 'lockstep', pattern: 0, step: 0 });
m.editing().patch[0].gain = gain0 + 3; m.changed();
check('lock recorded', JSON.stringify(step.locks) === JSON.stringify({ '0:gain': gain0 + 3 }), step.locks);
check('base untouched', lab.base.patch[0].gain === gain0, 0);

// 2. a base change while the step is open does not become locks
lab.base.patch[0].gain = gain0 - 6; lab.base.beater.hardness = 0.9; m.changed();
check('base change adds no locks', Object.keys(step.locks).join() === '0:gain', step.locks);
m.setEdit({ kind: 'base' }); lab.base.patch[0].gain = gain0; lab.base.beater.hardness = 0.5;

// 3. Aphex mode: a locked value plays exactly (the variation does not overwrite it)
lab.aphex = { ...m.defaultAphex(), on: true, depth: 1 };
const exact = [1, 2, 5, 9].every(n => m.noteSound(n, step.locks).patch[0].gain === gain0 + 3);
check('lock beats aphex variation', exact, [1, 2, 5, 9].map(n => m.noteSound(n, step.locks).patch[0].gain));
check('aphex still varies unlocked values', m.noteSound(3).patch[0].delay_ms !== m.noteSound(4).patch[0].delay_ms || m.noteSound(3).patch[0].dur_ms !== m.noteSound(4).patch[0].dur_ms || m.noteSound(3).patch[0].params.join() !== m.noteSound(4).patch[0].params.join(), 0);
lab.aphex = m.defaultAphex();

// 4. a step on a kit key: locks are relative to the slot's sound, and play on it
const slotSound = m.cloneSound(lab.base); slotSound.patch[0].gain = gain0 + 10;
lab.kit[7] = { name: 'slot', sound: slotSound }; lab.kitOn = true;
step.note = 7; step.locks = undefined;
m.setEdit({ kind: 'lockstep', pattern: 0, step: 0 });
check('view starts from the slot', m.editing().patch[0].gain === gain0 + 10, m.editing().patch[0].gain);
check('no lock without an edit', (m.changed(), step.locks === undefined), step.locks);
m.editing().patch[0].pan = 0.5; m.changed();
check('slot lock plays', m.noteSound(7, step.locks).patch[0].pan === 0.5 && m.noteSound(7, step.locks).patch[0].gain === gain0 + 10, step.locks);
m.setEdit({ kind: 'base' });

console.log(fail.length ? fail : 'locks ok');
process.exit(fail.length ? 1 : 0);
