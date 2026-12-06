// Sequencer, Aphex mode, pitch scaling and loop export, in a real (headless) browser.
import { createRequire } from 'node:module';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
const require = createRequire(process.env.PW_REQUIRE ?? import.meta.url);
const { chromium } = require('playwright');
const outDir = process.argv[2] ?? '.';
const srv = spawn('npx', ['vite', 'preview', '--port', '4175', '--strictPort'], { stdio: 'ignore' });
await new Promise(r => setTimeout(r, 2500));
const b = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required'] });
const p = await b.newPage({ viewport: { width: 1300, height: 900 }, acceptDownloads: true });
const errs = []; p.on('pageerror', e => errs.push(String(e))); p.on('console', m => m.type() === 'error' && errs.push(m.text()));
const fail = [];
await p.goto('http://localhost:4175/');
await p.waitForSelector('#seqgrid .stepbtn');

/** Export the last played note as WAV and return its 24-bit samples. */
async function exportNote(name) {
  const [d] = await Promise.all([p.waitForEvent('download'), p.click('#wav')]);
  const f = `${outDir}/${name}.wav`; await d.saveAs(f);
  const buf = fs.readFileSync(f), n = (buf.length - 44) / 6, s = new Float64Array(n); // stereo: left channel
  for (let i = 0; i < n; i++) s[i] = buf.readIntLE(44 + 6 * i, 3) / 8388607;
  return s;
}
const rel = (a, c) => { // relative RMS difference over the common length
  const n = Math.min(a.length, c.length); let d = 0, e = 0;
  for (let i = 0; i < n; i++) { d += (a[i] - c[i]) ** 2; e += a[i] ** 2; }
  return Math.sqrt(d / Math.max(e, 1e-12));
};
const play = async key => { await p.mouse.click(5, 890); await p.waitForTimeout(250); await p.keyboard.press(key); await p.waitForTimeout(200); };

// presets are grouped (optgroups) and include the new families
const groups = await p.$$eval('#preset optgroup', g => g.map(x => x.label));
for (const g of ['Bass guitar', 'Deep drums', 'Minimal / FM altered', 'Hybrid stacks'])
  if (!groups.includes(g)) fail.push('missing preset group ' + g);
const nBass = await p.$$eval('#preset optgroup[label="Bass guitar"] option', o => o.length);
if (nBass !== 10) fail.push('bass presets: ' + nBass);

// 1. pitch scaling: at 50 %, key D (+4 st) sounds like key S (+2 st) at 100 %
await p.selectOption('#preset', { label: 'Sub only' }); await p.waitForTimeout(300);
await play('s'); const s100 = await exportNote('s100');
await p.fill('#pscale', '50'); await p.keyboard.press('Enter');
await play('d'); const d50 = await exportNote('d50');
if (rel(s100, d50) > 1e-6) fail.push('pitch 50 %: +4 st should equal +2 st at 100 %, rel diff ' + rel(s100, d50));
await play('s'); const s50 = await exportNote('s50');
if (rel(s100, s50) < 0.05) fail.push('pitch 50 %: +2 st should differ from 100 %');
await p.fill('#pscale', '0'); await p.keyboard.press('Enter');
await play('a'); const a0 = await exportNote('a0');
await play('s'); const sp0 = await exportNote('sp0');
if (rel(a0, sp0) > 1e-6) fail.push('pitch 0 %: every key should be identical');

// 2. Aphex mode: (still at pitch 0 %) every note is its own drum, deterministically
await p.check('#aphex');
await play('a'); const ax1 = await exportNote('ax1');
await play('s'); const sx1 = await exportNote('sx1');
await play('a'); const ax2 = await exportNote('ax2');
if (rel(ax1, sx1) < 0.1) fail.push('aphex: notes a and s should differ, rel ' + rel(ax1, sx1).toFixed(3));
if (rel(ax1, ax2) > 1e-6) fail.push('aphex: the same note should repeat exactly, rel ' + rel(ax1, ax2));
if (rel(ax1, a0) < 0.05) fail.push('aphex: variation should differ from the plain patch');
await p.click('#apreroll'); await play('a'); const ax3 = await exportNote('ax3');
if (rel(ax1, ax3) < 0.05) fail.push('aphex reroll should change the note');
// chord in aphex mode: both variations, rendered together
await p.mouse.click(5, 890); await p.waitForTimeout(250);
await p.keyboard.down('a'); await p.keyboard.down('s'); await p.keyboard.up('a'); await p.keyboard.up('s');
const chordLabel = await p.textContent('#lastnote');
if (!/C D/.test(chordLabel)) fail.push('aphex chord label ' + chordLabel);
await exportNote('aphexchord');

// 3. sequencer: shift-click sets a step to the last played note; play lights the playhead and the meter
await play('d');
await p.click('#seqgrid .stepbtn >> nth=2', { modifiers: ['Shift'] });
const n2 = await p.inputValue('#seqgrid tr:nth-child(2) td:nth-child(4) input');
if (n2 !== '4') fail.push('shift-click step note: ' + n2);
if (!(await p.getAttribute('#seqgrid .stepbtn >> nth=2', 'class')).includes('on')) fail.push('shift-click should enable the step');
await p.fill('#pscale', '100'); await p.keyboard.press('Enter');
await p.click('#seqplay'); await p.waitForTimeout(1500);
const now = await p.locator('#seqgrid .stepbtn.now').count();
const led = await p.getAttribute('#led', 'class');
if (now !== 1) fail.push('playhead steps lit: ' + now);
if (!/ok|hot|clip/.test(led)) fail.push('meter silent while sequencer plays: ' + led);
if (await p.textContent('#seqplay') !== 'Stop') fail.push('play button label');
await p.click('#seqplay'); await p.waitForTimeout(100);
if (await p.locator('#seqgrid .stepbtn.now').count() !== 0) fail.push('playhead after stop');

// 4. loop export: exactly one bar at the set tempo
await p.fill('#bpm', '120'); await p.keyboard.press('Enter');
const [ld] = await Promise.all([p.waitForEvent('download'), p.click('#seqwav')]);
await ld.saveAs(outDir + '/loop.wav');
const frames = (fs.statSync(outDir + '/loop.wav').size - 44) / 6; // 24-bit stereo
if (frames !== 96000) fail.push('loop length at 120 BPM should be 2 s (96000 frames): ' + frames);
if (!/_loop_A_120bpm_aphex\.wav$/.test(ld.suggestedFilename())) fail.push('loop name ' + ld.suggestedFilename());
// random pattern + clear
await p.click('#seqclear');
if (await p.locator('#seqgrid .stepbtn.on').count() !== 0) fail.push('clear left steps on');
await p.click('#seqrnd');
if (await p.locator('#seqgrid .stepbtn.on').count() === 0) fail.push('random pattern is empty');

await b.close(); srv.kill();
console.log('errors:', errs.length ? errs : 'none', '\nfailures:', fail.length ? fail : 'none');
process.exit(errs.length || fail.length ? 1 : 0);
