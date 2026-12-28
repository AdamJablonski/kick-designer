export function drawWave(c: HTMLCanvasElement, s: Float32Array) {
  c.dispatchEvent(new CustomEvent('kdwave', { detail: s }));
  const w = (c.width = c.clientWidth * devicePixelRatio), h = (c.height = c.clientHeight * devicePixelRatio);
  const g = c.getContext('2d')!; g.clearRect(0, 0, w, h);
  g.strokeStyle = getComputedStyle(document.body).getPropertyValue('--acc'); g.beginPath();
  const per = s.length / w;
  for (let x = 0; x < w; x++) {
    let lo = 1, hi = -1;
    for (let i = Math.floor(x * per); i < Math.floor((x + 1) * per) && i < s.length; i++) { lo = Math.min(lo, s[i]); hi = Math.max(hi, s[i]); }
    g.moveTo(x, h / 2 - hi * h / 2); g.lineTo(x, h / 2 - lo * h / 2);
  }
  g.stroke();
}

export function fft(re: Float64Array, im: Float64Array) {
  const n = re.length;
  for (let i = 1, j = 0; i < n; i++) { let b = n >> 1; for (; j & b; b >>= 1) j ^= b; j ^= b; if (i < j) { [re[i], re[j]] = [re[j], re[i]]; [im[i], im[j]] = [im[j], im[i]]; } }
  for (let len = 2; len <= n; len <<= 1) {
    const a = -2 * Math.PI / len;
    for (let i = 0; i < n; i += len) for (let k = 0; k < len / 2; k++) {
      const wr = Math.cos(a * k), wi = Math.sin(a * k), u = i + k, v = u + len / 2;
      const tr = re[v] * wr - im[v] * wi, ti = re[v] * wi + im[v] * wr;
      re[v] = re[u] - tr; im[v] = im[u] - ti; re[u] += tr; im[u] += ti;
    }
  }
}

export function drawSpec(c: HTMLCanvasElement, s: Float32Array, sr: number, maxHz = 4000) {
  const N = 1024, hop = 256;
  if (s.length < N) { c.width = c.width; return; } // too short for one frame: leave blank
  const cols = Math.floor((s.length - N) / hop) + 1;
  const bins = Math.floor(maxHz / (sr / N));
  const w = (c.width = cols), h = (c.height = bins);
  const g = c.getContext('2d')!; const img = g.createImageData(w, h);
  const re = new Float64Array(N), im = new Float64Array(N);
  for (let t = 0; t < cols; t++) {
    for (let i = 0; i < N; i++) { re[i] = s[t * hop + i] * (0.5 - 0.5 * Math.cos(2 * Math.PI * i / N)); im[i] = 0; }
    fft(re, im);
    for (let b = 0; b < bins; b++) {
      const db = 20 * Math.log10(Math.hypot(re[b], im[b]) / N * 4 + 1e-9);
      const v = Math.max(0, Math.min(1, (db + 90) / 70)), o = ((bins - 1 - b) * w + t) * 4;
      img.data[o] = 255 * Math.min(1, v * 1.6); img.data[o + 1] = 180 * v * v; img.data[o + 2] = 40 * v; img.data[o + 3] = 255;
    }
  }
  g.putImageData(img, 0, 0);
}
