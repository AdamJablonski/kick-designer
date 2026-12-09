"""Atonal clang study: which cheap sound sources give metallic, unpitched, ringing clang?

Seven candidate recipes, each rendered over random parameter draws (fixed seeds) and scored with objective
metrics (no listening needed to rank them; WAVs can be written with --wav DIR for the ear check).

Usage (from experiments/):  python clang/study.py [--n 40] [--wav DIR]

Metrics (all on a 1 s render at 48 kHz):
  peaks     strong spectral peaks within 40 dB of the maximum, 150 Hz - 16 kHz (partial richness)
  inharm    mean distance (0 .. 0.5) of those peaks from the nearest multiple of the lowest strong peak;
            0 = harmonic series (pitched), ~0.25 = unrelated frequencies (atonal)
  pitch     highest normalised autocorrelation peak for lags 1 - 20 ms (1 = clearly pitched, 0 = none)
  ring      share of the 1.5 - 9 kHz energy still present 150-400 ms after the hit (metal rings, noise bursts do not)
  dom       share of the 150 Hz - 16 kHz energy in the strongest 60 Hz band (1 = one dominant partial = a pitch)
  flat      spectral flatness of the first 100 ms (1 = noise, 0 = a few lines)
  clang     min(1, peaks/12) * min(1, inharm*2) * (1 - min(1, 3 dom)) * ring^0.5: the single ranking number
            (pitch, the autocorrelation figure, is printed for reference only)
"""
import argparse
import os

import numpy as np
from scipy.io import wavfile
from scipy.signal import butter, sosfilt

SR = 48000
N = SR


def env(t, t60):
    return 10 ** (-3 * t / t60)


def norm(x):
    return x / (np.max(np.abs(x)) + 1e-12)


# ---------------------------------------------------------------- candidate recipes (p: rng, returns signal)
def cluster808(r):
    """Six detuned square waves (the TR-808 hat / cowbell oscillator set), band-passed, one decay."""
    base = np.array([205.3, 304.4, 369.6, 522.7, 540.0, 800.0]) * r.uniform(0.4, 3.0)
    base = base * (1 + r.uniform(-0.15, 0.15, 6))
    t = np.arange(N) / SR
    x = sum(np.sign(np.sin(2 * np.pi * np.cumsum(np.full(N, f)) / SR)) for f in base)
    bp = butter(2, [r.uniform(1500, 5000) / (SR / 2), r.uniform(6000, 14000) / (SR / 2)], "band", output="sos")
    return sosfilt(bp, x) * env(t, r.uniform(0.15, 1.2))


def ringmod(r):
    """Ring modulation of two (or three) tones at unrelated frequencies: only sum and difference lines remain."""
    t = np.arange(N) / SR
    f1, f2, f3 = r.uniform(120, 900), r.uniform(120, 900) * r.uniform(1.1, 3.1), r.uniform(900, 4000)
    a = np.sin(2 * np.pi * f1 * t) * np.sin(2 * np.pi * f2 * t) + 0.5 * np.sin(2 * np.pi * f1 * t) * np.sin(2 * np.pi * f3 * t)
    return a * env(t, r.uniform(0.15, 1.2))


def fm_inharmonic(r):
    """Two-operator FM at an irrational ratio with a high, decaying index and feedback (the existing `fm` method)."""
    t = np.arange(N) / SR
    fc = r.uniform(150, 900)
    ratio = r.choice([1.4142, 2.7183, 3.1416, 1.618, 2.236, 3.52, 5.43, 7.13]) * r.uniform(0.97, 1.03)
    idx = r.uniform(2, 11) * np.exp(-t / r.uniform(0.03, 0.4))
    pm = np.cumsum(np.full(N, fc * ratio)) / SR
    pc = np.cumsum(np.full(N, fc)) / SR
    m, fb = 0.0, r.uniform(0, 0.7)
    out = np.zeros(N)
    for i in range(N):
        m = np.sin(2 * np.pi * pm[i] + fb * m)
        out[i] = np.sin(2 * np.pi * pc[i] + idx[i] * m)
    return out * env(t, r.uniform(0.15, 1.2))


def modal_free(r, kind=None):
    """Modal partial bank at the ratios of a free bar / plate / bell, each partial its own T60 (higher = shorter)."""
    t = np.arange(N) / SR
    kinds = {"bar": [1, 2.756, 5.404, 8.933, 13.34, 18.64], "plate": [1, 1.58, 2.42, 2.9, 4.1, 5.25, 6.8],
             "bell": [0.5, 1.0, 1.2, 1.5, 2.0, 2.5, 3.0, 4.07], "random": None}
    k = kind or r.choice(list(kinds))
    ratios = np.sort(r.uniform(1, 9, 7)) if kinds[k] is None else np.array(kinds[k]) * r.uniform(0.97, 1.03, len(kinds[k]))
    f0 = r.uniform(300, 1800)
    t0 = r.uniform(0.3, 1.8)
    x = np.zeros(N)
    for j, rr in enumerate(ratios):
        f = min(f0 * rr, SR * 0.45)
        x += r.uniform(0.4, 1) / (1 + 0.15 * j) * np.sin(2 * np.pi * f * t + r.uniform(0, 6.28)) * env(t, t0 / (1 + 0.5 * j))
    return x


def stiff_partials(r):
    """Additive partials f_k = k f0 sqrt(1 + B k^2) (stiff bar): B sweeps harmonic -> clang with one number."""
    t = np.arange(N) / SR
    f0, B = r.uniform(150, 700), 10 ** r.uniform(-3.0, -0.3)
    x = np.zeros(N)
    t0 = r.uniform(0.4, 1.6)
    for k in range(1, 30):
        f = k * f0 * np.sqrt(1 + B * k * k)
        if f > SR * 0.45:
            break
        x += np.sin(2 * np.pi * f * t) / k * env(t, t0 / (1 + 0.15 * k))
    return x


def fdn_shell(r):
    """Short feedback delay network (8 lines of 0.3-6 ms, Hadamard feedback, damped) kicked by a click."""
    n = 8
    lens = np.array(sorted(r.choice(np.arange(14, 290), n, replace=False)))
    H = np.array([[1]])
    for _ in range(3):
        H = np.block([[H, H], [H, -H]])
    H = H / np.sqrt(n)
    g = 10 ** (-3 * lens / SR / r.uniform(0.2, 1.5))   # per-pass gain for a T60 of 0.2 - 1.5 s
    bufs = [np.zeros(L) for L in lens]
    idx = np.zeros(n, int)
    lp = np.zeros(n)
    damp = r.uniform(0.15, 0.7)
    out = np.zeros(N)
    for i in range(N):
        s = np.array([bufs[k][idx[k]] for k in range(n)])
        m = H @ s
        for k in range(n):
            lp[k] = (1 - damp) * m[k] * g[k] + damp * lp[k]
            bufs[k][idx[k]] = lp[k] + (1.0 if i == 0 else 0.0)
            idx[k] = (idx[k] + 1) % lens[k]
        out[i] = s.sum()
    return out


def noise_resonators(r):
    """White noise burst through a bank of high-Q two-pole resonators at random (unrelated) frequencies."""
    rng = np.random.default_rng(int(r.integers(1 << 30)))
    t = np.arange(N) / SR
    burst = rng.standard_normal(N) * env(t, 0.004)
    x = np.zeros(N)
    t0 = r.uniform(0.3, 1.5)
    for _ in range(int(r.integers(5, 14))):
        f = np.exp(r.uniform(np.log(300), np.log(12000)))
        rad = 10 ** (-3 / (t0 * r.uniform(0.3, 1) * SR))
        w = 2 * np.pi * f / SR
        a1, a2 = -2 * rad * np.cos(w), rad * rad
        y = np.zeros(N)
        for i in range(2, N):
            y[i] = burst[i] - a1 * y[i - 1] - a2 * y[i - 2]
        x += norm(y) * r.uniform(0.3, 1)
    return x


RECIPES = {"cluster808": cluster808, "ringmod": ringmod, "fm_inharm": fm_inharmonic, "modal_free": modal_free,
           "stiff_partials": stiff_partials, "fdn_shell": fdn_shell, "noise_res": noise_resonators}


# ---------------------------------------------------------------- metrics
def metrics(x):
    x = norm(x[:N])
    seg = x[: int(0.5 * SR)] * np.hanning(int(0.5 * SR))
    S = np.abs(np.fft.rfft(seg, 1 << 16))
    fr = np.fft.rfftfreq(1 << 16, 1 / SR)
    db = 20 * np.log10(S / (S.max() + 1e-12) + 1e-12)
    ok = (fr > 150) & (fr < 16000)
    pk = [i for i in range(2, len(S) - 2) if ok[i] and db[i] > -40 and db[i] >= db[i - 1] and db[i] > db[i + 1] and db[i] >= db[i - 2] and db[i] > db[i + 2]]
    # merge peaks closer than 25 Hz (window leakage)
    merged = []
    for i in sorted(pk, key=lambda i: -db[i]):
        if all(abs(fr[i] - fr[j]) > 25 for j in merged):
            merged.append(i)
    f = np.sort(fr[merged]) if merged else np.array([])
    peaks = len(f)
    if peaks >= 2:
        f0 = f[0]
        q = f / f0
        inh = float(np.mean(np.abs(q - np.rint(q))))
    else:
        inh = 0.0
    # pitchness: autocorrelation of the first 300 ms after the first 5 ms
    y = x[int(0.005 * SR): int(0.3 * SR)]
    y = y - y.mean()
    ac = np.correlate(y, y, "full")[len(y) - 1:]
    ac = ac / (ac[0] + 1e-12)
    lo, hi = int(0.001 * SR), int(0.02 * SR)
    pitch = float(max(0.0, ac[lo:hi].max()))
    # ring: 1.5-9 kHz energy late vs early
    sos = butter(4, [1500 / (SR / 2), 9000 / (SR / 2)], "band", output="sos")
    b = sosfilt(sos, x)
    early = np.sum(b[: int(0.1 * SR)] ** 2) + 1e-12
    late = np.sum(b[int(0.15 * SR): int(0.4 * SR)] ** 2)
    ring = float(min(1.0, late / early * 4))
    e = np.abs(np.fft.rfft(x[: int(0.1 * SR)] * np.hanning(int(0.1 * SR)), 8192))[40:2200] + 1e-12
    flat = float(np.exp(np.mean(np.log(e))) / np.mean(e))
    band = (fr > 150) & (fr < 16000)
    P = S ** 2
    k = int(np.argmax(np.where(band, P, 0)))
    near = band & (np.abs(fr - fr[k]) < 30)
    dom = float(P[near].sum() / (P[band].sum() + 1e-12))
    clang = min(1.0, peaks / 12) * min(1.0, inh * 2) * (1 - min(1.0, 3 * dom)) * ring ** 0.5
    return dict(peaks=peaks, inharm=inh, pitch=pitch, dom=dom, ring=ring, flat=flat, clang=clang)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--n", type=int, default=24)
    ap.add_argument("--wav", default=None)
    a = ap.parse_args()
    print(f"{'recipe':16s} {'clang':>6s} {'peaks':>6s} {'inharm':>7s} {'pitch':>6s} {'dom':>5s} {'ring':>5s} {'flat':>5s}   best draw / worst draw")
    rows = []
    for name, fn in RECIPES.items():
        ms = []
        for s in range(a.n):
            x = fn(np.random.default_rng(1000 * (list(RECIPES).index(name) + 1) + s))
            ms.append(metrics(x))
            if a.wav and s < 3:
                os.makedirs(a.wav, exist_ok=True)
                wavfile.write(f"{a.wav}/{name}_{s}.wav", SR, (norm(x) * 0.9 * 32767).astype(np.int16))
        avg = {k: float(np.mean([m[k] for m in ms])) for k in ms[0]}
        cl = sorted(m["clang"] for m in ms)
        rows.append((name, avg, cl[-1], cl[0]))
        print(f"{name:16s} {avg['clang']:6.2f} {avg['peaks']:6.1f} {avg['inharm']:7.3f} {avg['pitch']:6.2f} {avg['dom']:5.2f} {avg['ring']:5.2f} {avg['flat']:5.2f}   {cl[-1]:.2f} / {cl[0]:.2f}")
    return rows


if __name__ == "__main__":
    main()
