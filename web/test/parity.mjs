// The host sequencer must play what the lab plays: export "Loop WAV" from the lab and render the saved
// patch file with `kd-render --loop`; the two should match closely (same events, same engine).
// Needs target/release/kd-render (cargo build --release -p kd-host).
import { createRequire } from 'node:module';
import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
const require = createRequire(process.env.PW_REQUIRE ?? import.meta.url);
const { chromium } = require('playwright');
const out = process.argv[2] ?? '.';
const bin = new URL('../../target/release/kd-render', import.meta.url).pathname;
const srv = spawn('npx', ['vite', 'preview', '--port', '4176', '--strictPort'], { stdio: 'ignore' });
await new Promise(r => setTimeout(r, 2500));
const b = await chromium.launch();
const p = await b.newPage({ acceptDownloads: true });
const fail = [];
await p.goto('http://localhost:4176/');
await p.waitForSelector('#params tr:nth-child(2) input');
await p.selectOption('#preset', { label: 'Minimal · clave' }); await p.waitForTimeout(200);
await p.selectOption('#rvkind', 'hall');
await p.fill('#bpm', '120'); await p.press('#bpm', 'Enter');
await p.fill('#swing', '20'); await p.press('#swing', 'Enter');
await p.click('#seqclear');
for (const s of [0, 3, 6, 8, 10, 14]) await p.locator('#seqgrid .stepbtn').nth(s).click();
const cell = (row, col, v) => p.locator(`#seqgrid tr:nth-child(${row}) td:nth-child(${col + 1}) input`).fill(String(v)).then(() => p.keyboard.press('Enter'));
await cell(3, 4, 0.5);  // vel of step 4 (1-based) ... shapes the accents
await cell(5, 7, 3);    // ratchet 3 on step 7
await cell(6, 9, 0.2);  // nudge on step 9
await cell(2, 11, 5);   // note 5 on step 11
await p.locator('#elements tr:nth-child(2) td:nth-child(11) input').fill('0.8'); await p.keyboard.press('Enter');
await p.locator('#elements tr:nth-child(2) td:nth-child(10) input').fill('0.3'); await p.keyboard.press('Enter'); // pan + width: the host must widen like the lab
const dl = async id => { const [d] = await Promise.all([p.waitForEvent('download'), p.click(id)]); const f = `${out}/${id.slice(1)}.dl`; await d.saveAs(f); return f; };
const wavF = await dl('#seqwav'), patchF = await dl('#save');
const host = `${out}/host.wav`;
const r = spawnSync(bin, [patchF, host, '--loop'], { encoding: 'utf8' });
if (r.status !== 0) fail.push('kd-render --loop failed: ' + r.stderr);
else {
  const rd = f => { const buf = fs.readFileSync(f); const n = Math.floor((buf.length - 44) / 6); const a = new Float64Array(n * 2); for (let i = 0; i < n * 2; i++) a[i] = buf.readIntLE(44 + 3 * i, 3) / 8388607; return a; };
  const A = rd(wavF), B = rd(host);
  if (A.length !== B.length) fail.push(`length differs: lab ${A.length / 2} host ${B.length / 2}`);
  else {
    let ea = 0, eb = 0, ed = 0;
    for (let i = 0; i < A.length; i++) { ea += A[i] ** 2; eb += B[i] ** 2; ed += (A[i] - B[i]) ** 2; }
    const rel = Math.sqrt(ed / ea);
    console.log(`frames ${A.length / 2} · energy lab ${ea.toFixed(2)} host ${eb.toFixed(2)} · difference ${(rel * 100).toFixed(2)} %`);
    if (!(ea > 0.01)) fail.push('lab loop is silent');
    if (!(rel < 0.02)) fail.push(`host loop differs from the lab by ${(rel * 100).toFixed(1)} %`);
  }
}
// the bundle the plugin receives (Bake) played the way a host drives it must match the lab's loop too
{
  const bakeF = await dl('#bake'), host2 = `${out}/baked.wav`;
  const r2 = spawnSync(bin, [bakeF, host2, '--baked'], { encoding: 'utf8' });
  if (r2.status !== 0) fail.push('kd-render --baked failed: ' + r2.stderr);
  else {
    const rd = f => { const buf = fs.readFileSync(f); const n = Math.floor((buf.length - 44) / 6); const a = new Float64Array(n * 2); for (let i = 0; i < n * 2; i++) a[i] = buf.readIntLE(44 + 3 * i, 3) / 8388607; return a; };
    const A = rd(wavF), B = rd(host2);
    if (Math.abs(A.length - B.length) > 8) fail.push(`baked length: lab ${A.length / 2} baked ${B.length / 2}`);
    else {
      let ea = 0, ed = 0; for (let i = 0; i < Math.min(A.length, B.length); i++) { ea += A[i] ** 2; ed += (A[i] - B[i]) ** 2; }
      const rel = Math.sqrt(ed / ea);
      console.log(`baked vs lab: difference ${(rel * 100).toFixed(2)} %`);
      if (!(rel < 0.02)) fail.push(`baked loop differs from the lab by ${(rel * 100).toFixed(1)} %`);
    }
  }
}
// morph steps in an Aphex chain: the baked bundle (per-bar morph sounds) must play what the lab's loop plays
{
  await p.check('#aphex'); await p.click('#seqclear');
  await p.fill('#chain', 'AAB'); await p.press('#chain', 'Enter');
  for (const s of [0, 8]) await p.locator('#seqgrid .stepbtn').nth(s).click();
  await p.locator('#seqgrid tr:nth-child(2) td:nth-child(10) input').fill('7'); await p.keyboard.press('Enter');
  for (const s of [3, 4, 5]) { await p.locator('#seqgrid .stepbtn').nth(s).click(); await p.locator(`#seqgrid tr:nth-child(2) td:nth-child(${s + 2}) input`).fill('m'); await p.keyboard.press('Enter'); }
  await p.locator('#patbtns .patbtn').nth(1).click();
  await p.locator('#seqgrid .stepbtn').nth(0).click();
  await p.locator('#seqgrid tr:nth-child(2) td:nth-child(2) input').fill('-5'); await p.keyboard.press('Enter');
  await p.locator('#patbtns .patbtn').nth(0).click();
  const wavM = await dl('#seqwav'), bakeM = await dl('#bake'), hostM = `${out}/baked_morph.wav`;
  const r3 = spawnSync(bin, [bakeM, hostM, '--baked'], { encoding: 'utf8' });
  if (r3.status !== 0) fail.push('kd-render --baked (morph) failed: ' + r3.stderr);
  else {
    const rd = f => { const buf = fs.readFileSync(f); const n = Math.floor((buf.length - 44) / 6); const a = new Float64Array(n * 2); for (let i = 0; i < n * 2; i++) a[i] = buf.readIntLE(44 + 3 * i, 3) / 8388607; return a; };
    const A = rd(wavM), B = rd(hostM);
    let ea = 0, ed = 0; for (let i = 0; i < Math.min(A.length, B.length); i++) { ea += A[i] ** 2; ed += (A[i] - B[i]) ** 2; }
    const rel = Math.sqrt(ed / ea);
    console.log(`morph chain, baked vs lab: difference ${(rel * 100).toFixed(2)} %`);
    if (!(ea > 0.01)) fail.push('morph loop is silent');
    if (!(rel < 0.02)) fail.push(`morph baked loop differs from the lab by ${(rel * 100).toFixed(1)} %`);
  }
}
// chords: together on one step, strummed on another; the host must play what the lab's loop plays
{
  await p.uncheck('#aphex'); await p.click('#seqclear'); await p.fill('#chain', 'A'); await p.press('#chain', 'Enter');
  for (const s of [0, 6]) await p.locator('#seqgrid .stepbtn').nth(s).click();
  const noteCell = s => p.locator(`#seqgrid tr:nth-child(2) td:nth-child(${s + 2}) input`);
  await noteCell(0).fill('0,4,7'); await p.keyboard.press('Enter');
  await noteCell(6).fill('0,3,7'); await p.keyboard.press('Enter');
  await p.locator('#seqgrid tr:nth-child(5) td:nth-child(8) input').fill('3'); await p.keyboard.press('Enter'); // ratchet 3 on step 7: strum
  const wavC = await dl('#seqwav'), bakeC = await dl('#bake'), hostC = `${out}/baked_chord.wav`;
  const r4 = spawnSync(bin, [bakeC, hostC, '--baked'], { encoding: 'utf8' });
  if (r4.status !== 0) fail.push('kd-render --baked (chord) failed: ' + r4.stderr);
  else {
    const rd = f => { const buf = fs.readFileSync(f); const n = Math.floor((buf.length - 44) / 6); const a = new Float64Array(n * 2); for (let i = 0; i < n * 2; i++) a[i] = buf.readIntLE(44 + 3 * i, 3) / 8388607; return a; };
    const A = rd(wavC), B = rd(hostC);
    let ea = 0, ed = 0; for (let i = 0; i < Math.min(A.length, B.length); i++) { ea += A[i] ** 2; ed += (A[i] - B[i]) ** 2; }
    const rel = Math.sqrt(ed / ea);
    console.log(`chord loop, baked vs lab: difference ${(rel * 100).toFixed(2)} %`);
    if (!(ea > 0.01)) fail.push('chord loop is silent');
    if (!(rel < 0.02)) fail.push(`chord baked loop differs from the lab by ${(rel * 100).toFixed(1)} %`);
  }
}
// element effect racks: two elements through differently set racks, lab against patch file and bundle
{
  const rd = f => { const buf = fs.readFileSync(f); const n = Math.floor((buf.length - 44) / 6); const a = new Float64Array(n * 2); for (let i = 0; i < n * 2; i++) a[i] = buf.readIntLE(44 + 3 * i, 3) / 8388607; return a; };
  const diff = (A, B) => { let ea = 0, ed = 0; for (let i = 0; i < Math.min(A.length, B.length); i++) { ea += A[i] ** 2; ed += (A[i] - B[i]) ** 2; } return Math.sqrt(ed / ea); };
  // a plain loop again: --loop knows nothing of chords
  await p.click('#seqclear');
  for (const s of [0, 3, 8, 11]) await p.locator('#seqgrid .stepbtn').nth(s).click();
  await p.check('#elements tr:nth-child(3) input[type=checkbox]');
  const before = rd(await dl('#seqwav'));
  const set = async (id, v) => { await p.fill(id, v); await p.press(id, 'Enter'); };
  await p.selectOption('#fxtarget', '1'); await p.selectOption('#rvkind', 'room'); await set('#rvmix', '0.6'); await set('#tnamt', '1');
  await p.selectOption('#fxtarget', '2'); await set('#gramt', '0.8');
  await p.selectOption('#fxtarget', '0');
  if (await p.inputValue('#gramt') !== '0') fail.push('rack settings leaked into the whole sound');
  await p.locator('#elements tr:nth-child(2) select').last().selectOption('a');
  await p.locator('#elements tr:nth-child(3) select').last().selectOption('b');
  const wavR = await dl('#seqwav'), patchR = await dl('#save'), bakeR = await dl('#bake');
  const A = rd(wavR), heard = diff(A, before);
  if (!(heard > 0.05)) fail.push(`racks are not heard (${(heard * 100).toFixed(1)} %)`);
  for (const [file, flag] of [[patchR, '--loop'], [bakeR, '--baked']]) {
    const host = `${out}/racks${flag}.wav`, r5 = spawnSync(bin, [file, host, flag], { encoding: 'utf8' });
    if (r5.status !== 0) { fail.push(`kd-render ${flag} (racks) failed: ${r5.stderr}`); continue; }
    const rel = diff(A, rd(host));
    console.log(`racks, ${flag} vs lab: difference ${(rel * 100).toFixed(2)} %`);
    if (!(rel < 0.02)) fail.push(`racks: ${flag} differs from the lab by ${(rel * 100).toFixed(1)} %`);
  }
}
console.log(fail.length ? fail : 'parity ok');
srv.kill(); await b.close();
process.exit(fail.length ? 1 : 0);
