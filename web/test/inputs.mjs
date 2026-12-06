// Every manually editable field must accept typed values like "0.03" and "-0.5" with real key presses
// ('.' ',' and digits are also play / mod-knob keys, so the global key handler must leave them alone).
import { createRequire } from 'node:module';
import { spawn } from 'node:child_process';
const require = createRequire(process.env.PW_REQUIRE ?? import.meta.url);
const { chromium } = require('playwright');
const srv = spawn('npx', ['vite', 'preview', '--port', '4175', '--strictPort'], { stdio: 'ignore' });
await new Promise(r => setTimeout(r, 2500));
const b = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required'] });
const p = await b.newPage({ viewport: { width: 1300, height: 800 } });
const errs = []; p.on('pageerror', e => errs.push(String(e))); p.on('console', m => m.type() === 'error' && errs.push(m.text()));
const fail = [];
await p.goto('http://localhost:4175/');
await p.waitForSelector('#params tr:nth-child(2) input');
await p.selectOption('#preset', '0'); await p.waitForTimeout(300);

// every text-like / number input, static and dynamic, in every panel (open all <details> first)
await p.evaluate(() => document.querySelectorAll('details').forEach(d => (d.open = true)));
const tag = () => p.evaluate(() => {
  const all = [...document.querySelectorAll('input')].filter(i => !['checkbox', 'radio', 'file', 'range', 'button'].includes(i.type) && i.offsetParent);
  all.forEach((el, i) => el.setAttribute('data-t', String(i)));
  return all.map((el, i) => ({ i, id: el.id, type: el.type, where: el.closest('table')?.id || el.closest('[id]')?.id || '' }));
});
const list = await tag();
console.log(`${list.length} inputs`);
let tested = 0;
for (const { i, id, type, where } of list) {
  const name = id || `${where}#${i}`;
  for (const typed of type === 'number' ? ['0.03', '-0.5'] : ['0.03', '-0.5', '0,03']) {
    const sel = `[data-t="${i}"]`;
    if (!(await p.locator(sel).count())) break; // panel re-rendered after a commit: element ids stay stable per input, retag below
    const before = await p.evaluate(() => document.querySelector('#lastnote')?.textContent ?? '');
    await p.evaluate(s => { const el = document.querySelector(s); el.focus(); el.select?.(); }, sel);
    await p.keyboard.press('Backspace');
    await p.keyboard.type(typed);
    const shown = await p.locator(sel).inputValue().catch(() => null);
    if (shown !== null) {
      // a number field normalises ',' on some locales; accept 0.03 or 0,03
      const ok = shown === typed || (typed === '0,03' && shown === '0.03') || (typed === '0,03' && shown === '');
      if (!ok && type !== 'text') fail.push(`${name}: typed ${typed}, field shows "${shown}"`);
      if (type === 'text' && !shown.includes(typed.replace(',', '.').slice(-2)) && !shown.includes(typed.slice(-2))) fail.push(`${name}: typed ${typed}, field shows "${shown}"`);
    }
    const after = await p.evaluate(() => document.querySelector('#lastnote')?.textContent ?? '');
    if (after !== before) fail.push(`${name}: typing ${typed} played a note (${before} -> ${after})`);
    await p.keyboard.press('Enter');
    await p.waitForTimeout(20);
    tested++;
    await tag(); // re-tag: panels rebuild their tables on commit; order stays the same
    if (typed === '0.03' && type === 'number') {
      const v = await p.locator(`[data-t="${i}"]`).inputValue();
      const lo = await p.locator(`[data-t="${i}"]`).getAttribute('min');
      if (!Number.isFinite(parseFloat(v))) fail.push(`${name}: after commit "${v}" is not a number`);
      else if (lo !== null && +lo <= 0.03 && ['rvmix', 'rvdamp', 'bhard', 'blayer', 'btone', 'duck', 'apdepth'].includes(id) && Math.abs(parseFloat(v) - 0.03) > 1e-9) fail.push(`${name}: 0.03 committed as ${v}`);
    }
  }
}
// the play keys still reach the keyboard handler from a number field
await p.evaluate(() => { const e = document.querySelector('#vel'); e.focus(); });
const n0 = await p.evaluate(() => document.querySelector('#oct').value);
await p.keyboard.press('x');
const n1 = await p.evaluate(() => document.querySelector('#oct').value);
if (n0 === n1) fail.push('x no longer changes the octave from a focused number field');
if (errs.length) fail.push('page errors: ' + errs.slice(0, 3).join(' | '));
console.log(`${tested} entries typed`, fail.length ? fail : 'all ok');
srv.kill(); await b.close();
process.exit(fail.length ? 1 : 0);
