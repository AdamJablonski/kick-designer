"""Python reference for the metal-cluster drum (see crates/kd-dsp/src/methods.rs, `Metal`).

Six square waves at the TR-808 hat / cowbell oscillator ratios (205.3 .. 800 Hz, normalised to the
first), optionally warped (`ratio ** (1 + warp)`), summed and band-passed by two cascaded one-pole
high-pass and two one-pole low-pass sections, under one exponential decay. A dense, atonal clang:
no partial dominates, so it reads as metal rather than as a pitch. `f_end` scales the whole cluster
(with the same pitch drop as `osc`). See docs/synthesis.md, section 17.
"""
import numpy as np

from .. import N, SR
from .common import Spec, noise_click, soft_drive

RATIOS = np.array([205.3, 304.4, 369.6, 522.7, 540.0, 800.0]) / 205.3

METAL = Spec([
    ("f_end", 40, 1200, "log"), ("ratio", 1.0, 8.0, "log"), ("tau_ms", 2, 80, "log"),
    ("t60", 0.05, 1.8, "log"), ("warp", 0.0, 1.0, "lin"),
    ("lo", 500, 6000, "log"), ("hi", 3000, 16000, "log"),
    ("click", 0.0, 0.6, "lin"), ("click_ms", 1, 20, "log"), ("drive", 0.5, 6, "log"),
])


def render_metal(p, sr=SR, n=N):
    t = np.arange(n) / sr
    fc = p["f_end"] * (1 + (p["ratio"] - 1) * np.exp(-t / (p["tau_ms"] * 1e-3)))
    r = RATIOS ** (1 + p["warp"])
    ph = np.cumsum(fc[:, None] * r[None, :], axis=0) / sr
    sq = np.where(ph - np.floor(ph) < 0.5, 1.0, -1.0).sum(axis=1) / 6.0
    g_lo = 1 - np.exp(-2 * np.pi * p["lo"] / sr)
    g_hi = 1 - np.exp(-2 * np.pi * min(p["hi"], 0.45 * sr) / sr)
    s = [0.0] * 4
    y = np.zeros(n)
    for i in range(n):
        x = sq[i]
        s[0] += g_lo * (x - s[0]); x -= s[0]
        s[1] += g_lo * (x - s[1]); x -= s[1]
        s[2] += g_hi * (x - s[2]); x = s[2]
        s[3] += g_hi * (x - s[3]); x = s[3]
        y[i] = x
    x = y * 10 ** (-3 * t / p["t60"]) + noise_click(p["click"], p["click_ms"], 3000.0, n=n)
    return soft_drive(x, p["drive"])
