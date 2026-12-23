// Sequencer runtime: schedules the chain step by step ~120 ms ahead (or steps on MIDI clock), turning
// each step into hits (seq.ts) and each hit into a resolved Sound (state.noteSound).
import type { AudioOut } from './player';
import { lab, noteSound, syncLocks } from './state';
import { STEPS, barDur, chainOf, stepHits, stepStart } from './seq';

const LOOKAHEAD = 0.12;
/** A hidden tab's timers are slowed to about one a second, so steps are planned further ahead there. */
const HIDDEN_LOOKAHEAD = 1.5;
/** A step later than this is dropped, so a stalled page does not play the missed steps in a burst. */
const TOO_LATE = 0.1;

export class Transport {
  playing = false;
  private barT0 = 0;   // audio time of the current bar's start
  private chainPos = 0;
  private next = 0;    // next step index to schedule in the current bar
  private timer = 0;
  private raf = 0;
  private shown: { t: number; pattern: number; step: number }[] = [];
  private clockTicks = 0;
  constructor(private player: AudioOut, private onStep: (pattern: number, step: number) => void) {
    player.onTick = () => this.tick();
    // plan ahead at once when the tab is hidden, before its timer slows down
    document.addEventListener('visibilitychange', () => this.tick());
  }

  get pattern() { const c = chainOf(lab.seq); return c[this.chainPos % c.length]; }

  async start() {
    await this.player.start();
    this.player.setMaster(lab.master);
    this.playing = true; this.chainPos = 0; this.next = 0; this.shown = [];
    this.barT0 = this.player.now() + 0.05;
    this.schedule();
    clearInterval(this.timer);
    this.timer = window.setInterval(() => this.tick(), 25);
    this.raf = requestAnimationFrame(() => this.paint());
  }
  stop() {
    this.playing = false; clearInterval(this.timer); this.timer = 0; cancelAnimationFrame(this.raf); this.shown = [];
    this.player.clear(); this.onStep(-1, -1);
  }

  /** Under MIDI clock the steps fire on the clock instead (no timer is running then). */
  private tick() { if (this.playing && this.timer) this.schedule(); }

  private schedule() {
    const now = this.player.now(), ahead = now + (document.hidden ? HIDDEN_LOOKAHEAD : LOOKAHEAD);
    while (true) {
      if (this.next >= STEPS) { this.barT0 += barDur(lab.seq.bpm); this.next = 0; this.chainPos++; }
      const tStep = this.barT0 + stepStart(this.next, lab.seq.bpm, lab.seq.swing);
      if (tStep >= ahead) break;
      if (tStep >= now - TOO_LATE) this.fire(this.pattern, this.next, this.barT0);
      this.next++;
    }
  }
  /** Send one step's hits; `t0` = audio time of the bar start the step belongs to. */
  private fire(pattern: number, step: number, t0: number) {
    const now = this.player.now();
    syncLocks();
    for (const h of stepHits(lab.seq, pattern, step, Math.random, this.chainPos)) {
      this.player.play(noteSound(h.note, h.locks, h.ghost, h.morph), lab.bus, h.vel, Math.max(now, t0 + h.t));
    }
    this.shown.push({ t: t0 + stepStart(step, lab.seq.bpm, lab.seq.swing), pattern, step });
  }
  private paint() {
    const now = this.player.now();
    let cur: { pattern: number; step: number } | null = null;
    while (this.shown.length && this.shown[0].t <= now) cur = this.shown.shift()!;
    if (cur) this.onStep(cur.pattern, cur.step);
    this.raf = requestAnimationFrame(() => this.paint());
  }

  // ---- MIDI clock (24 pulses per quarter, a 16th every 6): steps fire on arrival, no lookahead
  clockStart() { this.stop(); this.chainPos = 0; this.next = 0; this.clockTicks = 0; this.playing = true; this.raf = requestAnimationFrame(() => this.paint()); }
  clockStop() { this.stop(); }
  clockTick() {
    if (!this.playing) return;
    if (this.clockTicks++ % 6) return;
    if (this.next >= STEPS) { this.next = 0; this.chainPos++; }
    const now = this.player.now() + 0.01;
    // place the step so its own offset (swing, nudge, ratchets) lands relative to now
    this.fire(this.pattern, this.next, now - stepStart(this.next, lab.seq.bpm, lab.seq.swing));
    this.next++;
  }
}
