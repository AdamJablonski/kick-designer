// Rhythm capture (src/capture.ts): tempo detection, quantisation, bar line, ratchets, feel, repeats.
import { build } from 'esbuild';
import os from 'node:os';
import path from 'node:path';
import fs from 'node:fs';
const out = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'kdcap-')), 'capture.mjs');
await build({ entryPoints: [new URL('../src/capture.ts', import.meta.url).pathname], bundle: true, format: 'esm', outfile: out, logLevel: 'error' });
const { capture, detectBpm, Recorder } = await import(out);

let seed = 7;
const rand = () => ((seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648);
/** Hits at 16th positions `steps` (may exceed 16), tempo `bpm`, timing jitter +-`jit` s, start time `t0`. */
const play = (steps, bpm, jit = 0.008, t0 = 10, vel = s => (s % 4 === 0 ? 0.9 : 0.6), note = () => 0) =>
  steps.map(s => ({ t: t0 + (s * 15) / bpm + (rand() * 2 - 1) * jit, note: note(s), vel: vel(s) }));
const on = p => p.steps.flatMap((s, i) => (s.on ? [i] : []));
const fail = [];
const check = (name, cond, info) => { if (!cond) fail.push(`${name}: ${JSON.stringify(info)}`); else console.log('ok  ', name); };

// 1. four on the floor, two bars, played slightly loose: 128 BPM, one pattern played twice
{
  const c = capture(play([0, 4, 8, 12, 16, 20, 24, 28], 128));
  check('four-floor tempo', Math.abs(c.bpm - 128) < 0.6, c.bpm);
  check('four-floor steps', on(c.patterns[0]).join() === '0,4,8,12', on(c.patterns[0]));
  check('repeated bar merged', c.chain === 'AA' && c.patterns.length === 1, c.chain);
}
// 2. a syncopated bar with 16ths at 96 BPM (kick, offbeats, a 16th pickup)
{
  const steps = [0, 3, 6, 8, 10, 11, 14, 16, 19, 22, 24, 26, 27, 30];
  const c = capture(play(steps, 96, 0.006));
  check('syncopated tempo', Math.abs(c.bpm - 96) < 0.6, c.bpm);
  check('syncopated steps', on(c.patterns[0]).join() === '0,3,6,8,10,11,14', on(c.patterns[0]));
}
// 3. keep the BPM: the given tempo is used as is
{
  const c = capture(play([0, 2, 4, 6, 8, 10, 12, 14], 120), { bpm: 120 });
  check('given tempo', c.bpm === 120 && !c.detected && on(c.patterns[0]).join() === '0,2,4,6,8,10,12,14', c);
}
// 4. a pickup: two soft hits before the accented downbeat land at the end of the previous bar
{
  const vel = s => (s === 0 || s === 1 ? 0.4 : s % 4 === 2 ? 1 : 0.5); // accents at 2, 6, 10, 14 (+2 offset)
  const c = capture(play([0, 1, 2, 6, 10, 14, 18, 22, 26, 30], 120, 0.004, 10, vel), { bpm: 120 });
  check('pickup shifts the bar line', c.patterns[0].steps[14].on && c.patterns[0].steps[15].on && c.patterns[1].steps[0].on, c.chain);
}
// 4b. anchor: the first hit is step 1 of pattern A even when it is a soft pickup
{
  const vel = s => (s === 0 || s === 1 ? 0.4 : s % 4 === 2 ? 1 : 0.5);
  const c = capture(play([0, 1, 2, 6, 10, 14], 120, 0.004, 10, vel), { bpm: 120, anchor: true });
  check('anchored first hit', on(c.patterns[0]).join() === '0,1,2,6,10,14', on(c.patterns[0]));
  const r = new Recorder(); r.push({ t: 1, note: 0, vel: 1 }); r.reset();
  r.push({ t: 10, note: 0, vel: 1 }); r.push({ t: 20, note: 0, vel: 1 });
  check('reset forgets and keeps pauses', r.anchored && r.phrase().length === 2 && r.phrase()[0].t === 10, r.phrase());
}
// 5. a roll: three hits inside one 16th become a ratchet of 3
{
  const ps = play([0, 4, 8, 12], 120, 0.002);
  const q = 15 / 120;
  ps.push({ t: 10 + 8 * q + q / 3, note: 0, vel: 0.6 }, { t: 10 + 8 * q - q / 3 + 0.001, note: 0, vel: 0.6 });
  const c = capture(ps, { bpm: 120 });
  check('ratchet', c.patterns[0].steps[8].ratchet === 3, c.patterns[0].steps[8]);
}
// 6. feel: consistently late offbeats keep a positive nudge; without feel the nudge is 0
{
  const ps = play([0, 4, 8, 12, 16, 20, 24, 28], 110, 0.001);
  for (const p of ps) if (Math.round((p.t - 10) * 110 / 15) % 8 === 4) p.t += 0.25 * 15 / 110; // backbeat a quarter-16th late
  const f = capture(ps, { bpm: 110, feel: true }), n = capture(ps, { bpm: 110 });
  check('feel keeps the lateness', f.patterns[0].steps[4].nudge > 0.1 && f.patterns[0].steps[0].nudge < 0.1, f.patterns[0].steps.slice(0, 5));
  check('quantised without feel', n.patterns[0].steps.every(s => s.nudge === 0), 'nudge');
}
// 6b. feel: in a roll the nudge comes from the loudest hit, not the first one
{
  const q = 15 / 120, ps = [0, 4, 8, 12].map(s => ({ t: 10 + s * q, note: 0, vel: 0.9 }));
  ps.push({ t: 10 + 8 * q - 0.2 * q, note: 0, vel: 0.3 }); // soft, early; the 0.9 hit at 8 is on the grid
  const c = capture(ps, { bpm: 120, feel: true });
  check('feel nudge follows the loudest hit', c.patterns[0].steps[8].ratchet === 2 && Math.abs(c.patterns[0].steps[8].nudge) < 0.1, c.patterns[0].steps[8]); // the first-hit logic gave about -0.2
}
// 7. notes and velocities: the loudest note of a step wins; ghost velocities survive
{
  const c = capture(play([0, 4, 8, 12], 120, 0.002, 10, s => (s === 8 ? 0.675 : 0.9), s => s / 4), { bpm: 120 });
  const st = c.patterns[0].steps;
  check('notes and ghost velocity', st[4].note === 1 && st[8].vel === 0.68 && st[12].note === 3, st.filter(s => s.on));
}
// 7b. Shift (ghost) hits keep their flag; a bar differing only in ghost hits is a separate pattern
{
  const ps = play([0, 4, 8, 12, 16, 20, 24, 28], 120, 0.002);
  ps.forEach((p, i) => { if (i === 2 || i === 6) p.ghost = i === 6; });
  const c = capture(ps, { bpm: 120 });
  check('ghost flag captured', c.patterns[0].steps[8].ghost === undefined && c.chain === 'AB' && c.patterns[1].steps[8].ghost === true && c.patterns[1].steps[0].ghost === undefined, c.patterns.map(p => p.steps.map(s => !!s.ghost)));
}
// 8. longer than 4 bars: the first 4 are kept, the rest counted
{
  const steps = Array.from({ length: 6 * 16 / 4 }, (_, i) => i * 4).map((s, i) => s + (i % 4 === 3 && Math.floor(i / 4) % 2 ? 2 : 0));
  const c = capture(play(steps, 124, 0.003), { bpm: 124 });
  check('max 4 bars', c.bars === 6 && c.dropped > 0 && c.chain.length === 4 && c.chain === 'ABAB', c);
}
// 9. recorder: the last phrase ends at a pause
{
  const r = new Recorder();
  play([0, 4, 8], 120, 0, 0).forEach(p => r.push(p));
  play([0, 2, 4, 6], 120, 0, 20).forEach(p => r.push(p));
  check('phrase after the pause', r.phrase().length === 4 && r.phrase()[0].t === 20, r.phrase().length);
}
// 10. tempo detection over a range of tempi with jitter
{
  let worst = 0;
  for (const bpm of [84, 92, 100, 110, 122, 128, 136, 150, 158]) {
    const steps = [0, 4, 6, 8, 12, 14, 16, 20, 22, 24, 28, 30];
    worst = Math.max(worst, Math.abs(detectBpm(play(steps, bpm, 0.007).map(p => p.t), { hintBpm: 120 }) - bpm));
  }
  check('tempo range 84-158', worst < 1, worst);
}
console.log(`${fail.length} failed`, fail);
process.exit(fail.length ? 1 : 0);
