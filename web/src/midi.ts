// Web MIDI input: notes and clock. Note 60 (middle C) = semitone 0, like the computer keyboard.
export interface MidiHandlers {
  noteOn(note: number, velocity: number): void;
  noteOff(note: number): void;
  /** Sustain pedal (CC 64) down or up: holds damped sounds, else acts as the Shift key (ghost notes). */
  sustain(down: boolean): void;
  /** Any other controller (CC 0-127, value 0-127): maps to parameters (midimap.ts). */
  cc?(cc: number, value: number): void;
  /** 24 pulses per quarter note. */
  clock(): void;
  start(): void;
  stop(): void;
  continue(): void;
}
export const MIDI_ROOT = 60;

export interface MidiPort { id: string; name: string }
export interface MidiConnection { inputs: MidiPort[]; select(id: string): void }

/** Ask for MIDI access; `null` when the browser has no Web MIDI or the user refused. */
export async function connectMidi(h: MidiHandlers): Promise<MidiConnection | null> {
  const nav = navigator as Navigator & { requestMIDIAccess?: () => Promise<any> };
  if (!nav.requestMIDIAccess) return null;
  let access: any;
  try { access = await nav.requestMIDIAccess(); } catch { return null; }
  let current: any = null;
  const onMessage = (e: { data: Uint8Array }) => {
    const [st, d1, d2] = e.data;
    const kind = st & 0xf0;
    if (st === 0xf8) h.clock();
    else if (st === 0xfa) h.start();
    else if (st === 0xfb) h.continue();
    else if (st === 0xfc) h.stop();
    else if (kind === 0xb0 && d1 === 64) h.sustain(d2 >= 64);
    else if (kind === 0xb0) h.cc?.(d1, d2);
    else if (kind === 0x90 && d2 > 0) h.noteOn(d1 - MIDI_ROOT, d2 / 127);
    else if (kind === 0x80 || (kind === 0x90 && d2 === 0)) h.noteOff(d1 - MIDI_ROOT);
  };
  const inputs: MidiPort[] = [...access.inputs.values()].map((i: any) => ({ id: i.id, name: i.name }));
  const select = (id: string) => {
    if (current) current.onmidimessage = null;
    current = [...access.inputs.values()].find((i: any) => i.id === id) ?? null;
    if (current) current.onmidimessage = onMessage;
  };
  if (inputs[0]) select(inputs[0].id);
  return { inputs, select };
}

/** Tempo from MIDI clock: average of the last pulse intervals (24 per quarter note). */
export class ClockTempo {
  private times: number[] = [];
  tick(now: number): number | null {
    this.times.push(now);
    if (this.times.length > 49) this.times.shift();
    if (this.times.length < 13) return null;
    const dt = (this.times[this.times.length - 1] - this.times[0]) / (this.times.length - 1);
    return dt > 0 ? 60 / (dt * 24) : null;
  }
  reset() { this.times = []; }
}
