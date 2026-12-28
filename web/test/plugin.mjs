// The lab as the plugin's editor: with a host bridge present the page sends sounds to the host instead of
// playing audio, pushes bakes, restores a saved session and follows the host transport.
import { createRequire } from 'node:module';
import { spawn } from 'node:child_process';
import { readFileSync } from 'node:fs';
const require = createRequire(process.env.PW_REQUIRE ?? import.meta.url);
const { chromium } = require('playwright');
const srv = spawn('npx', ['vite', 'preview', '--port', '4177', '--strictPort'], { stdio: 'ignore' });
await new Promise(r => setTimeout(r, 2500));
const b = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required'] });
const p = await b.newPage({ viewport: { width: 1300, height: 900 } });
const errs = []; p.on('pageerror', e => errs.push(String(e))); p.on('console', m => m.type() === 'error' && errs.push(m.text()));
const fail = [];
// what the plugin's web view provides: sendToPlugin(object) / onPluginMessage(object), plus a spy on audio
await p.addInitScript(() => {
  window.__sent = [];
  window.sendToPlugin = m => window.__sent.push(m);
  window.__audio = 0;
  const A = window.AudioContext; window.AudioContext = function (...a) { window.__audio++; return new A(...a); };
});
await p.goto('http://localhost:4177/');
await p.waitForSelector('#params tr:nth-child(2) input');
await p.waitForTimeout(500);
const sent = () => p.evaluate(() => window.__sent);
let m = await sent();
if (!m.some(x => x.type === 'hello')) fail.push('no hello sent to the host');
if (!(await p.evaluate(() => document.body.classList.contains('in-plugin')))) fail.push('page did not switch to plugin mode');
if ((await p.textContent('#seqplay')) !== 'Sequencer on') fail.push('no sequencer switch in the plugin: ' + await p.textContent('#seqplay'));

// a key press plays through the host: a packed sound (10 x 43 + 388 numbers) and the velocity
await p.evaluate(() => { window.__sent.length = 0; });
await p.keyboard.press('a');
await p.waitForTimeout(200);
m = await sent();
const play = m.find(x => x.type === 'play');
if (!play) fail.push('key press sent no play message');
else if (play.data.length !== 10 * 43 + 388 || !(play.velocity > 0)) fail.push(`play message: ${play.data.length} numbers, vel ${play.velocity}`);
if (await p.evaluate(() => window.__audio)) fail.push('the page created a browser AudioContext inside the plugin');

// the host reports which build this is: shown in the header and the tab title
await p.evaluate(() => window.kdHostEvent('info', { version: '0.1.0', build: 'build 7 · abc1234' }));
if (!(await p.textContent('header h1')).includes('build 7 · abc1234')) fail.push('build id not shown in the header');

// a change pushes a bake (resolved sounds + the full state) after the debounce
await p.evaluate(() => { window.__sent.length = 0; });
await p.selectOption('#preset', { index: 3 });
await p.waitForTimeout(600);
const bake = (await sent()).find(x => x.type === 'bake');
if (!bake) fail.push('no bake sent after a change');
else {
  const bundle = JSON.parse(bake.bundle), state = JSON.parse(bake.state);
  if (bundle.format !== 'kick-lab-baked' || !bundle.sounds.length || bundle.sounds.some(s => s.length !== 10 * 43 + 388)) fail.push('bundle shape');
  if (!Array.isArray(state.patch) || !state.seq) fail.push('state is not a patch file');
}

// the host restores a saved session
const saved = await p.evaluate(() => { const s = JSON.parse(window.__sent.find(x => x.type === 'bake').state); s.name = 'restored session'; s.master = 0.55; return JSON.stringify(s); });
await p.evaluate(s => window.onPluginMessage({ type: 'restore', state: s }), saved);
await p.waitForTimeout(200);
if ((await p.inputValue('#master')) !== '0.55') fail.push('restore did not apply the saved state: master ' + await p.inputValue('#master'));

// host parameters: after `hello` the plugin says what the DAW holds; then both directions
const ids = readFileSync(new URL('../../spec/host_params.txt', import.meta.url), 'utf8').trim().split('\n');
const params = async () => Object.assign({}, ...(await sent()).filter(x => x.type === 'params').map(x => x.values));
const host = async values => { await p.evaluate(() => { window.__sent.length = 0; }); await p.evaluate(v => window.onPluginMessage({ type: 'params', values: v }), values); await p.waitForTimeout(400); };
// the restored session differs from the DAW's defaults, so everything is offered to it
await host({});
let got = await params();
const missing = ids.filter(id => !(id in got)), unknown = Object.keys(got).filter(id => !ids.includes(id));
if (missing.length || unknown.length) fail.push(`parameter ids: missing ${missing.slice(0, 5)}, unknown ${unknown.slice(0, 5)}`);
// a control moved on the page reaches the DAW, and only that one
await p.evaluate(() => { window.__sent.length = 0; });
await p.fill('#swing', '20'); await p.dispatchEvent('#swing', 'change');
got = await params();
if (Object.keys(got).join() !== 'swing' || Math.abs(got.swing - 0.2) > 1e-9) fail.push('swing to the DAW: ' + JSON.stringify(got));
await p.waitForTimeout(400); // let that change's bake go out
// the sequencer switch: page to DAW and back
await p.evaluate(() => { window.__sent.length = 0; });
await p.click('#seqplay');
got = await params();
if (JSON.stringify(got) !== '{"seq_on":0}' || (await p.textContent('#seqplay')) !== 'Sequencer off') fail.push('sequencer off: ' + JSON.stringify(got));
await host({ seq_on: 1 });
if ((await p.textContent('#seqplay')) !== 'Sequencer on' || (await sent()).some(x => x.type === 'params')) fail.push('sequencer on from the DAW not shown');
// DAW moves show on the page and are not sent back
await host({ rv_mix: 0.5, rv_kind: 1, q_kind: 3, sA2_on: 1, swing: 0.1 });
if ((await p.inputValue('#rvmix')) !== '0.5' || (await p.inputValue('#rvkind')) !== 'room' || (await p.inputValue('#swing')) !== '10') fail.push('DAW effect values not shown: ' + [await p.inputValue('#rvmix'), await p.inputValue('#rvkind'), await p.inputValue('#swing')]);
if (!(await p.locator('#seqgrid .stepbtn').nth(1).evaluate(b => b.classList.contains('on')))) fail.push('DAW step on not shown');
if ((await sent()).some(x => x.type === 'params')) fail.push('DAW values echoed back: ' + JSON.stringify(await params()));
if ((await sent()).some(x => x.type === 'bake')) fail.push('a DAW effect move re-baked (the plugin already plays it)');
// note controls change the sounds, so they do re-bake
await host({ pitch: 50 });
await p.waitForTimeout(300);
if ((await p.inputValue('#pscale')) !== '50' || !(await sent()).some(x => x.type === 'bake')) fail.push('DAW pitch scale not applied and re-baked');

// reopening the window: the saved preset is selected again
const preset = await p.locator('#preset option').nth(5).textContent();
await p.selectOption('#preset', { index: 5 });
await p.waitForTimeout(600);
const session = (await sent()).filter(x => x.type === 'bake').pop().state;
await p.reload();
await p.waitForSelector('#params tr:nth-child(2) input');
await p.waitForTimeout(500);
await p.evaluate(s => window.onPluginMessage({ type: 'restore', state: s }), session);
const scrolled = await p.evaluate(() => window.scrollY);
if (scrolled) fail.push(`restoring a session scrolled the window by ${scrolled}px`);
const shown = await p.locator('#preset option:checked').textContent();
if (shown !== preset) fail.push(`preset after reopening: "${shown}", was "${preset}"`);
if ((await p.locator('.pbrow.cur .pbname').textContent().catch(() => '')) !== preset) fail.push('patch browser lost the current preset');

// the host transport drives the playhead: beat 5.5 = bar 2 (chain A), 16th number 7 (index 6)
await p.evaluate(() => window.onPluginMessage({ type: 'transport', playing: true, beat: 5.5 }));
const now = await p.locator('#seqgrid .stepbtn').evaluateAll(bs => bs.flatMap((b, i) => (b.classList.contains('now') ? [i] : [])));
if (now.join() !== '6') fail.push('playhead at ' + now.join() + ', expected 6');
await p.evaluate(() => window.onPluginMessage({ type: 'transport', playing: false, beat: 0 }));
if ((await p.locator('#seqgrid .stepbtn.now').count()) !== 0) fail.push('playhead not cleared on stop');

// MIDI controllers from the host go through the same CC map: CC1 -> mod knob, and the change is re-baked
await p.evaluate(() => { window.__sent.length = 0; });
await p.evaluate(() => window.onPluginMessage({ type: 'midi', cc: 1, value: 127 }));
if ((await p.textContent('#kval')) !== '1.00') fail.push('host CC1 did not turn the mod knob: ' + await p.textContent('#kval'));
await p.waitForTimeout(600);
if (!(await sent()).some(x => x.type === 'bake')) fail.push('host CC change was not re-baked');

// exports go to the host instead of a download; the chip then starts a native drag of the saved file
for (const [id, riff, tag] of [['#wav', 'RIFF', 'WAVE'], ['#aiff', 'FORM', 'AIFF'], ['#seqwav', 'RIFF', 'WAVE']]) {
  await p.evaluate(() => { window.__sent.length = 0; });
  await p.click(id);
  await p.waitForFunction(() => window.__sent.some(x => x.type === 'export'), null, { timeout: 20000 });
  const ex = (await sent()).find(x => x.type === 'export');
  const head = Buffer.from(ex.data.slice(0, 24), 'base64').toString('latin1');
  if (!ex.name || head.slice(0, 4) !== riff || head.slice(8, 12) !== tag) fail.push(`${id}: export message ${ex.name} header ${JSON.stringify(head.slice(0, 12))}`);
  if ((await p.locator('#dragchip').isHidden()) || !(await p.textContent('#dragchip')).includes(ex.name)) fail.push(`${id}: drag chip not shown for ${ex.name}`);
  await p.evaluate(() => { window.__sent.length = 0; });
  await p.locator('#dragchip').dispatchEvent('pointerdown', { button: 0 });
  if ((await sent()).some(x => x.type === 'drag')) fail.push(`${id}: drag started before the host saved the file`);
  await p.evaluate(m => window.onPluginMessage({ type: 'exported', name: m.name, path: '/tmp/kick-lab-exports/' + m.name }), ex);
  await p.locator('#dragchip').dispatchEvent('pointerdown', { button: 0 });
  const dr = (await sent()).find(x => x.type === 'drag');
  if (!dr || dr.path !== '/tmp/kick-lab-exports/' + ex.name) fail.push(`${id}: drag message ${JSON.stringify(dr)}`);
}

if (errs.length) fail.push('page errors: ' + errs.slice(0, 3).join(' | '));
console.log(fail.length ? fail : 'plugin editor ok');
srv.kill(); await b.close();
process.exit(fail.length ? 1 : 0);
