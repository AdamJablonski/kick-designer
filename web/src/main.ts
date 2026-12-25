// Kick Lab wiring: loads the engine, spec and presets, builds the panels and connects them to the audio
// side (Player, Transport, Offline). State lives in state.ts; panels in panels/*; pure models in
// engine/notes/seq/kit/mods. This file only wires: it owns no data model of its own.
import { encodeAiff, encodeWav, normalise, trimTail } from './audio_file';
import { Offline, SeqEvent, Sound, Stereo, defaultReverb, defaults, emptyPatch, damped, grainFrom, mathOn, type Fx } from './engine';
import { ClockTempo, connectMidi } from './midi';
import { GHOST_VEL, ghost, noteLabel, noteName } from './notes';
import { bindBus, bindNotes, showBus, showNotes, showRackHint } from './panels/bus';
import { bindMath } from './panels/math';
import { bindBrowser } from './panels/browser';
import { bindKit, presetSound, renderKit } from './panels/kit';
import { bindMods, lfoAdded, refreshModState, renderMods, renderWheel, setModKnob, showKnobs } from './panels/mods';
import { bindResults } from './panels/results';
import { bindCapture, bindSequencer, refreshLocks, renderSeq, showPlayhead } from './panels/sequencer';
import { Recorder } from './capture';
import { bake } from './bake';
import { connected, onHostEvent, send, sendBake } from './hostbridge';
import { bindBeater, bindLfo, renderSoundPanels } from './panels/sound';
import { Player } from './player';
import { HostPlayer } from './hostplayer';
import { PATTERN_NAMES, barDur, barHits, chainOf } from './seq';
import { applyPatchFile, toPatchFile } from './patchfile';
import { Preset, changed, editing, initLab, lab, noteSound, onChange, previewSound, setEdit, syncLocks } from './state';
import { Transport } from './transport';
import { bindHandoff, deliverAudio } from './handoff';
import { applyParams, hostSeq, syncParams } from './hostparams';
import { bindMidiMap, handleCC } from './midimap';
import { $, attachDrag, clamp, downloadJson, linDrag, num, pickJson, safeName, status } from './ui';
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
// Only a changed reading touches the page: the engine reports every 30 ms, and each write repaints the gauge.
let meterShown = '';
function paintMeter() {
  const p = peakHold, txt = $('peaktxt');
  const led = 'led ' + (p > 1 ? 'clip' : p > 0.7 ? 'hot' : p > 0.0005 ? 'ok' : '');
  const text = p > 0.0005 ? `${p > 1 ? 'CLIP ' : ''}${(20 * Math.log10(p)).toFixed(1)} dB` : '— dB';
  if (led + text === meterShown) return;
  meterShown = led + text;
  $('led').className = led;
  txt.textContent = text;
  txt.className = p > 1 ? 'clip' : '';
}
setInterval(() => { if (peakHold > 0 && performance.now() - peakAt > 1500) { peakHold = 0; paintMeter(); } }, 250);

// ---- audio ----------------------------------------------------------------------------------
const inPlugin = connected();
bindHandoff();
const renderCC = bindMidiMap();
const player = inPlugin ? new HostPlayer(lab.spec) : new Player(wasm, base, lab.spec, showPeak);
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
async function audition(sound: Sound, velocity = lab.vel, note?: number) {
  await player.start();
  player.setMaster(lab.master);
  player.play(sound, lab.bus, velocity, undefined, note);
  // the key came up while audio was still starting
  if (note !== undefined && !isDown(note) && !pedalled.has(note)) player.release(note);
}

// Held keys (computer keyboard and MIDI), for sounds that stop when the key comes up.
const down = new Map<string, number>(); // key or MIDI id -> note
const pedalled = new Set<number>();     // released while the sustain pedal was down
let sustain = false;                    // MIDI sustain pedal (CC 64)
const isDown = (note: number) => [...down.values()].includes(note);
function keyUp(id: string) {
  const note = down.get(id);
  if (note === undefined) return;
  down.delete(id);
  if (isDown(note)) return;
  if (sustain) pedalled.add(note); else player.release(note);
}
function setSustain(on: boolean) {
  sustain = on;
  if (on) return;
  for (const n of pedalled) if (!isDown(n)) player.release(n);
  pedalled.clear();
}

// Unlock audio on the first gesture of any kind (click, tap, key), so the very first note (also one from
// MIDI, which is not a gesture itself) finds a running context.
const unlockAudio = () => {
  player.start().then(() => { for (const t of ['pointerdown', 'keydown']) removeEventListener(t, unlockAudio, true); }, () => {});
};
for (const t of ['pointerdown', 'keydown']) addEventListener(t, unlockAudio, true);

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
// A native host (plugin) gets a fresh bake after every change, debounced; in a browser nothing is sent.
let bakeTimer = 0;
const syncHost = () => { if (connected()) { clearTimeout(bakeTimer); bakeTimer = window.setTimeout(() => sendBake(JSON.stringify(bake(lab)), JSON.stringify(toPatchFile(lab))), 200); } };
onChange(() => {
  syncHost();
  syncParams(lab);
  if (lab.edit !== shownEdit) { shownEdit = lab.edit; renderSoundPanels(); renderSeq(); }
  player.setMaster(lab.master);
  player.update(previewSound(), lab.bus); // reverb, racks and freeze are heard at once, not from the next hit
  showRackHint();
  showEditBar(); refreshLocks(); refreshModState(); renderKit(playKey);
  schedulePreview();
});
$('editdone').onclick = () => setEdit({ kind: 'base' });

// ---- presets ---------------------------------------------------------------------------------
function loadPreset(p: Preset) {
  const s = presetSound(p);
  lab.base = { ...s, patch: emptyPatch(lab.spec).map((blank, i) => s.patch[i] ?? { ...blank, enabled: false }) };
  lab.bus.reverb = { ...defaultReverb(), ...(p.reverb ?? {}) };
  if (p.granular) lab.bus.granular = grainFrom(p.granular); // otherwise the FX stay as set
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
/** Every hit played by hand (keys, MIDI, Space / Hit), for rhythm capture. */
const recorder = new Recorder();
/** Play a note; `shift` = ghost note (75 % velocity, slightly varied sound). */
function playKey(note: number, velocity = lab.vel, shift = false) {
  const slot = lab.kitOn ? lab.kit[note] : undefined;
  const vel = shift ? velocity * GHOST_VEL : velocity;
  recorder.push({ t: performance.now() / 1000, note, vel, ghost: shift });
  status(`${noteLabel([note])}${slot ? ` · kit: ${slot.name}` : lab.aphex.on ? ' · aphex variation' : ''}${shift ? ` · ghost (Shift): vel ${vel.toFixed(2)}` : ''}`);
  pedalled.delete(note);
  audition(shift ? ghost(lab.spec, noteSound(note), note) : noteSound(note), vel, note);
  if (lab.aphex.on || slot) schedulePreview(60, true);
}
/** Hit / Space: the sound being edited (base patch at note 0, the kit slot, or the locked step).
 *  Always recorded for rhythm capture, under the note that sound belongs to. */
function hit() {
  const e = lab.edit;
  const note = e.kind === 'slot' ? e.note : e.kind === 'lock' ? lab.seq.patterns[e.pattern].steps[e.step].note : 0;
  recorder.push({ t: performance.now() / 1000, note, vel: lab.vel });
  if (e.kind === 'base') { lab.chord = [0]; lastOnset = 0; held.clear(); showLastNote(); audition(noteSound(0)); }
  else audition(previewSound());
}
$('hit').onclick = hit;

// Mod knob positions: c v b n m , . / = -1 .. +1 in 8 steps. Keys held together set the knob halfway
// between them (the mean); presses within MOD_CHORD_MS land on the mean directly, without a jump to
// the first key. Releasing keys leaves the knob where it is.
const MOD_KEYS = 'cvbnm,./', MOD_CHORD_MS = 25;
const modHeld = new Set<number>(), modPressed = new Set<number>(); // held now / pressed since the last move
let modTimer = 0;
const modPos = (i: number) => -1 + (2 * i) / (MOD_KEYS.length - 1);
function modKeyDown(i: number) {
  modHeld.add(i); modPressed.add(i);
  clearTimeout(modTimer);
  modTimer = window.setTimeout(() => {
    // keys still held plus keys tapped within the chord window (a quick tap is released before this runs)
    const keys = [...new Set([...modHeld, ...modPressed])].sort((a, b) => a - b);
    modPressed.clear();
    const v = keys.map(modPos).reduce((a, b) => a + b, 0) / keys.length;
    setModKnob(v);
    status(`mod knob ${v.toFixed(2)} (${keys.map(j => MOD_KEYS[j]).join(' + ')})`);
  }, MOD_CHORD_MS);
}

// Ableton-style layout: a w s e d f t g y h u j k o l = C C# D D# E F F# G G# A A# B C C# D; z / x = octave
const KEYS = 'awsedftgyhujkol';
const oct = $<HTMLInputElement>('oct');
const isTextEntry = (t: EventTarget | null) =>
  t instanceof HTMLTextAreaElement || (t instanceof HTMLInputElement && ['text', 'search', 'email', 'url', 'tel', 'password'].includes(t.type));
const setOctave = (o: number) => { oct.value = String(clamp(o, -3, 3)); status(`octave ${+oct.value >= 0 ? '+' : ''}${oct.value}`); };
// Digits, '.', ',' and signs typed into a number field belong to the field (',' and '.' are also mod knob keys).
const isNumberEntry = (e: KeyboardEvent) => e.target instanceof HTMLInputElement && e.target.type === 'number' && /^[0-9.,+-]$/.test(e.key);
addEventListener('keydown', e => {
  if (isTextEntry(e.target) || isNumberEntry(e) || e.ctrlKey || e.metaKey || e.altKey) return;
  const key = e.key.toLowerCase();
  if (e.code === 'Space') { e.preventDefault(); if (!e.repeat) hit(); return; }
  if (key === 'z' || key === 'x') { e.preventDefault(); setOctave((Math.round(+oct.value) || 0) + (key === 'x' ? 1 : -1)); return; }
  const mk = MOD_KEYS.indexOf(key);
  if (mk >= 0) { e.preventDefault(); if (!e.repeat) modKeyDown(mk); return; }
  const k = KEYS.indexOf(key);
  if (k < 0) return;
  e.preventDefault();
  if (e.repeat) return;
  const note = k + 12 * (Math.round(+oct.value) || 0);
  trackNote(note, e.code); down.set(e.code, note); playKey(note, lab.vel, e.shiftKey);
});
// A focused button would otherwise also "click" on Space release.
addEventListener('keyup', e => {
  held.delete(e.code); keyUp(e.code); modHeld.delete(MOD_KEYS.indexOf(e.key.toLowerCase()));
  if (e.code === 'Space' && !isTextEntry(e.target)) e.preventDefault();
});
addEventListener('blur', () => { held.clear(); modHeld.clear(); for (const id of [...down.keys()]) if (!id.startsWith('midi')) keyUp(id); });
// Caps Lock resets the rhythm capture: the next note played becomes the first step of pattern A.
addEventListener('keydown', e => {
  if (e.key !== 'CapsLock' || e.repeat) return;
  recorder.reset();
  status('capture reset: the next note you play is step 1 of pattern A (press Capture when done)');
});
// Leave fields after committing so the play keys always reach the keyboard handler.
addEventListener('change', e => { if (e.target instanceof HTMLSelectElement) e.target.blur(); });
addEventListener('keydown', e => { if ((e.key === 'Enter' || e.key === 'Escape') && e.target instanceof HTMLInputElement && e.target.id !== 'chain') e.target.blur(); });
attachDrag(oct, (v0, dy) => clamp(Math.round(v0 + dy / 25), -3, 3));

$('midi').onclick = async () => {
  const tempo = new ClockTempo();
  const sync = () => $<HTMLInputElement>('midisync').checked;
  const conn = await connectMidi({
    sustain: setSustain,
    // the mod wheel also switches the organ's rotary speaker (it moves nothing else there)
    cc: (n, v) => { if (n === 1) player.rotary(v >= 64); handleCC(n, v); },
    // the pedal holds damped sounds; for one-shots it makes ghost notes, like Shift on the keyboard
    noteOn: (n, v) => { trackNote(n, `midi${n}`); down.set(`midi${n}`, n); playKey(n, Math.max(0.05, v), sustain && !damped(lab.spec, noteSound(n).patch)); },
    noteOff: n => { held.delete(`midi${n}`); keyUp(`midi${n}`); },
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
/** In the plugin the DAW's transport plays the sequence, so the button switches the sequencer on and off. */
function showSeqSwitch() {
  const b = $('seqplay');
  b.textContent = hostSeq.on ? 'Sequencer on' : 'Sequencer off';
  b.classList.toggle('go', hostSeq.on); b.setAttribute('aria-pressed', String(hostSeq.on));
  if (!hostSeq.on) showPlayhead(-1, -1);
}
$('seqplay').onclick = async () => {
  if (inPlugin) { hostSeq.on = !hostSeq.on; showSeqSwitch(); syncParams(lab); return; }
  if (transport.playing) transport.stop(); else { await transport.start(); status(`sequencer ${lab.seq.bpm} BPM · chain ${chainOf(lab.seq).map(i => PATTERN_NAMES[i]).join('')}`); }
  seqButton();
};

// ---- exports -------------------------------------------------------------------------------------
/** Long enough for the reverb tail to die away (trailing silence is trimmed afterwards). */
const fxTail = (f: Fx) => (f.reverb.kind !== 'off' && f.reverb.mix > 0 ? Math.min(14, f.reverb.time * 1.5) : 0)
  + (f.granular.amount > 0 ? (f.granular.spray_ms + f.granular.size_ms * 1.3) / 1000 : 0)
  + (f.tune.amount > 0 ? 1.2 : 0) + (mathOn(f.math) ? 1.5 : 0);
/** Seconds the effects ring on after the notes (the longest chain; a rack may feed the whole sound). */
const tail = () => fxTail(lab.bus) + Math.max(...lab.bus.racks.map(fxTail));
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
  await deliverAudio((kind === 'wav' ? encodeWav : encodeAiff)(chs, EXPORT_SR), name, kind === 'wav' ? 'audio/wav' : 'audio/aiff');
  status(`exported ${name} · ${(chs[0].length / EXPORT_SR * 1000).toFixed(0)} ms · 24-bit ${EXPORT_SR} Hz stereo · ${noteLabel(notes)}${peak > 1 ? ' · CLIPPED: limiter saturating (lower master/velocity, or tick "norm")' : ''}`);
}
$('wav').onclick = () => exportNote('wav');
$('aiff').onclick = () => exportNote('aiff');

/** Seamless loop of the whole chain: render it twice and keep the second pass, so tails and reverb wrap. */
$('seqwav').onclick = async () => {
  status('rendering loop…');
  syncLocks();
  const off = await getExporter(), chain = chainOf(lab.seq), bar = barDur(lab.seq.bpm), len = chain.length * bar;
  const events: SeqEvent[] = [];
  for (let pass = 0; pass < 2; pass++) chain.forEach((p, k) => {
    for (const h of barHits(lab.seq, p, Math.random, k)) events.push({ t: pass * len + k * bar + h.t, sound: noteSound(h.note, h.locks, h.ghost, h.morph), velocity: h.vel });
  });
  const out = off.renderEvents(lab.spec, events, lab.bus, lab.master, 2 * len);
  const peak = off.lastPeak; showPeak(peak);
  const cut = Math.round(len * EXPORT_SR);
  const chs = finish([out.l.slice(cut), out.r.slice(cut)]);
  const name = `${safeName(lab.name)}_loop_${chain.map(i => PATTERN_NAMES[i]).join('')}_${lab.seq.bpm}bpm${lab.aphex.on ? '_aphex' : ''}.wav`;
  await deliverAudio(encodeWav(chs, EXPORT_SR), name);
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
$('bake').onclick = () => downloadJson(bake(lab), `${safeName(lab.name)}.baked.json`);
$('save').onclick = () => downloadJson(toPatchFile(lab), `${safeName(lab.name)}.json`);
/** Point the preset list and browser at the preset the loaded file is named after. */
let showCurrent: (i: number) => void = () => {};
function showPreset() {
  const i = lab.presets.findIndex(p => p.name === lab.name), sel = $<HTMLSelectElement>('preset');
  sel.value = i < 0 ? '' : String(i);
  sel.title = i < 0 ? 'Presets' : lab.presets[i].inspiration;
  showCurrent(i);
}
let restored = false; // the plugin sent the saved session
/** Controls the DAW moved: show them, and re-bake if they change the sounds themselves. */
function useHostValues(values: Record<string, number>) {
  const knob = lab.knob, wheel = lab.wheelKnob;
  const { moved, editor } = applyParams(lab, values, restored);
  if (moved) {
    $<HTMLInputElement>('master').value = String(lab.master);
    showBus(); showNotes(); renderSeq(); showSeqSwitch();
    if (lab.knob !== knob || lab.wheelKnob !== wheel) showKnobs();
  }
  // the first message after opening also sends up whatever the DAW does not know yet
  if (editor) changed(); else { syncParams(lab); if (moved) schedulePreview(120, true); }
}
/** Make a loaded patch file current (Load JSON, or the plugin restoring its saved session). */
function useLoaded(j: any) {
  if (!applyPatchFile(lab, j)) { status('not a patch file'); return; }
  $<HTMLInputElement>('master').value = String(lab.master);
  showBus(); showNotes(); renderMods(); renderWheel(); renderSeq(); showKnobs(); renderCC();
  setEdit({ kind: 'base' });
  showPreset();
}
$('load').onclick = () => pickJson(useLoaded);

// ---- inside the plugin ---------------------------------------------------------------------------
if (inPlugin) {
  document.body.classList.add('in-plugin');
  // the DAW transport plays the sequence on the native side; its position drives the playhead here
  showSeqSwitch(); $('midi').hidden = true; $('midisync').closest('label')?.setAttribute('hidden', '');
  onHostEvent((name, m) => {
    if (name === 'restore' && typeof m.state === 'string') { try { useLoaded(JSON.parse(m.state)); restored = true; status('session restored'); } catch { /* ignore a bad state */ } }
    if (name === 'params' && m.values) useHostValues(m.values);
    if (name === 'midi' && Number.isInteger(m.cc)) handleCC(m.cc, +m.value || 0);
    if (name === 'transport') {
      if (!m.playing || !hostSeq.on) { showPlayhead(-1, -1); return; }
      const chain = hostSeq.pattern ? [hostSeq.pattern - 1] : chainOf(lab.seq), bar = Math.floor(m.beat / 4), step = Math.floor(((m.beat % 4) + 4) % 4 * 4);
      showPlayhead(chain[((bar % chain.length) + chain.length) % chain.length], step);
    }
  });
  send({ type: 'hello' });
}

// ---- global level controls ------------------------------------------------------------------------
const master = $<HTMLInputElement>('master'), vel = $<HTMLInputElement>('vel');
master.onchange = () => { lab.master = clamp(num(master.value, 0.7), 0.05, 2); master.value = String(lab.master); changed(); };
vel.onchange = () => { lab.vel = clamp(num(vel.value, 0.9), 0.05, 1); vel.value = String(lab.vel); changed(); };
attachDrag(master, linDrag(0.05, 2));
attachDrag(vel, linDrag(0.05, 1));

// ---- build ------------------------------------------------------------------------------------------
bindLfo(i => { if (lab.edit.kind === 'base') lfoAdded(i); });
bindBeater(); bindBus(); bindMath(); bindNotes(); bindSequencer(); bindCapture(recorder); bindKit(); bindMods();
showCurrent = bindBrowser(loadPreset, hit);
bindResults(wasm, p => { loadPreset(p); ($<HTMLSelectElement>('preset')).value = String(lab.presets.indexOf(p)); });
showBus(); showNotes(); showLastNote(); renderSoundPanels(); renderMods(); renderWheel(); renderSeq(); renderKit(playKey); showEditBar();
await import('./skin/submarine'); // the look: decorates the panels built above
preview();
