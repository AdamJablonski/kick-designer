// Morph steps (seq.ts stepNote, notes.ts morphSound, bake.ts), no browser.
import { build } from 'esbuild';
import os from 'node:os'; import path from 'node:path'; import fs from 'node:fs';
const out = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'kdmorph-')), 'm.mjs');
fs.writeFileSync(out.replace('m.mjs', 'in.ts'), ['state', 'seq', 'notes', 'engine', 'bake'].map(f => `export * from '${new URL(`../src/${f}.ts`, import.meta.url).pathname}';`).join('\n'));
await build({ entryPoints: [out.replace('m.mjs', 'in.ts')], bundle: true, format: 'esm', outfile: out, logLevel: 'error' });
const m = await import(out);
const spec = JSON.parse(fs.readFileSync(new URL('../public/methods.json', import.meta.url)));
const fail = []; const check = (n, c, i) => { if (!c) fail.push(`${n}: ${JSON.stringify(i)}`); else console.log('ok  ', n); };
const near = (a, b, e = 1e-9) => Math.abs(a - b) <= e * Math.max(1, Math.abs(a), Math.abs(b));

m.initLab(spec, []);
const { lab } = m;
lab.base = { patch: m.emptyPatch(spec).map((e, i) => (i === 0 ? { ...e, enabled: true, method: 'osc', params: m.defaults(spec, 'osc') } : e)), beater: m.defaultBeater(), choke: 0 };
lab.aphex = { on: true, seed: 3, depth: 0.5, beaters: false };

// -- morphSound: endpoints, log midpoint, discrete switch
const a = m.noteSound(2), b = m.noteSound(9);
const same = (x, y) => JSON.stringify(x) === JSON.stringify(y);
check('f=0 is A', same(m.morphSound(spec, a, b, 0).patch[0].params, a.patch[0].params), 0);
check('f=1 is B', same(m.morphSound(spec, a, b, 1).patch[0].params, b.patch[0].params), 1);
const ps = spec.methods.osc, mid = m.morphSound(spec, a, b, 0.5).patch[0];
const logK = ps.findIndex(p => p.scale === 'log' && a.patch[0].params[ps.indexOf(p)] > 0 && a.patch[0].params[ps.indexOf(p)] !== b.patch[0].params[ps.indexOf(p)]);
if (logK >= 0) check('log parameter: geometric midpoint', near(mid.params[logK], Math.sqrt(a.patch[0].params[logK] * b.patch[0].params[logK])), [mid.params[logK]]);
check('gain: geometric midpoint', near(mid.gain, Math.sqrt(a.patch[0].gain * b.patch[0].gain)), mid.gain);
const e2 = structuredClone(b); e2.patch[0].enabled = !a.patch[0].enabled;
check('discrete fields switch at 0.5', m.morphSound(spec, a, e2, 0.49).patch[0].enabled === a.patch[0].enabled && m.morphSound(spec, a, e2, 0.5).patch[0].enabled === e2.patch[0].enabled, 0);

// -- stepNote: `5 M M M 9` glides over three steps
const S = lab.seq, st = S.patterns[0].steps;
S.chain = 'A';
st.forEach(s => { s.on = false; });
st[0].on = true; st[0].note = 5;
for (const i of [1, 2, 3]) { st[i].on = true; st[i].morph = true; }
st[4].on = true; st[4].note = 9;
const fr = [1, 2, 3].map(i => m.stepNote(S, 0, 0, i));
check('M run resolves A/B', fr.every(r => r.note === 5 && r.morph?.to === 9), fr);
check('M fractions 1/4 2/4 3/4', fr.every((r, k) => near(r.morph.f, (k + 1) / 4)), fr.map(r => r.morph.f));
check('note steps are plain', m.stepNote(S, 0, 0, 0).morph === undefined && m.stepNote(S, 0, 0, 4).morph === undefined, 0);
// steps 5..15 off: the glide from 9 wraps to 5 across them (one-bar chain)
st[15].on = true; st[15].morph = true;
const w = m.stepNote(S, 0, 0, 15);
check('run wraps the chain', w.note === 9 && w.morph.to === 5 && near(w.morph.f, 11 / 12), w);
// no neighbours -> plain
st.forEach((s, i) => { if (i !== 7) s.on = false; });
st[7].on = true; st[7].morph = true; st[7].note = 4;
check('M alone plays its own note', m.stepNote(S, 0, 0, 7).note === 4 && !m.stepNote(S, 0, 0, 7).morph, m.stepNote(S, 0, 0, 7));
// one neighbour -> that note
st[1].on = true; st[1].morph = false; st[1].note = 6;
check('M with one neighbour plays it', m.stepNote(S, 0, 0, 7).note === 6 && !m.stepNote(S, 0, 0, 7).morph, m.stepNote(S, 0, 0, 7));

// -- same pattern twice in a chain with different continuations: the bake keeps both
st.forEach((s, i) => { s.on = false; s.morph = undefined; });
st[0].on = true; st[0].note = 1; st[8].on = true; st[8].morph = true;
const p1 = S.patterns[1].steps; p1.forEach(s => { s.on = false; s.morph = undefined; });
p1[0].on = true; p1[0].note = 12;
S.chain = 'AAB';  // bar 0 glides 1 -> (bar 1's 1)? same notes: plain; bar 1 glides 1 -> 12
const bk = m.bake(lab);
check('bake: morph step differs per bar -> extra pattern', new Set(bk.seq.chain).size === 3 && bk.seq.chain.length === 3, bk.seq.chain);
const sound = (letter) => bk.seq.patterns['ABCDEFGHIJKLMNOP'.indexOf(letter)][8].sound;
check('bake: the two A bars use different sounds at the morph step', sound(bk.seq.chain[0]) !== sound(bk.seq.chain[1]), bk.seq.chain);
// without morph steps the chain is unchanged
st[8].morph = undefined; st[8].on = false;
check('bake: no morph keeps the chain', m.bake(lab).seq.chain === 'AAB', m.bake(lab).seq.chain);

// Aphex off: a morph step plays the note
lab.aphex.on = false; st[8].on = true; st[8].morph = true;
check('no Aphex: morph plays the note', same(m.noteSound(1, undefined, false, { to: 12, f: 0.5 }), m.noteSound(1)), 0);

if (fail.length) { console.error('FAIL\n' + fail.join('\n')); process.exit(1); }
console.log('morph ok');
