"""Audit of the sound sources: where is each method weak in richness, atonality, realism?

Draws random parameters inside each method's spec range (fixed seeds), renders the Rust engine through
`kd-render` (no beater, no reverb, 2 s), and measures, on the mono mix:

  peaks    strong spectral peaks (150 Hz - 16 kHz, within 40 dB): partial richness
  inharm   distance of the peaks from a harmonic series (0 harmonic, ~0.25 unrelated)
  dom      share of the energy in the strongest 60 Hz band (1 = a single sine)
  evolve   spectral centroid 0-40 ms divided by 200-500 ms: real struck objects darken as they decay (> 1.3)
  beat     amplitude modulation depth 3-40 Hz in the late 1-8 kHz band: beating of close modes (0 = static)
  late     share of draws that still have > -50 dB energy at 400 ms: does it ring at all
  nois     spectral flatness 200-500 ms: noise-like (1) vs line spectrum (0)

Usage (repo root, after `cargo build --release -p kd-host --bin kd-render`):  python experiments/clang/audit.py [--n 16]
"""
import argparse, json, math, pathlib, subprocess, sys, tempfile, wave
import numpy as np
from scipy.signal import butter, hilbert, sosfilt

root = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(root / "experiments"))
from clang.study import metrics as clang_metrics  # noqa: E402

SPEC = json.loads((root / "spec/methods.json").read_text())["methods"]
SR = 48000


def draw(method, rng):
    p = []
    for q in SPEC[method]:
        u = rng.uniform(0.05, 0.95)
        p.append(math.exp(math.log(q["lo"]) + u * (math.log(q["hi"]) - math.log(q["lo"]))) if q["scale"] == "log" else q["lo"] + u * (q["hi"] - q["lo"]))
    return p


def render(method, params, tmp):
    d = tmp / "p.json"
    d.write_text(json.dumps({"master": 0.7, "reverb": {"kind": "off"}, "patch": [{"method": method, "params": params, "dur_ms": 1800, "gain": 1.0}]}))
    out = tmp / "o.wav"
    subprocess.run([str(root / "target/release/kd-render"), str(d), str(out), "--seconds", "2", "--velocity", "1"], check=True, capture_output=True)
    with wave.open(str(out)) as w:
        raw = np.frombuffer(w.readframes(w.getnframes()), np.uint8).reshape(-1, 3)
        x = raw[:, 0].astype(np.int32) | raw[:, 1].astype(np.int32) << 8 | raw[:, 2].astype(np.int32) << 16
        x = np.where(x >= 1 << 23, x - (1 << 24), x) / float(1 << 23)
        return x.reshape(-1, w.getnchannels()).mean(axis=1)


def centroid(x):
    S = np.abs(np.fft.rfft(x * np.hanning(len(x)), 8192))
    fr = np.fft.rfftfreq(8192, 1 / SR)
    return float((S * fr).sum() / (S.sum() + 1e-12))


def extra(x):
    a, b = x[: int(0.04 * SR)], x[int(0.2 * SR): int(0.5 * SR)]
    pk = np.abs(x).max() + 1e-12
    late_ok = np.abs(x[int(0.4 * SR): int(0.45 * SR)]).max() > pk * 10 ** (-50 / 20)
    evolve = centroid(a) / (centroid(b) + 1e-9) if np.abs(b).max() > pk * 1e-3 else float("nan")
    beat = float("nan")
    if late_ok:
        band = sosfilt(butter(4, [1000 / (SR / 2), 8000 / (SR / 2)], "band", output="sos"), x)[int(0.15 * SR): int(0.5 * SR)]
        env = np.abs(hilbert(band))
        env = np.convolve(env, np.ones(48) / 48, "same")[: len(env) - 48]
        t = np.arange(len(env)) / SR
        c = np.polyfit(t, np.log(env + 1e-9), 1)
        resid = np.exp(np.log(env + 1e-9) - np.polyval(c, t))
        F = np.abs(np.fft.rfft(resid - resid.mean())) / len(resid)
        fr = np.fft.rfftfreq(len(resid), 1 / SR)
        beat = float(2 * np.sqrt((F[(fr > 3) & (fr < 40)] ** 2).sum()) / (resid.mean() + 1e-12))
    e = np.abs(np.fft.rfft(b * np.hanning(len(b)), 8192))[40:2200] + 1e-12
    nois = float(np.exp(np.mean(np.log(e))) / np.mean(e)) if np.abs(b).max() > pk * 1e-3 else float("nan")
    return dict(evolve=evolve, beat=beat, late=float(late_ok), nois=nois)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--n", type=int, default=16)
    n = ap.parse_args().n
    tmp = pathlib.Path(tempfile.mkdtemp())
    print(f"{'method':11s} {'peaks':>6s} {'inharm':>6s} {'dom':>5s} {'evolve':>6s} {'beat':>6s} {'late':>5s} {'nois':>5s} {'clang':>5s}")
    for m in SPEC:
        rng = np.random.default_rng(7)
        rows = []
        for _ in range(n):
            x = render(m, draw(m, rng), tmp)
            if not np.isfinite(x).all() or np.abs(x).max() < 1e-4:
                continue
            c = clang_metrics(x[:SR])
            rows.append(dict(peaks=c["peaks"], inharm=c["inharm"], dom=c["dom"], clang=c["clang"], **extra(x)))
        mean = lambda k: float(np.nanmean([r[k] for r in rows])) if rows else float("nan")
        print(f"{m:11s} {mean('peaks'):6.0f} {mean('inharm'):6.2f} {mean('dom'):5.2f} {mean('evolve'):6.2f} {mean('beat'):6.2f} {mean('late'):5.2f} {mean('nois'):5.2f} {mean('clang'):5.2f}")


main()
