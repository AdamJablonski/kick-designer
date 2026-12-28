// Sequencer panel: pattern buttons, chain, the 16-step grid (note, velocity, probability, ratchet, nudge,
// p-locks) and pattern tools. Playback lives in transport.ts; this only edits `lab.seq`.
import { Recorder, capture } from '../capture';
import { noteLabel } from '../notes';
import { MAX_CHORD, PATTERN_NAMES, Step, newPattern, parseChord, stepNotes } from '../seq';
import { changed, lab, setEdit, syncLocks } from '../state';
import { $, attachDrag, cell, clamp, num, rng, status } from '../ui';

const pat = () => lab.seq.patterns[lab.seq.edit];

/** Numeric step rows: label, field, range, drag step, tooltip. */
const ROWS: [string, keyof Step, number, number, number, string][] = [
  ['note', 'note', -36, 36, 10, 'Semitones above the patch (pitch scaling applies), or the kit key'],
  ['vel', 'vel', 0.05, 1, 200, 'Velocity'],
  ['prob', 'prob', 0, 1, 200, 'Chance the step plays'],
  ['rat', 'ratchet', 1, 4, 30, 'Ratchet: hits inside the step (roll)'],
  ['nudge', 'nudge', -0.5, 0.5, 300, 'Micro-timing, fraction of a 16th (- early, + late)'],
];

export function renderSeq() {
  syncLocks();
  const t = $<HTMLTableElement>('seqgrid');
  t.innerHTML = '';
  const head = t.insertRow();
  const h = document.createElement('th'); h.textContent = `step · ${PATTERN_NAMES[lab.seq.edit]}`; head.appendChild(h);
  pat().steps.forEach((st, i) => {
    const b = document.createElement('button'); b.className = 'stepbtn' + (st.on ? ' on' : '') + (i % 4 === 0 ? ' beat' : '');
    b.textContent = String(i + 1);
    b.onclick = e => {
      if (e.shiftKey) {
        // Shift-click: the last played note goes on this step, and the panels show the step's sound (its locks)
        st.note = lab.chord[0]; st.chord = lab.chord.length > 1 ? lab.chord.slice(1, MAX_CHORD) : undefined; st.morph = undefined; st.on = true;
        setEdit({ kind: 'lockstep', pattern: lab.seq.edit, step: i });
        renderSeq(); changed();
        return;
      }
      st.on = !st.on;
      renderSeq(); changed();
    };
    cell(head.insertCell(), b);
  });
  for (const [label, key, lo, hi, per, tip] of ROWS) {
    const tr = t.insertRow();
    const th = document.createElement('th'); th.textContent = label; th.title = tip; tr.appendChild(th);
    pat().steps.forEach(st => {
      const inp = document.createElement('input');
      const isInt = key === 'note' || key === 'ratchet';
      const noteText = () => (st.morph ? 'M' : stepNotes(st).join(','));
      const noteTip = () => (st.morph ? 'Morph step: glides from the previous note step to the next one (Aphex mode). Type a number to make it a note again' : stepNotes(st).length > 1 ? `Chord ${noteLabel(stepNotes(st))}: plays together, or strummed with a ratchet` : noteLabel([st.note]) + ' · type "0,2,4" for a chord');
      inp.value = key === 'note' ? noteText() : String(st[key]);
      if (key === 'note') inp.title = noteTip();
      inp.onchange = () => {
        if (key === 'note' && /[,;\s]/.test(inp.value.trim())) {
          // a chord: "0,2,4" (first note = the step's note), played together or strummed with a ratchet
          const c = parseChord(inp.value);
          if (!c) { status(`chord: type up to ${MAX_CHORD} notes separated by commas, e.g. 0,4,7`); inp.value = noteText(); return; }
          st.morph = undefined; st.note = c[0]; st.chord = c.length > 1 ? c.slice(1) : undefined;
          inp.value = noteText(); inp.title = noteTip();
          if (lab.edit.kind === 'lock' && lab.edit.pattern === lab.seq.edit && st === pat().steps[lab.edit.step]) { setEdit({ kind: 'lockstep', pattern: lab.edit.pattern, step: lab.edit.step }); return; }
          changed(); return;
        }
        if (key === 'note' && /^\s*m\s*$/i.test(inp.value)) {
          // morph step: needs the per-note variations of Aphex mode to glide between
          if (!lab.aphex.on) { status('morph steps (M) need Aphex mode: every note then has its own variation to glide between'); inp.value = st.morph ? 'M' : String(st.note); return; }
          st.morph = true; inp.value = 'M'; inp.title = 'Morph step'; changed(); return;
        }
        if (key === 'note') { st.morph = undefined; st.chord = undefined; }
        const v = clamp(num(inp.value, st[key] as number), lo, hi);
        (st as any)[key] = isInt ? Math.round(v) : +v.toFixed(3);
        inp.value = String(st[key]); if (key === 'note') inp.title = noteTip();
        // the step's locks are relative to its note's sound (kit slot or patch): reopen them on the new one
        if (key === 'note' && lab.edit.kind === 'lock' && lab.edit.pattern === lab.seq.edit && st === pat().steps[lab.edit.step]) { setEdit({ kind: 'lockstep', pattern: lab.edit.pattern, step: lab.edit.step }); return; }
        changed();
      };
      attachDrag(inp, (v0, dy, fine) => {
        const v = clamp(v0 + (dy * (isInt ? 1 : hi - lo)) / (per * (fine ? 5 : 1)), lo, hi);
        return isInt ? Math.round(v) : +v.toFixed(2);
      });
      cell(tr.insertCell(), inp);
    });
  }
  // p-lock buttons
  const tr = t.insertRow();
  const th = document.createElement('th'); th.textContent = 'P'; th.title = 'Parameter locks: click to edit this step\'s locks, Shift-click to clear'; tr.appendChild(th);
  pat().steps.forEach((st, i) => {
    const b = document.createElement('button');
    const n = st.locks ? Object.keys(st.locks).length : 0;
    const cur = lab.edit.kind === 'lock' && lab.edit.pattern === lab.seq.edit && lab.edit.step === i;
    b.className = 'pbtn' + (n ? ' has' : '') + (cur ? ' cur' : '');
    b.textContent = n ? String(n) : '·';
    b.title = n ? Object.entries(st.locks!).map(([k, v]) => `${k} = ${+v.toPrecision(4)}`).join('\n') : 'no locks';
    b.onclick = e => {
      if (e.shiftKey) { st.locks = undefined; if (cur) setEdit({ kind: 'base' }); else changed(); return; }
      setEdit(cur ? { kind: 'base' } : { kind: 'lockstep', pattern: lab.seq.edit, step: i });
    };
    cell(tr.insertCell(), b);
  });
  $<HTMLInputElement>('bpm').value = String(lab.seq.bpm);
  $<HTMLInputElement>('swing').value = String(Math.round(lab.seq.swing * 100));
  $<HTMLInputElement>('chain').value = lab.seq.chain;
  document.querySelectorAll<HTMLButtonElement>('#patbtns .patbtn').forEach((b, i) => b.classList.toggle('cur', i === lab.seq.edit));
}

/** Refresh the p-lock buttons' counts and tooltips without rebuilding the grid (safe during a drag). */
export function refreshLocks() {
  syncLocks();
  document.querySelectorAll<HTMLButtonElement>('#seqgrid .pbtn').forEach((b, i) => {
    const st = pat().steps[i], n = st?.locks ? Object.keys(st.locks).length : 0;
    b.classList.toggle('has', n > 0); b.textContent = n ? String(n) : '·';
    b.title = n ? Object.entries(st.locks!).map(([k, v]) => `${k} = ${+v.toPrecision(4)}`).join('\n') : 'no locks';
  });
}

/** Light the playing step (pattern < 0 clears). */
export function showPlayhead(pattern: number, step: number) {
  document.querySelectorAll<HTMLElement>('#seqgrid .stepbtn').forEach((b, i) =>
    b.classList.toggle('now', pattern === lab.seq.edit && i === step));
}

export function bindSequencer() {
  const pb = $('patbtns');
  [...PATTERN_NAMES].forEach((n, i) => {
    const b = document.createElement('button'); b.className = 'patbtn'; b.textContent = n;
    b.onclick = () => { lab.seq.edit = i; if (lab.edit.kind === 'lock') setEdit({ kind: 'base' }); renderSeq(); };
    pb.appendChild(b);
  });
  const copyto = $<HTMLSelectElement>('copyto');
  [...PATTERN_NAMES].forEach((n, i) => copyto.add(new Option(`→ ${n}`, String(i))));
  $('copybtn').onclick = () => {
    const to = +copyto.value;
    lab.seq.patterns[to] = structuredClone(pat());
    renderSeq(); changed();
  };
  const bpm = $<HTMLInputElement>('bpm'), swing = $<HTMLInputElement>('swing'), chain = $<HTMLInputElement>('chain');
  bpm.onchange = () => { lab.seq.bpm = clamp(num(bpm.value, 124), 40, 300); renderSeq(); changed(); };
  swing.onchange = () => { lab.seq.swing = clamp(num(swing.value, 0), 0, 50) / 100; renderSeq(); changed(); };
  chain.onchange = () => { lab.seq.chain = chain.value.toUpperCase().replace(/[^ABCD]/g, '') || PATTERN_NAMES[lab.seq.edit]; renderSeq(); changed(); };
  attachDrag(bpm, (v0, dy, fine) => +clamp(v0 + dy / (fine ? 20 : 4), 40, 300).toFixed(1));
  attachDrag(swing, (v0, dy) => Math.round(clamp(v0 + dy / 4, 0, 50)));
  $('seqclear').onclick = () => { lab.seq.patterns[lab.seq.edit] = newPattern(); if (lab.edit.kind === 'lock') setEdit({ kind: 'base' }); renderSeq(); changed(); };
  $('seqrnd').onclick = () => {
    // downbeats likely, offbeats sometimes; notes from a small random set (nice with Aphex mode or a kit);
    // a few steps get probability < 1, ratchets or a nudge
    const r = rng((Math.random() * 1e9) | 0);
    const pool = Array.from({ length: 3 + Math.floor(r() * 4) }, () => Math.floor(r() * 15) - 2);
    pat().steps.forEach((st, i) => {
      st.on = r() < (i % 4 === 0 ? 0.85 : i % 2 === 0 ? 0.35 : 0.22);
      st.note = i % 4 === 0 && r() < 0.6 ? 0 : pool[Math.floor(r() * pool.length)];
      st.vel = +(i % 4 === 0 ? 0.85 + 0.15 * r() : 0.45 + 0.45 * r()).toFixed(2);
      st.prob = i % 4 === 0 || r() < 0.7 ? 1 : +(0.4 + 0.5 * r()).toFixed(2);
      st.ratchet = r() < 0.08 ? 2 + Math.floor(r() * 3) : 1;
      st.nudge = r() < 0.15 ? +((r() - 0.5) * 0.3).toFixed(2) : 0;
      st.locks = undefined; st.ghost = undefined; st.morph = undefined;
    });
    renderSeq(); changed();
  };
}

/** Capture button: the last played phrase becomes patterns A.. and the chain (other patterns stay). */
export function bindCapture(rec: Recorder) {
  $('seqcap').onclick = () => {
    const keep = $<HTMLInputElement>('capbpm').checked;
    const c = capture(rec.phrase(), { bpm: keep ? lab.seq.bpm : undefined, hintBpm: lab.seq.bpm, feel: $<HTMLInputElement>('capfeel').checked, anchor: rec.anchored });
    if (!c) { status('capture: play at least two hits first (keys or MIDI)'); return; }
    if (lab.edit.kind === 'lock') setEdit({ kind: 'base' });
    c.patterns.forEach((p, i) => (lab.seq.patterns[i] = p));
    lab.seq.bpm = c.bpm; lab.seq.chain = c.chain; lab.seq.edit = 0;
    rec.anchored = false; // the next capture searches for the bar line again
    renderSeq(); changed();
    status(`captured ${c.hits} hits · ${c.bars} bar${c.bars > 1 ? 's' : ''}${c.dropped ? ` (first 4 kept, ${c.dropped} hits dropped)` : ''} · ${c.bpm} BPM ${c.detected ? 'detected' : 'kept'} · chain ${c.chain} · timing off the grid by ${(c.error * 100).toFixed(0)} % of a 16th on average`);
  };
}
