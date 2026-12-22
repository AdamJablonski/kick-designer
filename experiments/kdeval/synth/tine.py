"""Python reference for the struck tine with a pickup (see crates/kd-dsp/src/methods.rs, `Tine`).

A tine swinging in front of an electromagnetic pickup: the flux is bell-shaped in the tine's position
and the output is its rate of change, so the harmonics come from the pickup. `vel_sens`, `trem_hz`,
`trem` and `release_ms` act at trigger time or in the engine and are not part of this render.
Not a kdeval fitting target.
"""
import numpy as np

from .. import N, SR
from .common import Spec, noise_click, soft_drive

TINE = Spec([
    ("f0", 28, 2000, "log"), ("drop", 1.0, 8.0, "log"), ("drop_ms", 2, 80, "log"),
    ("t60", 0.05, 15.0, "log"), ("depth", 0.05, 2.0, "lin"), ("offset", 0.0, 1.5, "lin"),
    ("bell", 0.0, 1.0, "lin"), ("bell_ratio", 1.5, 12.0, "log"), ("bell_t60", 0.02, 3.0, "log"),
    ("punch", 0.0, 2.0, "lin"), ("punch_t60", 0.02, 3.0, "log"), ("beat", 0.0, 1.0, "lin"),
    ("vel_sens", 0.0, 1.0, "lin"), ("click", 0.0, 0.6, "lin"), ("click_ms", 1, 20, "log"),
    ("drive", 0.5, 6, "log"), ("trem_hz", 0.5, 10.0, "log"), ("trem", 0.0, 1.0, "lin"),
    ("release_ms", 0.0, 2000.0, "lin"),
])


def render_tine(p, sr=SR, n=N):
    t = np.arange(n) / sr
    f = p["f0"] * (1 + (p["drop"] - 1) * np.exp(-t / (p["drop_ms"] * 1e-3)))
    phase = np.cumsum(f) / sr
    bar = np.cumsum(f + 1.5 * p["beat"]) / sr
    over = np.cumsum(f * p["bell_ratio"]) / sr

    def env(t60):
        return 10 ** (-3 * t / t60)

    mix = 0.3 * p["beat"]
    body = (1 - mix) * np.sin(2 * np.pi * phase) + mix * np.sin(2 * np.pi * bar)
    bell = p["bell"] if p["f0"] * p["bell_ratio"] < 0.4 * sr else 0.0
    x = body * env(p["t60"]) * (1 + p["punch"] * env(p["punch_t60"])) \
        + bell * env(p["bell_t60"]) * np.sin(2 * np.pi * over)
    z = p["offset"] + p["depth"] * x
    flux = np.concatenate([[np.exp(-p["offset"] ** 2)], np.exp(-z * z)])
    a = 2 * np.pi * np.arange(64) / 64
    zs = p["offset"] + p["depth"] * np.sin(a)
    top = max(0.05, np.max(np.abs(2 * zs * np.exp(-zs * zs) * p["depth"] * np.cos(a))))
    y = np.diff(flux) * sr / (2 * np.pi * f) / top
    return soft_drive(y + noise_click(p["click"], p["click_ms"], 2000.0, n=n), p["drive"])
