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
  play(sound: Sound, bus: Bus, velocity: number, t?: number, note?: number): void;
  /** Settings changed: apply them to what is sounding now (effects, freeze), without a hit. */
  update(sound: Sound, bus: Bus): void;
  /** The key of `note` came up: damps sounds that have a damper (see `damped`). */
  release(note: number): void;
  /** The mod wheel's rotor speed switch for organ sounds. */
  rotary(fast: boolean): void;
  setMaster(v: number): void;
  clear(): void;
  /** Called every few tens of ms by the audio engine; unlike a page timer it keeps running in a hidden tab. */
  onTick?: () => void;
}

export class Player implements AudioOut {
  onTick?: () => void;
  ctx: AudioContext | null = null;
  private node: AudioWorkletNode | null = null;
  private normer: Offline | null = null;
  private starting: Promise<void> | null = null;
  constructor(private wasm: ArrayBuffer, private base: string, private spec: Spec, private onPeak: (p: number) => void) {}

  get ready() { return !!this.node; }
  /** Start audio (needs a user gesture the first time). The context is created and resumed synchronously,
   *  before any await, so browsers that only unlock audio inside the gesture handler (Safari, iOS) accept it;
   *  and it resolves only once the worklet's engine is ready, so the first hit is not dropped. */
  async start() {
    if (!this.starting) {
      const ctx = new AudioContext({ latencyHint: 'interactive' });
      ctx.resume().catch(() => {});
      this.ctx = ctx;
      this.starting = (async () => {
        await ctx.audioWorklet.addModule(this.base + 'worklet.js');
        const node = new AudioWorkletNode(ctx, 'kd', { outputChannelCount: [2] });
        node.connect(ctx.destination);
        const ready = new Promise<void>(res => {
          node.port.onmessage = e => {
            if (e.data?.type === 'ready') res();
            else if (e.data?.type === 'peak') { this.onPeak(e.data.value); this.onTick?.(); }
          };
        });
        this.normer = await Offline.create(this.wasm, ctx.sampleRate);
        node.port.postMessage({ type: 'init', module: this.wasm });
        await ready;
        this.node = node;
      })();
      this.starting.catch(() => { this.starting = null; this.ctx = null; ctx.close().catch(() => {}); });
    }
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
  trigger(velocity: number, t?: number, note?: number) {
    this.node?.port.postMessage({ type: 'trigger', velocity, note, at: t === undefined ? undefined : this.frame(t) });
  }
  update(sound: Sound, bus: Bus) { this.send(sound, bus); }
  /** Commit + trigger in one go. */
  play(sound: Sound, bus: Bus, velocity: number, t?: number, note?: number) { this.send(sound, bus, t); this.trigger(velocity, t, note); }
  release(note: number) { this.node?.port.postMessage({ type: 'release', note }); }
  rotary(fast: boolean) { this.node?.port.postMessage({ type: 'rotary', fast }); }
  setMaster(v: number) { this.node?.port.postMessage({ type: 'master', value: v }); }
  /** Drop every queued (future) message. */
  clear() { this.node?.port.postMessage({ type: 'clear' }); }
}
