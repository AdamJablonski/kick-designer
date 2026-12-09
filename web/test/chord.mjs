// Chord steps ("0,2,4" in the note cell): seq.ts stepHits / parseChord / normaliseSeq and the bake, no browser.
import { build } from 'esbuild';
import os from 'node:os'; import path from 'node:path'; import fs from 'node:fs';
const out = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'kdchord-')), 'm.mjs');
fs.writeFileSync(out.replace('m.mjs', 'in.ts'), ['state', 'seq', 'bake', 'notes', 'engine'].map(f => `export * from '${new URL(`../src/${f}.ts`, import.meta.url).pathname}';`).join('\n'));
await build({ entryPoints: [out.replace('m.mjs', 'in.ts')], bundle: true, format: 'esm', outfile: out, logLevel: 'error' });
const m = await import(out);
const spec = JSON.parse(fs.readFileSync(new URL('../public/methods.json', import.meta.url)));
const fail = []; const check = (n, c, i) => { if (!c) fail.push(`${n}: ${JSON.stringify(i)}`); else console.log('ok  ', n); };

// parsing
check('parse "0,2,4"', JSON.stringify(m.parseChord('0,2,4')) === '[0,2,4]', m.parseChord('0,2,4'));
check('parse spaces / semicolons', JSON.stringify(m.parseChord(' 0 ; -3  7 ')) === '[0,-3,7]', m.parseChord(' 0 ; -3  7 '));
check('parse clamps to -36..36', JSON.stringify(m.parseChord('99,-99')) === '[36,-36]', 0);
check('parse rejects junk and too many', m.parseChord('0,x') === null && m.parseChord('1,2,3,4,5,6,7,8,9') === null, 0);

m.initLab(spec, []);
const S = m.lab.seq, st = S.patterns[0].steps;
S.bpm = 120; S.swing = 0; st.forEach(s => { s.on = false; s.ratchet = 1; s.nudge = 0; s.chord = undefined; });
st[0].on = true; st[0].note = 0; st[0].chord = [2, 4]; st[0].vel = 0.9;

// together: three hits at the same time, level shared
let h = m.stepHits(S, 0, 0, () => 0);
check('3 hits together', h.length === 3 && h.every(x => x.t === h[0].t), h.map(x => x.t));
check('notes 0,2,4', JSON.stringify(h.map(x => x.note)) === '[0,2,4]', h.map(x => x.note));
check('level shared (1/sqrt 3)', h.every(x => Math.abs(x.vel - 0.9 / Math.sqrt(3)) < 1e-12), h.map(x => x.vel));

// strum: ratchet 3 = one note per hit across the step, in succession
st[0].ratchet = 3; h = m.stepHits(S, 0, 0, () => 0);
check('ratchet 3 strums 0,2,4', JSON.stringify(h.map(x => x.note)) === '[0,2,4]' && h[0].t < h[1].t && h[1].t < h[2].t, h.map(x => [x.t, x.note]));
check('strum stays inside the step', h[2].t < 60 / 120 / 4, h.map(x => x.t));
st[0].ratchet = 4; h = m.stepHits(S, 0, 0, () => 0);
check('ratchet 4 wraps to the first note', JSON.stringify(h.map(x => x.note)) === '[0,2,4,0]', h.map(x => x.note));
st[0].ratchet = 2; h = m.stepHits(S, 0, 0, () => 0);
check('ratchet 2 plays the first two notes', JSON.stringify(h.map(x => x.note)) === '[0,2]', h.map(x => x.note));

// no chord: unchanged; morph step ignores a chord
st[0].chord = undefined; st[0].ratchet = 2; h = m.stepHits(S, 0, 0, () => 0);
check('plain ratchet unchanged', h.length === 2 && h.every(x => x.note === 0) && h[1].vel === 0.9 * 0.75, h.map(x => x.vel));

// normalise keeps / cleans the chord
const n = m.normaliseSeq({ patterns: [{ steps: [{ on: true, note: 1, chord: [3, 'x', 99, 5] }] }] });
check('normalise keeps a clean chord', JSON.stringify(n.patterns[0].steps[0].chord) === '[3,36,5]', n.patterns[0].steps[0].chord);
check('no chord stays undefined', n.patterns[0].steps[1].chord === undefined, 0);

// bake: extra sounds per chord note, playable by the host
m.lab.base = { patch: m.emptyPatch(spec).map((e, i) => (i === 0 ? { ...e, enabled: true, method: 'osc', params: m.defaults(spec, 'osc') } : e)), beater: m.defaultBeater(), choke: 0 };
st[0].chord = [2, 4]; st[0].ratchet = 1;
const b = m.bake(m.lab), bs = b.seq.patterns[0][0];
check('bake carries the chord sounds', bs.on && bs.chord?.length === 2 && bs.chord.every(i => i >= 0 && i < b.sounds.length), bs);
check('chord sounds differ from the first note', new Set([bs.sound, ...bs.chord]).size === 3 || m.lab.aphex.on === false, bs);

console.log(fail.length ? fail : 'chord ok');
process.exit(fail.length ? 1 : 0);
