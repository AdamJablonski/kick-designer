// New lab features in a real (headless) browser: p-locks, kit mode, patterns + chain, ratchets,
// results sheet and Web MIDI (mocked input: notes and clock).
import { createRequire } from 'node:module';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
const require = createRequire(process.env.PW_REQUIRE ?? import.meta.url);
const { chromium } = require('playwright');
const outDir = process.argv[2] ?? '.';
const srv = spawn('npx', ['vite', 'preview', '--port', '4176', '--strictPort'], { stdio: 'ignore' });
await new Promise(r => setTimeout(r, 2500));
const b = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required'] });
const p = await b.newPage({ viewport: { width: 1300, height: 900 }, acceptDownloads: true });
// a fake MIDI input the test can drive with window.__midi([status, d1, d2])
await p.addInitScript(() => {
  const input = { id: 'fake', name: 'Fake MIDI', onmidimessage: null };
  window.__midi = data => input.onmidimessage?.({ data: new Uint8Array(data) });
  navigator.requestMIDIAccess = async () => ({ inputs: new Map([['fake', input]]) });
});
const errs = []; p.on('pageerror', e => errs.push(String(e))); p.on('console', m => m.type() === 'error' && errs.push(m.text()));
const fail = [];
await p.goto('http://localhost:4176/');
await p.waitForSelector('#seqgrid .pbtn');
await p.selectOption('#preset', { label: 'Sub only' }); await p.waitForTimeout(300);
const blur = async () => { await p.mouse.click(5, 890); await p.waitForTimeout(100); };
const pbtn = i => p.locator('#seqgrid .pbtn').nth(i);
const param = p.locator('#params tr:nth-child(2) input');

// 1. p-locks: edit step 5's view, the base stays as it was, the step records the change
const base0 = await param.inputValue();
await pbtn(4).click();
if (await p.isHidden('#editbar')) fail.push('edit bar hidden in lock mode');
if (!/p-locks of step 5/.test(await p.textContent('#edittxt'))) fail.push('edit bar text: ' + await p.textContent('#edittxt'));
if (!(await p.locator('#elements tr:nth-child(2) select').first().isDisabled())) fail.push('method select should be disabled in lock mode');
await param.fill(String(+base0 * 2)); await param.press('Enter');
if ((await pbtn(4).textContent()) !== '1') fail.push('lock count after one edit: ' + await pbtn(4).textContent());
// element-table fields come from fields.ts: a pan edit is a lock too
const head = await p.locator('#elements tr:first-child th').allTextContents();
if (head.join('|') !== '#|on|method|gain|delay ms|dur ms|attack ms|shape|amt|pan|width|LFO|× speed') fail.push('element columns: ' + head.join('|'));
await p.locator('#elements tr:nth-child(2) td:nth-child(10) input').fill('-0.5');
await p.locator('#elements tr:nth-child(2) td:nth-child(10) input').press('Enter');
if ((await pbtn(4).textContent()) !== '2') fail.push('pan lock not recorded: ' + await pbtn(4).getAttribute('title'));
await p.click('#editdone');
if (!(await p.isHidden('#editbar'))) fail.push('edit bar still shown after Done');
if ((await param.inputValue()) !== base0) fail.push(`base changed by a lock edit: ${base0} -> ${await param.inputValue()}`);
await pbtn(4).click({ modifiers: ['Shift'] });
if ((await pbtn(4).textContent()) !== '·') fail.push('shift-click did not clear locks');

// 2. kit: a preset on key C, the key plays it, its slot can be edited on its own
await blur(); await p.keyboard.press('a'); // last note = C +0
await p.selectOption('#kitpreset', { label: 'Gabber' }); await p.click('#kitpresetbtn');
if ((await p.locator('#kittable tr').count()) !== 2) fail.push('kit row not added');
await blur(); await p.keyboard.press('a'); await p.waitForTimeout(100);
if (!/kit: Gabber/.test(await p.textContent('#status'))) fail.push('key C did not play the kit slot: ' + await p.textContent('#status'));
await p.locator('#kittable button', { hasText: 'edit' }).click();
if (!/kit slot/.test(await p.textContent('#edittxt'))) fail.push('slot edit bar: ' + await p.textContent('#edittxt'));
await p.click('#editdone');
await p.click('#kitclear');
await p.selectOption('#kitgroup', { index: 1 }); await p.click('#kitauto');
if ((await p.locator('#kittable tr').count()) < 4) fail.push('auto kit too small');
await p.click('#kitclear');

// 3. patterns + chain + ratchet: a loop of chain "AB" is two bars; a ratchet adds energy
const loop = async name => {
  const [d] = await Promise.all([p.waitForEvent('download'), p.click('#seqwav')]);
  const f = `${outDir}/${name}.wav`; await d.saveAs(f);
  const buf = fs.readFileSync(f), n = (buf.length - 44) / 6;
  let e = 0; for (let i = 0; i < n; i++) e += (buf.readIntLE(44 + 6 * i, 3) / 8388607) ** 2;
  return { name: d.suggestedFilename(), frames: n, e };
};
await p.selectOption('#preset', { label: 'Minimal · clave' }); await p.waitForTimeout(200);
await p.selectOption('#rvkind', 'off');
await p.fill('#bpm', '120'); await p.press('#bpm', 'Enter');
await p.click('#seqclear');
await p.locator('#seqgrid .stepbtn').nth(0).click();
const one = await loop('one');
await p.locator('#seqgrid tr:nth-child(5) td:nth-child(2) input').fill('4');
await p.locator('#seqgrid tr:nth-child(5) td:nth-child(2) input').press('Enter');
const rat = await loop('ratchet');
if (!(rat.e > 1.5 * one.e)) fail.push(`ratchet x4 should add energy: ${one.e.toFixed(1)} -> ${rat.e.toFixed(1)}`);
await p.selectOption('#copyto', '1'); await p.click('#copybtn');
await p.locator('#patbtns .patbtn', { hasText: 'B' }).click();
if (!/· B/.test(await p.textContent('#seqgrid th'))) fail.push('pattern B not selected');
if (!(await p.locator('#seqgrid .stepbtn').nth(0).getAttribute('class')).includes('on')) fail.push('copy A→B lost step 1');
await p.fill('#chain', 'ab'); await p.press('#chain', 'Enter');
if ((await p.inputValue('#chain')) !== 'AB') fail.push('chain not normalised: ' + await p.inputValue('#chain'));
const ab = await loop('chain');
if (ab.frames !== 2 * 96000) fail.push(`chain AB at 120 BPM should be 4 s: ${ab.frames}`);
if (!/_loop_AB_120bpm\.wav$/.test(ab.name)) fail.push('chain loop name ' + ab.name);

// 4. save / load round trip keeps patterns, chain and locks
await pbtn(2).click(); await param.fill('99'); await param.press('Enter'); await p.click('#editdone');
const [sv] = await Promise.all([p.waitForEvent('download'), p.click('#save')]);
const saved = JSON.parse(fs.readFileSync(await sv.path(), 'utf8'));
if (saved.version !== 2 || saved.seq.chain !== 'AB' || !saved.seq.patterns[1].steps[2].locks) fail.push('saved file missing seq/locks');
if (!saved.voice || !Array.isArray(saved.patch)) fail.push('saved file missing kd-host fields');

// 5. mod table + beater wheel: save / load restores entries, knob positions and the sound
await p.selectOption('#preset', { label: 'Stack · industrial' }); await p.waitForTimeout(300);
const modRows = () => p.locator('#modtable tr').evaluateAll(rs => rs.map(r => [...r.cells].map(c => c.querySelector('input,select')?.value ?? c.textContent).join(' ')).join('\n'));
const wave = () => p.evaluate(() => document.getElementById('wave').toDataURL());
await p.click('#rnd'); await p.click('#brnd');
await p.focus('#knob'); for (let i = 0; i < 10; i++) await p.keyboard.press('ArrowUp');
await p.focus('#bknob'); for (let i = 0; i < 6; i++) await p.keyboard.press('ArrowDown');
await p.waitForTimeout(400);
const t0 = await modRows(), w0 = await wave();
// re-entering the same master value re-renders the same input: the output must be identical
if (w0 !== await (async () => { await p.fill('#master', await p.inputValue('#master')); await p.press('#master', 'Enter'); await p.waitForTimeout(400); return wave(); })())
  fail.push('preview not repeatable');
const save = async id => { const [d] = await Promise.all([p.waitForEvent('download'), p.click(id)]); return d.path(); };
const load = async (id, f) => { const [fc] = await Promise.all([p.waitForEvent('filechooser'), p.click(id)]); await fc.setFiles(f); await p.waitForTimeout(500); };
const modFile = await save('#msave'), wheelFile = await save('#bsave'), patchFile = await save('#save');
await p.click('#rnd'); await p.click('#mzero'); await p.click('#brnd'); await p.click('#bzero'); await p.waitForTimeout(300);
await load('#mload', modFile); await load('#bload', wheelFile); await p.waitForTimeout(300);
if (await modRows() !== t0) fail.push('mod table not restored');
if (await p.textContent('#kval') !== '0.50' || await p.textContent('#bkval') !== '-0.30') fail.push(`knobs not restored: ${await p.textContent('#kval')} ${await p.textContent('#bkval')}`);
if (await wave() !== w0) fail.push('sound after loading the mod table + wheel differs');
// a saved patch file also loads into the mod table (its "mods" part), and as a whole patch
await p.click('#rnd'); await p.click('#mzero');
await load('#mload', patchFile);
if (await modRows() !== t0) fail.push('mod table from a patch file not restored');
await p.click('#rnd'); await p.click('#mzero'); await p.click('#bzero');
await load('#load', patchFile); await p.waitForTimeout(300);
if (await modRows() !== t0 || await p.textContent('#kval') !== '0.50' || await p.textContent('#bkval') !== '-0.30') fail.push('patch file did not restore mods / knobs');
if (await wave() !== w0) fail.push('sound after loading the patch file differs');
// entries whose target the patch lacks are marked
await p.selectOption('#elements tr:nth-child(2) td:nth-child(3) select', 'reson'); await p.waitForTimeout(200);
const resonParams = JSON.parse(fs.readFileSync(new URL('../public/methods.json', import.meta.url))).methods.reson.map(q => q.name);
const expected = await p.locator('#modtable tr').evaluateAll((rs, ok) => rs.slice(1).filter(r => {
  const [el, target] = [r.cells[0].textContent, r.cells[1].textContent.split('.').slice(1).join('.')];
  return el === '0' && !ok.includes(target);
}).length, [...resonParams, 'gain', 'attack_ms']);
const stale = await p.locator('#modtable tr.stale').count();
if (stale !== expected) fail.push(`stale entries: ${stale} marked, ${expected} expected`);

// mod knob keys: c v b n m , . / = -1 .. 1; two keys together = halfway; no notes played
await blur();
const note0 = await p.textContent('#lastnote');
const modKeys = async (...ks) => { for (const k of ks) await p.keyboard.down(k); for (const k of ks) await p.keyboard.up(k); await p.waitForTimeout(80); return p.textContent('#kval'); };
for (const [ks, want] of [[['c'], '-1.00'], [['/'], '1.00'], [['m'], '0.14'], [['c', 'v'], '-0.86'], [['m', ','], '0.29'], [['c', '/'], '0.00']]) {
  const got = await modKeys(...ks);
  if (got !== want) fail.push(`mod keys ${ks.join('+')}: knob ${got}, want ${want}`);
}
if (await p.textContent('#lastnote') !== note0) fail.push('mod keys played a note');
// Shift + note key = ghost note at 75 % velocity; a plain key is not
await p.waitForTimeout(300); // let the preview from the knob moves finish (it writes the status line)
const v = +(await p.inputValue('#vel'));
await p.keyboard.press('Shift+S'); await p.waitForTimeout(80);
const gs = await p.textContent('#status');
if (!gs.includes(`ghost (Shift): vel ${(0.75 * v).toFixed(2)}`)) fail.push('shift ghost status: ' + gs);
if (!/^D /.test(await p.textContent('#lastnote'))) fail.push('shift note not tracked: ' + await p.textContent('#lastnote'));
await p.keyboard.press('s'); await p.waitForTimeout(80);
if ((await p.textContent('#status')).includes('ghost')) fail.push('plain key played a ghost');

// rhythm capture: two bars at 120 BPM played on the keys (kick on C, ghost hats on E with Shift)
await p.waitForTimeout(2600); // a pause ends the earlier playing: capture takes only the new phrase
await p.evaluate(() => new Promise(done => {
  const q = 125, ev = []; // ms per 16th at 120 BPM
  const jitter = [3, -4, 2, 5, -2, 4, -5, 1, -3, 4, 2, -4, 5, -1, -2, 3]; // fixed, so the run is repeatable (ms)
  let n = 0;
  for (let bar = 0; bar < 2; bar++) for (let s = 0; s < 16; s += 2) {
    const kick = s % 4 === 0;
    ev.push([(bar * 16 + s) * q + jitter[n++ % jitter.length], kick ? 'a' : 'd', !kick]);
  }
  const t0 = performance.now();
  for (const [t, key, shift] of ev) setTimeout(() => {
    const code = 'Key' + key.toUpperCase();
    dispatchEvent(new KeyboardEvent('keydown', { key: shift ? key.toUpperCase() : key, code, shiftKey: shift }));
    dispatchEvent(new KeyboardEvent('keyup', { key, code }));
  }, t0 + t - performance.now());
  setTimeout(done, 33 * q);
}));
await p.click('#seqcap'); await p.waitForTimeout(100);
const capStatus = await p.textContent('#status');
const bpmNow = +(await p.inputValue('#bpm'));
const capSteps = await p.locator('#seqgrid .stepbtn').evaluateAll(bs => bs.flatMap((b, i) => (b.classList.contains('on') ? [i] : [])).join());
const noteRow = await p.locator('#seqgrid tr:nth-child(2) input').evaluateAll(xs => xs.map(x => x.value));
const velRow = await p.locator('#seqgrid tr:nth-child(3) input').evaluateAll(xs => xs.map(x => +x.value));
if (!/captured 16 hits · 2 bars/.test(capStatus)) fail.push('capture status: ' + capStatus);
if (Math.abs(bpmNow - 120) > 1) fail.push('captured tempo ' + bpmNow);
if (capSteps !== '0,2,4,6,8,10,12,14') fail.push('captured steps ' + capSteps);
if (noteRow[0] !== '0' || noteRow[2] !== '4' || !(velRow[2] < 0.8 && velRow[0] > 0.8)) fail.push(`captured notes / velocities ${noteRow.slice(0, 4)} ${velRow.slice(0, 4)}`);
if ((await p.inputValue('#chain')) !== 'AA') fail.push('captured chain ' + await p.inputValue('#chain'));
// Shift nuances are captured but hidden: the saved sequence marks the hats as ghosts, the grid has no extra control
{
  const [d] = await Promise.all([p.waitForEvent('download'), p.click('#save')]);
  const j = JSON.parse(fs.readFileSync(await d.path(), 'utf8'));
  const st = j.seq.patterns[0].steps;
  if (!(st[2].ghost === true && st[0].ghost !== true && st[4].ghost !== true)) fail.push('ghost flags in saved sequence: ' + JSON.stringify(st.slice(0, 5).map(x => x.ghost)));
  if ((await p.locator('#seqgrid input').count()) !== 80 || /ghost/i.test(await p.locator('#seqgrid').innerText())) fail.push('ghost flag is visible in the grid');
}

// Caps Lock resets the capture: the next hit is step 1 of pattern A, however loud or soft
await p.evaluate(() => dispatchEvent(new KeyboardEvent('keydown', { key: 'CapsLock', code: 'CapsLock' })));
if (!/capture reset/.test(await p.textContent('#status'))) fail.push('caps lock status: ' + await p.textContent('#status'));
await p.evaluate(() => new Promise(done => {
  const q = 125, t0 = performance.now();
  // a soft pickup, then accented hits two 16ths later; without the reset the bar line would move to the accent
  [[0, 'd', true], [1, 'd', true], [2, 'a', false], [6, 'a', false], [10, 'a', false], [14, 'a', false]].forEach(([s, key, shift]) => setTimeout(() => {
    const code = 'Key' + key.toUpperCase();
    dispatchEvent(new KeyboardEvent('keydown', { key: shift ? key.toUpperCase() : key, code, shiftKey: shift }));
    dispatchEvent(new KeyboardEvent('keyup', { key, code }));
  }, t0 + s * q - performance.now()));
  setTimeout(done, 16 * q);
}));
await p.click('#seqcap'); await p.waitForTimeout(100);
const anch = await p.locator('#seqgrid .stepbtn').evaluateAll(bs => bs.flatMap((b, i) => (b.classList.contains('on') ? [i] : [])).join());
if (anch !== '0,1,2,6,10,14') fail.push('anchored capture steps ' + anch);

// 6. results sheet
await p.click('#analyse');
await p.waitForFunction(() => /presets ·/.test(document.getElementById('rstat').textContent), null, { timeout: 120000 });
const rows = await p.locator('#results tr').count();
const nPresets = JSON.parse(fs.readFileSync(new URL('../public/presets.json', import.meta.url))).presets.length;
if (rows !== nPresets + 1) fail.push(`results rows ${rows}, presets ${nPresets}`);
const [csv] = await Promise.all([p.waitForEvent('download'), p.click('#csv')]);
if (fs.readFileSync(await csv.path(), 'utf8').trim().split('\n').length !== nPresets + 1) fail.push('csv row count');

// 7. MIDI: note-on plays, clock sets the tempo
await p.click('#midi'); await p.waitForTimeout(200);
if (await p.isHidden('#midiin')) fail.push('MIDI input list not shown');
await p.evaluate(() => window.__midi([0x90, 64, 100])); await p.waitForTimeout(100);
if ((await p.textContent('#lastnote')) !== 'E (+4 st)') fail.push('MIDI note 64: ' + await p.textContent('#lastnote'));
// the sustain pedal acts as Shift: ghost notes while it is down
await p.evaluate(() => { window.__midi([0xb0, 64, 127]); window.__midi([0x90, 65, 100]); });
if (!/ghost/.test(await p.textContent('#status'))) fail.push('sustain down: not a ghost note: ' + await p.textContent('#status'));
await p.evaluate(() => { window.__midi([0xb0, 64, 0]); window.__midi([0x90, 66, 100]); });
if (/ghost/.test(await p.textContent('#status'))) fail.push('sustain up: still ghost: ' + await p.textContent('#status'));
// Shift-click on a step: puts the last note there and shows the step's parameters (p-lock edit)
await p.locator('#seqgrid .stepbtn').nth(6).click({ modifiers: ['Shift'] });
if (!/p-locks of step 7/.test(await p.textContent('#edittxt'))) fail.push('shift-click step edit bar: ' + await p.textContent('#edittxt'));
await p.click('#editdone');
await p.check('#midisync');
await p.evaluate(async () => {
  window.__midi([0xfa]);
  for (let i = 0; i < 60; i++) { window.__midi([0xf8]); await new Promise(r => setTimeout(r, 1000 / 48)); } // 24 ppq at 120 BPM
});
const bpm = +(await p.inputValue('#bpm'));
if (Math.abs(bpm - 120) > 8) fail.push('clock tempo ' + bpm);
if ((await p.textContent('#seqplay')) !== 'Stop') fail.push('MIDI start did not start the sequencer');
await p.evaluate(() => window.__midi([0xfc]));
if ((await p.textContent('#seqplay')) !== 'Play') fail.push('MIDI stop did not stop');

// morph steps: `m` in the note cell needs Aphex mode, then shows M and survives a re-render
{
  const cellN = () => p.locator('#seqgrid tr:nth-child(2) td:nth-child(6) input');
  if (await p.isChecked('#aphex')) await p.uncheck('#aphex');
  await cellN().fill('m'); await cellN().press('Enter');
  if ((await cellN().inputValue()) === 'M' || !/Aphex/.test(await p.textContent('#status'))) fail.push('M without Aphex was accepted: ' + await p.textContent('#status'));
  await p.check('#aphex');
  await cellN().fill('M'); await cellN().press('Enter');
  if ((await cellN().inputValue()) !== 'M') fail.push('M with Aphex not shown');
  await p.locator('#patbtns .patbtn').nth(1).click(); await p.locator('#patbtns .patbtn').nth(0).click();
  if ((await cellN().inputValue()) !== 'M') fail.push('M lost on re-render');
  await cellN().fill('3'); await cellN().press('Enter');
  if ((await cellN().inputValue()) !== '3') fail.push('typing a number did not clear M');
}
// chords: "0,2,4" in the note cell shows as typed, survives a re-render, a number turns it back into one note,
// Shift-click puts the last played chord on a step, junk is refused
{
  const cellN = () => p.locator('#seqgrid tr:nth-child(2) td:nth-child(6) input');
  await cellN().fill('0, 2,4'); await cellN().press('Enter');
  if ((await cellN().inputValue()) !== '0,2,4') fail.push('chord not shown normalised: ' + await cellN().inputValue());
  await p.locator('#patbtns .patbtn').nth(1).click(); await p.locator('#patbtns .patbtn').nth(0).click();
  if ((await cellN().inputValue()) !== '0,2,4') fail.push('chord lost on re-render');
  await cellN().fill('0,x'); await cellN().press('Enter');
  if ((await cellN().inputValue()) !== '0,2,4') fail.push('bad chord accepted: ' + await cellN().inputValue());
  await cellN().fill('5'); await cellN().press('Enter');
  if ((await cellN().inputValue()) !== '5') fail.push('a single number did not replace the chord');
  await cellN().fill('3'); await cellN().press('Enter');
}
// MIDI controllers: defaults (CC1 mod knob, CC7 master), MIDI learn, and the map survives in the saved patch
{
  await p.evaluate(() => window.__midi([0xb0, 1, 127]));
  if ((await p.textContent('#kval')) !== '1.00') fail.push('CC1 127 did not turn the mod knob: ' + await p.textContent('#kval'));
  await p.evaluate(() => window.__midi([0xb0, 1, 0]));
  if ((await p.textContent('#kval')) !== '-1.00') fail.push('CC1 0 did not turn the mod knob back: ' + await p.textContent('#kval'));
  await p.evaluate(() => window.__midi([0xb0, 7, 127]));
  if (+(await p.inputValue('#master')) < 1.9) fail.push('CC7 did not set master: ' + await p.inputValue('#master'));
  await p.click('#ccmap');
  const row = p.locator('#cctable tr', { hasText: 'BPM' });
  await row.locator('button').click();
  await p.evaluate(() => window.__midi([0xb0, 21, 10]));
  if ((await row.locator('input').inputValue()) !== '21') fail.push('learn did not map CC21: ' + await row.locator('input').inputValue());
  await p.evaluate(() => window.__midi([0xb0, 21, 127]));
  if ((await p.inputValue('#bpm')) !== '300') fail.push('CC21 127 did not set BPM 300: ' + await p.inputValue('#bpm'));
  const [dl] = await Promise.all([p.waitForEvent('download'), p.click('#save')]);
  const saved = JSON.parse(await (await import('node:fs/promises')).readFile(await dl.path(), 'utf8'));
  if (saved.midimap?.bpm !== 21 || saved.midimap?.knob !== 1) fail.push('midimap not saved: ' + JSON.stringify(saved.midimap));
  await p.click('#ccmap');
  await p.evaluate(() => window.__midi([0xb0, 1, 64])); await p.evaluate(() => window.__midi([0xb0, 7, 36]));
  await p.fill('#bpm', '124'); await p.press('#bpm', 'Enter');
}
// browser export: downloads as before and arms a chip that can be dragged out (DownloadURL for Chrome)
{
  const [d] = await Promise.all([p.waitForEvent('download'), p.click('#wav')]);
  const chipText = await p.textContent('#dragchip');
  if (!d.suggestedFilename().endsWith('.wav') || !chipText.includes(d.suggestedFilename())) fail.push('export chip: ' + chipText + ' / ' + d.suggestedFilename());
  const dt = await p.evaluate(() => { const c = document.getElementById('dragchip'); const e = new DragEvent('dragstart', { dataTransfer: new DataTransfer(), cancelable: true }); c.dispatchEvent(e); return [c.draggable, e.dataTransfer.getData('DownloadURL')]; });
  if (!dt[0] || !/^audio\/wav:.+\.wav:blob:/.test(dt[1])) fail.push('chip DownloadURL: ' + dt);
}
// patch browser: filter, search, random / next load a preset (dropdown follows), the search box does not play notes
{
  const n0 = +(await p.textContent('#pbcount')).split('/')[1];
  if (n0 < 278) fail.push('browser lists ' + n0 + ' presets');
  for (const g of ['Inspired · Lantern minimal', 'Inspired · Nettle raw', 'Inspired · Basalt industrial', 'Inspired · Mangrove breaks', 'Inspired · Dynamo machines'])
    if (await p.$$eval('#pbgroup option', (o, g) => o.filter(x => x.value === g).length, g) !== 1) fail.push('browser: missing group ' + g);
  const nIns = await p.$$eval('#preset optgroup', gs => gs.filter(g => g.label.startsWith('Inspired')).reduce((a, g) => a + g.children.length, 0));
  if (nIns < 105) fail.push('new inspired presets: ' + nIns);
  await p.selectOption('#pbgroup', 'Inspired · Basalt industrial');
  const nS = await p.$$eval('#pblist .pbrow', r => r.length);
  if (nS < 10 || nS > 25) fail.push('group filter rows: ' + nS);
  await p.fill('#pbq', 'clank');
  const nQ = await p.$$eval('#pblist .pbrow', r => r.length);
  if (nQ < 1 || nQ >= nS) fail.push('search filter rows: ' + nQ + ' of ' + nS);
  const before = await p.textContent('#status');
  await p.press('#pbq', 'a'); await p.waitForTimeout(150);   // typing in the search box must not play a note
  if (await p.textContent('#status') !== before) fail.push('search box keystroke played a note');
  await p.click('#pbclear');
  await p.click('#pbrand'); await p.waitForTimeout(300);
  const r1 = await p.$eval('#preset', s => s.options[s.selectedIndex].text);
  await p.click('#pbnext'); await p.waitForTimeout(300);
  const r2 = await p.$eval('#preset', s => s.options[s.selectedIndex].text);
  if (!r1 || r1 === r2 || r1.startsWith('—')) fail.push('browser random/next: ' + r1 + ' -> ' + r2);
  if ((await p.textContent('#peaktxt')).includes('—')) fail.push('browser pick did not sound');
  await p.click('#pblist .pbrow button'); await p.click('#pbfav');
  if (await p.$$eval('#pblist .pbrow', r => r.length) !== 1) fail.push('favourite filter');
  await p.click('#pbclear');
}
await b.close(); srv.kill();
console.log('errors:', errs.length ? errs : 'none', '\nfailures:', fail.length ? fail : 'none');
process.exit(errs.length || fail.length ? 1 : 0);
