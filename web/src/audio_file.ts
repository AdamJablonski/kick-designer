/** Mono PCM encoders: 24-bit WAV (RIFF) and 24-bit AIFF (big-endian, 80-bit extended sample rate). */

function to24(samples: Float32Array, littleEndian: boolean): Uint8Array {
  const out = new Uint8Array(samples.length * 3);
  for (let i = 0; i < samples.length; i++) {
    const v = Math.max(-1, Math.min(1, samples[i]));
    const n = Math.round(v * 8388607) | 0;
    const o = i * 3;
    if (littleEndian) { out[o] = n & 255; out[o + 1] = (n >> 8) & 255; out[o + 2] = (n >> 16) & 255; }
    else { out[o] = (n >> 16) & 255; out[o + 1] = (n >> 8) & 255; out[o + 2] = n & 255; }
  }
  return out;
}

export function encodeWav(samples: Float32Array, sr: number): Blob {
  const data = to24(samples, true);
  const h = new DataView(new ArrayBuffer(44));
  const tag = (o: number, s: string) => [...s].forEach((c, i) => h.setUint8(o + i, c.charCodeAt(0)));
  tag(0, 'RIFF'); h.setUint32(4, 36 + data.length, true); tag(8, 'WAVE');
  tag(12, 'fmt '); h.setUint32(16, 16, true); h.setUint16(20, 1, true); h.setUint16(22, 1, true);
  h.setUint32(24, sr, true); h.setUint32(28, sr * 3, true); h.setUint16(32, 3, true); h.setUint16(34, 24, true);
  tag(36, 'data'); h.setUint32(40, data.length, true);
  return new Blob([h.buffer, data], { type: 'audio/wav' });
}

/** IEEE 754 80-bit extended, big-endian, for an integer sample rate. */
function extended(sr: number): Uint8Array {
  const out = new Uint8Array(10);
  const e = Math.floor(Math.log2(sr));
  const exp = 16383 + e;
  const mant = BigInt(Math.round(sr)) << BigInt(63 - e);
  out[0] = exp >> 8; out[1] = exp & 255;
  for (let i = 0; i < 8; i++) out[2 + i] = Number((mant >> BigInt(56 - 8 * i)) & 0xffn);
  return out;
}

export function encodeAiff(samples: Float32Array, sr: number): Blob {
  const data = to24(samples, false);
  const h = new DataView(new ArrayBuffer(54));
  const tag = (o: number, s: string) => [...s].forEach((c, i) => h.setUint8(o + i, c.charCodeAt(0)));
  const ssnd = 8 + data.length;
  tag(0, 'FORM'); h.setUint32(4, 4 + 26 + 8 + ssnd, false); tag(8, 'AIFF');
  tag(12, 'COMM'); h.setUint32(16, 18, false); h.setUint16(20, 1, false); h.setUint32(22, samples.length, false);
  h.setUint16(26, 24, false);
  new Uint8Array(h.buffer).set(extended(sr), 28);
  tag(38, 'SSND'); h.setUint32(42, ssnd, false); h.setUint32(46, 0, false); h.setUint32(50, 0, false);
  return new Blob([h.buffer, data], { type: 'audio/aiff' });
}

/** Drop trailing samples below `floor` (linear), keeping a short margin. */
export function trimTail(s: Float32Array, sr: number, floor = 1e-4): Float32Array {
  let end = s.length;
  while (end > 1 && Math.abs(s[end - 1]) < floor) end--;
  return s.slice(0, Math.min(s.length, end + Math.floor(sr * 0.01)));
}
