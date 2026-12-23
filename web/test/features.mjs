// Drag-to-edit, WAV/AIFF export and chromatic keys, in a real (headless) browser.
import { createRequire } from 'node:module';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
const require = createRequire(process.env.PW_REQUIRE ?? import.meta.url);
const { chromium } = require('playwright');
const outDir = process.argv[2] ?? '.';
const srv = spawn('npx', ['vite', 'preview', '--port', '4174', '--strictPort'], { stdio: 'ignore' });
await new Promise(r => setTimeout(r, 2500));
const b = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required'] });
const p = await b.newPage({ viewport: { width: 1300, height: 800 }, acceptDownloads: true });
const errs = []; p.on('pageerror', e => errs.push(String(e))); p.on('console', m => m.type() === 'error' && errs.push(m.text()));
const fail = [];
await p.goto('http://localhost:4174/');
await p.waitForSelector('#params tr:nth-child(2) input');
await p.selectOption('#preset', '0'); await p.waitForTimeout(300);

// 1. drag over a parameter value
const inp = p.locator('#params tr:nth-child(2) input');
const v0 = parseFloat(await inp.inputValue());
await inp.scrollIntoViewIfNeeded();
const box = await inp.boundingBox();
await p.mouse.move(box.x + 20, box.y + 8); await p.mouse.down();
await p.mouse.move(box.x + 20, box.y - 40, { steps: 8 }); await p.mouse.up();
const v1 = parseFloat(await inp.inputValue());
if (!(v1 > v0)) fail.push(`drag up did not raise value ${v0} -> ${v1}`);
await p.mouse.move(box.x + 20, box.y + 8); await p.mouse.down();
await p.mouse.move(box.x + 20, box.y + 60, { steps: 8 }); await p.mouse.up();
const v2 = parseFloat(await inp.inputValue());
if (!(v2 < v1)) fail.push(`drag down did not lower value ${v1} -> ${v2}`);
// plain click must still allow typing
await inp.click(); await p.keyboard.press('Control+A'); await p.keyboard.type('77'); await p.keyboard.press('Enter');
if (parseFloat(await inp.inputValue()) !== 77) fail.push('typing after click broken');

// attack column: exists, drag raises it, clamped to 5 ms
const att = p.locator('#elements tr:nth-child(2) td:nth-child(7) input');
await att.scrollIntoViewIfNeeded();
const ab = await att.boundingBox();
await p.mouse.move(ab.x + 10, ab.y + 8); await p.mouse.down();
await p.mouse.move(ab.x + 10, ab.y - 600, { steps: 10 }); await p.mouse.up();
if (parseFloat(await att.inputValue()) !== 5) fail.push('attack not clamped to 5: ' + await att.inputValue());

// 2. exports
for (const kind of ['wav', 'aiff']) {
  const [d] = await Promise.all([p.waitForEvent('download'), p.click('#' + kind)]);
  const f = `${outDir}/export.${kind}`; await d.saveAs(f);
  if (fs.statSync(f).size < 1000) fail.push(`${kind} too small`);
}

// 3. chromatic keys
await p.mouse.click(5, 760);
await p.waitForTimeout(400); // let the debounced preview from earlier edits finish
await p.keyboard.press('s'); await p.waitForTimeout(150);
const st = await p.textContent('#status');
if (!/D \(\+2 st\)/.test(st)) fail.push(`key s status: ${st}`);
await p.keyboard.press('x'); await p.keyboard.press('a'); await p.waitForTimeout(150);
const st2 = await p.textContent('#status');
if (!/C \(\+12 st\)/.test(st2)) fail.push(`octave status: ${st2}`);
// octave keys work right after using a dropdown and a number field (focus must not swallow them)
await p.fill('#oct', '0'); await p.keyboard.press('Enter');
await p.selectOption('#preset', '1'); await p.keyboard.press('z');
if (await p.inputValue('#oct') !== '-1') fail.push('z after select: oct=' + await p.inputValue('#oct'));
await p.click('#vel'); await p.keyboard.press('x');
const vel = await p.inputValue('#vel');
if (await p.inputValue('#oct') !== '0' || vel !== '0.9') fail.push(`x in number field: oct=${await p.inputValue('#oct')} vel=${vel}`);
await p.keyboard.press('z'); await p.keyboard.press('s'); await p.waitForTimeout(100);
const lastnote = await p.textContent('#lastnote');
if (!/^D \(-10 st\)$/.test(lastnote)) fail.push('last note label: ' + lastnote);
const [dl] = await Promise.all([p.waitForEvent('download'), p.click('#wav')]);
if (!/_D-10st\.wav$/.test(dl.suggestedFilename())) fail.push('export name: ' + dl.suggestedFilename());

// beater wheel: randomize, turn, waveform changes and the table appears
await p.selectOption('#preset', { label: 'Tom · felt mallet' }); await p.waitForTimeout(300);
const bw0 = await p.evaluate(() => document.getElementById('wave').toDataURL());
await p.click('#brnd');
const brows = await p.locator('#bmodtable tr').count();
await p.focus('#bknob'); for (let i = 0; i < 18; i++) await p.keyboard.press('ArrowUp');
await p.waitForTimeout(500);
const bw1 = await p.evaluate(() => document.getElementById('wave').toDataURL());
const bv = await p.textContent('#bkval');
if (brows < 4 || bw0 === bw1 || bv !== '0.90') fail.push(`beater wheel failed rows=${brows} changed=${bw0 !== bw1} val=${bv}`);
// chord: keys pressed together (held) are exported together
await p.selectOption('#preset', { label: 'Sub only' }); await p.waitForTimeout(300);
await p.fill('#oct', '0'); await p.keyboard.press('Enter');
await p.keyboard.down('a'); await p.keyboard.down('d'); await p.keyboard.down('g');
await p.keyboard.up('a'); await p.keyboard.up('d'); await p.keyboard.up('g');
const chordLabel = await p.textContent('#lastnote');
if (chordLabel !== 'C E G (+0 +4 +7 st)') fail.push('chord label: ' + chordLabel);
const [cd] = await Promise.all([p.waitForEvent('download'), p.click('#wav')]);
if (!/_chord_C-E-G\.wav$/.test(cd.suggestedFilename())) fail.push('chord export name: ' + cd.suggestedFilename());
await cd.saveAs(outDir + '/chord.wav');
// a later single note starts a new group (after the chord window and with nothing held)
await p.waitForTimeout(400); await p.keyboard.press('s');
const single = await p.textContent('#lastnote');
if (single !== 'D (+2 st)') fail.push('after chord, single note label: ' + single);

// reverb mix drags logarithmically: the same drag multiplies by the same factor
await p.locator('#rvmix').scrollIntoViewIfNeeded();
const mixBox = await p.locator('#rvmix').boundingBox();
const drag = async dy => { await p.mouse.move(mixBox.x + 10, mixBox.y + 8); await p.mouse.down(); await p.mouse.move(mixBox.x + 10, mixBox.y + 8 - dy, { steps: 6 }); await p.mouse.up(); };
await p.fill('#rvmix', '0.02'); await p.keyboard.press('Enter');
await drag(60); const m1 = parseFloat(await p.inputValue('#rvmix'));
await drag(60); const m2 = parseFloat(await p.inputValue('#rvmix'));
if (Math.abs(m1 / 0.02 - 2) > 0.1 || Math.abs(m2 / m1 - 2) > 0.1) fail.push(`reverb mix not logarithmic: 0.02 -> ${m1} -> ${m2}`);
if (!/dB/.test(await p.textContent('#rvdb'))) fail.push('mix dB readout missing');

// clipping indicator: hot patch lights it red, a quiet one does not
await p.selectOption('#preset', { label: 'Gabber' }); await p.waitForTimeout(300);
await p.waitForTimeout(1800); // let any earlier peak hold expire
await p.fill('#master', '0.2'); await p.keyboard.press('Enter'); await p.waitForTimeout(450);
const quiet = await p.getAttribute('#led', 'class');
await p.fill('#master', '2'); await p.keyboard.press('Enter'); await p.waitForTimeout(500);
const hot = await p.getAttribute('#led', 'class'); const hotTxt = await p.textContent('#peaktxt');
if (!/ok/.test(quiet)) fail.push('quiet level should be green: ' + quiet);
if (!/clip/.test(hot) || !/CLIP/.test(hotTxt)) fail.push(`clip indicator: ${hot} ${hotTxt}`);
// FX panel: a rack nothing is sent to says so; turning a reverb up while its type is off picks a type;
// the function builder is announced next to the FX title
{
  const set = async (id, v) => { await p.fill(id, v); await p.press(id, 'Enter'); };
  if (!(await p.isVisible('#fxhead .fxnote'))) fail.push('no hint for the function builder');
  await p.selectOption('#fxtarget', '1');
  if (!(await p.textContent('#rackhint')).includes('No element uses rack A')) fail.push('no hint for an unused rack');
  await set('#rvmix', '0.3');
  if (await p.inputValue('#rvkind') !== 'room') fail.push('rack mix did not turn the reverb on');
  await p.locator('#elements tr:nth-child(2) select').last().selectOption('a');
  if (await p.textContent('#rackhint') !== '') fail.push('rack hint stays after routing an element');
  await p.selectOption('#fxtarget', '0'); await p.selectOption('#rvkind', 'off'); await set('#rvtime', '3');
  if (await p.inputValue('#rvkind') !== 'hall') fail.push('reverb time did not turn the reverb on');
  await p.dblclick('#fxtitle');
  if (!(await p.isVisible('#mathpanel'))) fail.push('double tap did not open the function builder');
}
await b.close(); srv.kill();
console.log('errors:', errs.length ? errs : 'none', '\nfailures:', fail.length ? fail : 'none');
process.exit(errs.length || fail.length ? 1 : 0);
