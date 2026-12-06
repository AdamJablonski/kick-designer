// Kick Lab wiring: loads the engine, spec and presets, builds the panels and connects them to the audio
// side (Player, Transport, Offline). State lives in state.ts; panels in panels/*; pure models in
// engine/notes/seq/kit/mods. This file only wires: it owns no data model of its own.
import { encodeAiff, encodeWav, normalise, trimTail } from './audio_file';
import { Offline, SeqEvent, Sound, Stereo, defaultBeater, defaultReverb, defaults, emptyPatch } from './engine';
import { kitFromJson, kitToJson } from './kit';
import { ClockTempo, connectMidi } from './midi';
import { validMods, validWheel } from './mods';
import { noteLabel, noteName } from './notes';
import { bindBus, bindNotes, showBus, showNotes } from './panels/bus';
import { bindKit, presetSound, renderKit } from './panels/kit';
import { bindMods, renderMods, renderWheel } from './panels/mods';
import { bindResults } from './panels/results';
import { bindSequencer, refreshLocks, renderSeq, showPlayhead } from './panels/sequencer';
import { bindBeater, renderSoundPanels } from './panels/sound';
import { Player } from './player';
import { PATTERN_NAMES, barDur, barHits, chainOf, normaliseSeq } from './seq';
import { Preset, changed, editing, initLab, lab, noteSound, onChange, previewSound, setEdit } from './state';
import { Transport } from './transport';
import { $, attachDrag, clamp, download, downloadJson, linDrag, num, pickJson, safeName, status } from './ui';
import { drawSpec, drawWave } from './viz';

const base = import.meta.env.BASE_URL;
const wasm = await (await fetch(base + 'kd_wasm.wasm')).arrayBuffer();
initLab(await (await fetch(base + 'methods.json')).json(), (await (await fetch(base + 'presets.json')).json()).presets);

// ---- level meter / clipping indicator --------------------------------------------------------
let peakHold = 0, peakAt = 0;
function showPeak(p: number) {
  const now = performance.now();
  if (p <= 0.0005 && now - peakAt < 1500) return;
  if (p >= peakHold || now - peakAt > 1500) { peakHold = p; peakAt = now; }
  paintMeter();
}
function paintMeter() {
  const p = peakHold, txt = $('peaktxt');
  $('led').className = 'led ' + (p > 1 ? 'clip' : p > 0.7 ? 'hot' : p > 0.0005 ? 'ok' : '');
  txt.textContent = p > 0.0005 ? `${p > 1 ? 'CLIP ' : ''}${(20 * Math.log10(p)).toFixed(1)} dB` : '— dB';
  txt.className = p > 1 ? 'clip' : '';
}
setInterval(() => { if (peakHold > 0 && performance.now() - peakAt > 1500) { peakHold = 0; paintMeter(); } }, 250);

// ---- audio ----------------------------------------------------------------------------------
const player = new Player(wasm, base, lab.spec, showPeak);
const transport = new Transport(player, showPlayhead);
const PREVIEW_SR = 24000, EXPORT_SR = 48000;
const previewer = await Offline.create(wasm, PREVIEW_SR);
let exporter: Offline | null = null;
const getExporter = async () => (exporter ??= await Offline.create(wasm, EXPORT_SR));
const mono = (s: Stereo) => s.l.map((v, i) => 0.5 * (v + s.r[i]));

function preview(quiet = false) {
  const t0 = performance.now();
  const out = previewer.renderMany(lab.spec, [previewSound()], lab.bus, lab.master, lab.vel, 0.4);
  const m = mono(out);
  drawWave($('wave'), m); drawSpec($('spec'), m, PREVIEW_SR);
  showPeak(previewer.lastPeak);
  if (!quiet) status(`preview ${(performance.now() - t0).toFixed(1)} ms · 0.4 s @ ${PREVIEW_SR} Hz`);
}
let previewTimer = 0;
/** Debounced preview; `quiet` keeps the status line (e.g. the note just played). */
const schedulePreview = (ms = 120, quiet = false) => { clearTimeout(previewTimer); previewTimer = window.setTimeout(() => preview(quiet), ms); };

/** Play a resolved sound now. */
async function audition(sound: Sound, velocity = lab.vel) {
  await player.start();
  player.setMaster(lab.master);
  player.play(sound, lab.bus, velocity);
}

// ---- change hub listeners ---------------------------------------------------------------------
let shownEdit = lab.edit;
function showEditBar() {
  const e = lab.edit, bar = $('editbar');
  bar.hidden = e.kind === 'base';
  if (e.kind === 'slot') $('edittxt').textContent = `Editing kit slot ${noteLabel([e.note])} · ${lab.kit[e.note]?.name ?? ''}: the sound panels change this slot only`;
  if (e.kind === 'lock') {
    const n = Object.keys(lab.seq.patterns[e.pattern].steps[e.step].locks ?? {}).length;
    $('edittxt').textContent = `Editing p-locks of step ${e.step + 1}, pattern ${PATTERN_NAMES[e.pattern]} · ${n} lock${n === 1 ? '' : 's'}: what you change here is stored on the step (method and shape type stay)`;
  }
}
onChange(() => {
  if (lab.edit !== shownEdit) { shownEdit = lab.edit; renderSoundPanels(); renderSeq(); }
  player.setMaster(lab.master);
  showEditBar(); refreshLocks(); renderKit(playKey);
  schedulePreview();
});
$('editdone').onclick = () => setEdit({ kind: 'base' });

// ---- presets ---------------------------------------------------------------------------------
function loadPreset(p: Preset) {
  const s = presetSound(p);
  lab.base = { ...s, patch: emptyPatch(lab.spec).map((blank, i) => s.patch[i] ?? { ...blank, enabled: false }) };
  lab.bus.reverb = { ...defaultReverb(), ...(p.reverb ?? {}) };
  lab.master = p.master; $<HTMLInputElement>('master').value = String(p.master);
  lab.name = p.name; lab.sel = 0;
  $('preset').title = p.inspiration; showBus();
  setEdit({ kind: 'base' }); renderMods();
  status(p.inspiration);
}
{
  const sel = $<HTMLSelectElement>('preset');
  sel.add(new Option('— presets —', ''));
  const groups = new Map<string, HTMLOptGroupElement>();
  lab.presets.forEach((p, i) => {
    const g = p.group ?? 'Presets';
    if (!groups.has(g)) { const og = document.createElement('optgroup'); og.label = g; groups.set(g, og); sel.appendChild(og); }
    groups.get(g)!.appendChild(new Option(p.name, String(i)));
  });
  sel.onchange = () => { const p = lab.presets[+sel.value]; if (p) loadPreset(p); };
}

// ---- playing: Hit, computer keyboard, MIDI -------------------------------------------------------
const CHORD_MS = 150; // notes pressed within this window, or while others are held, form one chord
let lastOnset = 0;
const held = new Set<string>();
const showLastNote = () => ($('lastnote').textContent = noteLabel(lab.chord));
/** Record a note-on for the exports, grouping near-simultaneous notes into a chord. */
function trackNote(note: number, id: string) {
  const now = performance.now();
  if ((held.size > 0 || now - lastOnset < CHORD_MS) && lastOnset > 0) {
    if (!lab.chord.includes(note)) lab.chord = [...lab.chord, note].sort((a, b) => a - b);
  } else lab.chord = [note];
  lastOnset = now; held.add(id); showLastNote();
}
function playKey(note: number, velocity = lab.vel) {
  const slot = lab.kitOn ? lab.kit[note] : undefined;
  status(`${noteLabel([note])}${slot ? ` · kit: ${slot.name}` : lab.aphex.on ? ' · aphex variation' : ''}`);
  audition(noteSound(note), velocity);
  if (lab.aphex.on || slot) schedulePreview(60, true);
}
/** Hit / Space: the sound being edited (base patch at note 0, the kit slot, or the locked step). */
function hit() {
  if (lab.edit.kind === 'base') { lab.chord = [0]; lastOnset = 0; held.clear(); showLastNote(); audition(noteSound(0)); }
  else audition(previewSound());
}
$('hit').onclick = hit;

// Ableton-style layout: a w s e d f t g y h u j k o l = C C# D D# E F F# G G# A A# B C C# D; z / x = octave
const KEYS = 'awsedftgyhujkol';
const oct = $<HTMLInputElement>('oct');
const isTextEntry = (t: EventTarget | null) =>
  t instanceof HTMLTextAreaElement || (t instanceof HTMLInputElement && ['text', 'search', 'email', 'url', 'tel', 'password'].includes(t.type));
const setOctave = (o: number) => { oct.value = String(clamp(o, -3, 3)); status(`octave ${+oct.value >= 0 ? '+' : ''}${oct.value}`); };
addEventListener('keydown', e => {
  if (isTextEntry(e.target) || e.ctrlKey || e.metaKey || e.altKey) return;
  const key = e.key.toLowerCase();
  if (e.code === 'Space') { e.preventDefault(); if (!e.repeat) hit(); return; }
  if (key === 'z' || key === 'x') { e.preventDefault(); setOctave((Math.round(+oct.value) || 0) + (key === 'x' ? 1 : -1)); return; }
  const k = KEYS.indexOf(key);
  if (k < 0) return;
  e.preventDefault();
  if (e.repeat) return;
  const note = k + 12 * (Math.round(+oct.value) || 0);
  trackNote(note, e.code); playKey(note);
});
// A focused button would otherwise also "click" on Space release.
addEventListener('keyup', e => { held.delete(e.code); if (e.code === 'Space' && !isTextEntry(e.target)) e.preventDefault(); });
addEventListener('blur', () => held.clear());
// Leave fields after committing so the play keys always reach the keyboard handler.
addEventListener('change', e => { if (e.target instanceof HTMLSelectElement) e.target.blur(); });
addEventListener('keydown', e => { if ((e.key === 'Enter' || e.key === 'Escape') && e.target instanceof HTMLInputElement && e.target.id !== 'chain') e.target.blur(); });
attachDrag(oct, (v0, dy) => clamp(Math.round(v0 + dy / 25), -3, 3));

$('midi').onclick = async () => {
  const tempo = new ClockTempo();
  const sync = () => $<HTMLInputElement>('midisync').checked;
  const conn = await connectMidi({
    noteOn: (n, v) => { trackNote(n, `midi${n}`); playKey(n, Math.max(0.05, v)); },
    noteOff: n => held.delete(`midi${n}`),
    clock: () => {
      if (!sync()) return;
      const bpm = tempo.tick(performance.now() / 1000);
      if (bpm && Math.abs(bpm - lab.seq.bpm) > 0.5) { lab.seq.bpm = +bpm.toFixed(1); $<HTMLInputElement>('bpm').value = String(lab.seq.bpm); }
      transport.clockTick();
    },
    start: () => { if (sync()) { tempo.reset(); player.start().then(() => { transport.clockStart(); seqButton(); }); } },
    continue: () => { if (sync()) player.start().then(() => { transport.clockStart(); seqButton(); }); },
    stop: () => { if (sync()) { transport.clockStop(); seqButton(); } },
  });
  if (!conn) { status('Web MIDI unavailable (browser support or permission)'); return; }
  const sel = $<HTMLSelectElement>('midiin');
  sel.innerHTML = '';
  conn.inputs.forEach(p => sel.add(new Option(p.name, p.id)));
  sel.onchange = () => conn.select(sel.value);
  sel.hidden = false; $('midisynclbl').hidden = false;
  status(conn.inputs.length ? `MIDI: ${conn.inputs[0].name} (note 60 = C +0)` : 'MIDI: no inputs found');
};

// ---- sequencer transport ---------------------------------------------------------------------------
const seqButton = () => ($('seqplay').textContent = transport.playing ? 'Stop' : 'Play');
$('seqplay').onclick = async () => {
  if (transport.playing) transport.stop(); else { await transport.start(); status(`sequencer ${lab.seq.bpm} BPM · chain ${chainOf(lab.seq).map(i => PATTERN_NAMES[i]).join('')}`); }
  seqButton();
};

// ---- exports -------------------------------------------------------------------------------------
/** Long enough for the reverb tail to die away (trailing silence is trimmed afterwards). */
const tail = () => (lab.bus.reverb.kind !== 'off' && lab.bus.reverb.mix > 0 ? Math.min(14, lab.bus.reverb.time * 1.5) : 0);
function finish(chs: Float32Array[]) { return $<HTMLInputElement>('norm').checked ? normalise(chs) : chs; }

async function exportNote(kind: 'wav' | 'aiff') {
  status('rendering…');
  const off = await getExporter(), notes = [...lab.chord];
  const out = off.renderMany(lab.spec, notes.map(n => noteSound(n)), lab.bus, lab.master, lab.vel, 4 + tail());
  const peak = off.lastPeak; showPeak(peak);
  const chs = finish(trimTail([out.l, out.r], EXPORT_SR));
  const fmt = (n: number) => `${n >= 0 ? '+' : ''}${n}`;
  const suffix = notes.length > 1 ? `_chord_${notes.map(noteName).join('-').replace(/#/g, 's')}`
    : notes[0] ? `_${noteName(notes[0]).replace('#', 's')}${fmt(notes[0])}st` : '';
  const name = `${safeName(lab.name)}${suffix}.${kind}`;
  download((kind === 'wav' ? encodeWav : encodeAiff)(chs, EXPORT_SR), name);
  status(`exported ${name} · ${(chs[0].length / EXPORT_SR * 1000).toFixed(0)} ms · 24-bit ${EXPORT_SR} Hz stereo · ${noteLabel(notes)}${peak > 1 ? ' · CLIPPED: limiter saturating (lower master/velocity, or tick "norm")' : ''}`);
}
$('wav').onclick = () => exportNote('wav');
$('aiff').onclick = () => exportNote('aiff');

/** Seamless loop of the whole chain: render it twice and keep the second pass, so tails and reverb wrap. */
$('seqwav').onclick = async () => {
  status('rendering loop…');
  const off = await getExporter(), chain = chainOf(lab.seq), bar = barDur(lab.seq.bpm), len = chain.length * bar;
  const events: SeqEvent[] = [];
  for (let pass = 0; pass < 2; pass++) chain.forEach((p, k) => {
    for (const h of barHits(lab.seq, p, Math.random)) events.push({ t: pass * len + k * bar + h.t, sound: noteSound(h.note, h.locks), velocity: h.vel });
  });
  const out = off.renderEvents(lab.spec, events, lab.bus, lab.master, 2 * len);
  const peak = off.lastPeak; showPeak(peak);
  const cut = Math.round(len * EXPORT_SR);
  const chs = finish([out.l.slice(cut), out.r.slice(cut)]);
  const name = `${safeName(lab.name)}_loop_${chain.map(i => PATTERN_NAMES[i]).join('')}_${lab.seq.bpm}bpm${lab.aphex.on ? '_aphex' : ''}.wav`;
  download(encodeWav(chs, EXPORT_SR), name);
  status(`exported ${name} · ${chain.length} bar${chain.length > 1 ? 's' : ''} = ${(len * 1000).toFixed(0)} ms${peak > 1 ? ' · CLIPPED' : ''}`);
};

// ---- TSV / JSON exchange --------------------------------------------------------------------------
// TSV columns: enabled, method, gain, delay_ms, dur_ms, attack_ms, params... (shape and pan stay as they are)
$('copy').onclick = async () => {
  await navigator.clipboard.writeText(editing().patch.map(e => [e.enabled ? 1 : 0, e.method, e.gain, e.delay_ms, e.dur_ms, e.attack_ms ?? 0, ...e.params].join('\t')).join('\n'));
  status('copied TSV');
};
$('paste').onclick = async () => {
  const names = Object.keys(lab.spec.methods), patch = editing().patch;
  (await navigator.clipboard.readText()).trim().split('\n').slice(0, patch.length).forEach((r, i) => {
    const f = r.split('\t'), m = names.includes(f[1]) ? f[1] : names[0];
    if (lab.edit.kind === 'lock' && m !== patch[i].method) return; // locks cannot change the method
    patch[i] = { ...patch[i], enabled: f[0] === '1', method: m, gain: num(f[2], 1), delay_ms: num(f[3], 0), dur_ms: num(f[4], 400),
      attack_ms: clamp(num(f[5], 0), 0, 5), params: defaults(lab.spec, m).map((v, k) => num(f[6 + k], v)) };
  });
  renderSoundPanels(); changed();
};
/** File format v2: the top level (master, beater, reverb, voice, patch) is what kd-host reads; the rest is lab state. */
$('save').onclick = () => downloadJson({
  version: 2, name: lab.name, master: lab.master,
  beater: lab.base.beater, reverb: lab.bus.reverb,
  voice: { choke: lab.base.choke, steal: lab.bus.steal, duck: lab.bus.duck },
  patch: lab.base.patch,
  aphex: lab.aphex, pitch_scale: lab.pitchScale, seq: lab.seq,
  kit: kitToJson(lab.kit), kit_on: lab.kitOn,
  mods: { seed: lab.modSeed, entries: lab.mods }, wheel: lab.wheel,
}, `${safeName(lab.name)}.json`);
$('load').onclick = () => pickJson(j => {
  if (!Array.isArray(j.patch)) { status('not a patch file'); return; }
  const patch = (j.patch as Sound['patch']).map(e => ({ ...e, attack_ms: e.attack_ms ?? 0 }));
  lab.base = { patch, beater: { ...defaultBeater(), ...(j.beater ?? {}) }, choke: +j.voice?.choke || 0 };
  lab.bus = { reverb: { ...defaultReverb(), ...(j.reverb ?? {}) }, steal: j.voice?.steal === 'quietest' ? 'quietest' : 'oldest', duck: clamp(+j.voice?.duck || 0, 0, 1) };
  if (Number.isFinite(j.master)) { lab.master = j.master; $<HTMLInputElement>('master').value = String(j.master); }
  if (typeof j.name === 'string') lab.name = j.name;
  if (j.aphex) Object.assign(lab.aphex, j.aphex);
  if (Number.isFinite(j.pitch_scale)) lab.pitchScale = j.pitch_scale > 4 ? j.pitch_scale / 100 : j.pitch_scale; // v1 stored percent
  lab.seq = normaliseSeq(j.seq) ?? lab.seq;
  if (j.kit) lab.kit = kitFromJson(j.kit);
  if (typeof j.kit_on === 'boolean') lab.kitOn = j.kit_on;
  if (j.mods) { lab.mods = validMods(j.mods.entries, patch.length); lab.modSeed = j.mods.seed ?? 0; }
  if (j.wheel) lab.wheel = validWheel(j.wheel);
  showBus(); showNotes(); renderMods(); renderWheel(); renderSeq();
  setEdit({ kind: 'base' });
});

// ---- global level controls ------------------------------------------------------------------------
const master = $<HTMLInputElement>('master'), vel = $<HTMLInputElement>('vel');
master.onchange = () => { lab.master = clamp(num(master.value, 0.7), 0.05, 2); master.value = String(lab.master); changed(); };
vel.onchange = () => { lab.vel = clamp(num(vel.value, 0.9), 0.05, 1); vel.value = String(lab.vel); changed(); };
attachDrag(master, linDrag(0.05, 2));
attachDrag(vel, linDrag(0.05, 1));

// ---- build ------------------------------------------------------------------------------------------
bindBeater(); bindBus(); bindNotes(); bindSequencer(); bindKit(); bindMods();
bindResults(wasm, p => { loadPreset(p); ($<HTMLSelectElement>('preset')).value = String(lab.presets.indexOf(p)); });
showBus(); showNotes(); showLastNote(); renderSoundPanels(); renderMods(); renderWheel(); renderSeq(); renderKit(playKey); showEditBar();
preview();
