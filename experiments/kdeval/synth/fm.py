"""Python reference for the 2-operator FM drum (see crates/kd-dsp/src/methods.rs, `Fm`).

Carrier with an exponential pitch drop (like `osc`), a modulator at `mod_ratio` x the carrier
frequency with self-feedback `fb`, and a modulation index that decays with time constant
`index_ms`. Metallic, clangy, "FM-altered" drums: high ratios / indices give bell and gong-like
spectra, low ones a plain kick. Not a kdeval fitting target (a sample loop, kept simple).
"""
import numpy as np

from .. import N, SR
from .common import Spec, noise_click, soft_drive

FM = Spec([
    ("f_end", 28, 1200, "log"), ("ratio", 1.0, 8.0, "log"), ("tau_ms", 2, 80, "log"),
    ("t60", 0.05, 1.8, "log"), ("mod_ratio", 0.25, 12.0, "log"), ("index", 0.0, 12.0, "lin"),
    ("index_ms", 1, 400, "log"), ("fb", 0.0, 1.0, "lin"), ("click", 0.0, 0.6, "lin"),
    ("click_ms", 1, 20, "log"), ("drive", 0.5, 6, "log"),
])


def render_fm(p, sr=SR, n=N):
    t = np.arange(n) / sr
    fc = p["f_end"] * (1 + (p["ratio"] - 1) * np.exp(-t / (p["tau_ms"] * 1e-3)))
    pc = np.cumsum(fc) / sr
    pm = np.cumsum(fc * p["mod_ratio"]) / sr
    idx = p["index"] * np.exp(-t / (p["index_ms"] * 1e-3))
    amp = 10 ** (-3 * t / p["t60"])
    out = np.zeros(n)
    m = 0.0
    fb = p["fb"]
    for i in range(n):
        m = np.sin(2 * np.pi * pm[i] + fb * m)
        out[i] = np.sin(2 * np.pi * pc[i] + idx[i] * m) * amp[i]
    x = out + noise_click(p["click"], p["click_ms"], 3000.0, n=n)
    return soft_drive(x, p["drive"])
