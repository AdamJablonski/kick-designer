// The audio output when the lab runs inside the plugin: there is no browser audio, sounds are sent to the
// host's native engine. Same surface as `Player` (player.ts), so the rest of the page does not care.
import { Bus, Sound, Spec, pack } from './engine';
import { send } from './hostbridge';
import type { AudioOut } from './player';

export class HostPlayer implements AudioOut {
  ready = true;
  onTick?: () => void; // never called: the plugin plays the sequence on the native side
  constructor(private spec: Spec) {}
  async start() {}
  now() { return performance.now() / 1000; }
  /** Auditions only: the sequencer follows the DAW transport on the native side. Norms are left 0, the
   *  plugin computes them at its own sample rate. */
  play(sound: Sound, bus: Bus, velocity: number, _t?: number, note?: number) {
    send({ type: 'play', velocity, note, data: Array.from(pack(this.spec, sound, bus)) });
  }
  update() {} // the plugin gets every change as a fresh bake
  release(note: number) { send({ type: 'release', note }); }
  rotary() {} // the plugin takes the mod wheel from the host's MIDI itself
  setMaster() {}
  clear() {}
}
