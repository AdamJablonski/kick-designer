// Live audio: the AudioWorklet (which owns its own WASM engine) and the main-thread engine used for
// peak-normalisation probes at the context's sample rate. Everything is sent as messages; messages
// with `at` (a frame) are applied sample-accurately by the worklet.
import { Bus, Offline, Sound, Spec, pack } from './engine';

/** What the rest of the page needs from an audio output: the browser's worklet (`Player`) or the plugin's
 *  native engine (`HostPlayer`). */
export interface AudioOut {
  ready: boolean;
  start(): Promise<void>;
  now(): number;
  play(sound: Sound, bus: Bus, velocity: number, t?: number): void;
  setMaster(v: number): void;
  clear(): void;
}

export class Player implements AudioOut {
  ctx: AudioContext | null = null;
  private node: AudioWorkletNode | null = null;
  private normer: Offline | null = null;
  private starting: Promise<void> | null = null;
  constructor(private wasm: ArrayBuffer, private base: string, private spec: Spec, private onPeak: (p: number) => void) {}

  get ready() { return !!this.node; }
  /** Start audio (needs a user gesture the first time). */
  async start() {
    this.starting ??= (async () => {
      const ctx = new AudioContext({ latencyHint: 'interactive' });
      await ctx.audioWorklet.addModule(this.base + 'worklet.js');
      const node = new AudioWorkletNode(ctx, 'kd', { outputChannelCount: [2] });
      node.connect(ctx.destination);
      node.port.onmessage = e => { if (e.data?.type === 'peak') this.onPeak(e.data.value); };
      this.normer = await Offline.create(this.wasm, ctx.sampleRate);
      node.port.postMessage({ type: 'init', module: this.wasm });
      this.ctx = ctx; this.node = node;
    })();
    await this.starting;
    await this.ctx!.resume();
  }
  /** Current audio time (s), or 0 before start. */
  now() { return this.ctx?.currentTime ?? 0; }
  frame(t: number) { return Math.round(t * (this.ctx?.sampleRate ?? 48000)); }

  /** Commit a sound (with normalisation gains computed here, off the audio thread), now or at time `t`. */
  send(sound: Sound, bus: Bus, t?: number) {
    if (!this.node || !this.normer) return;
    const data = pack(this.spec, sound, bus, this.normer.norms(this.spec, sound.patch));
    this.node.port.postMessage({ type: 'patch', data, at: t === undefined ? undefined : this.frame(t) });
  }
  trigger(velocity: number, t?: number) {
    this.node?.port.postMessage({ type: 'trigger', velocity, at: t === undefined ? undefined : this.frame(t) });
  }
  /** Commit + trigger in one go. */
  play(sound: Sound, bus: Bus, velocity: number, t?: number) { this.send(sound, bus, t); this.trigger(velocity, t); }
  setMaster(v: number) { this.node?.port.postMessage({ type: 'master', value: v }); }
  /** Drop every queued (future) message. */
  clear() { this.node?.port.postMessage({ type: 'clear' }); }
}
