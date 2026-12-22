"""Python reference for the tonewheel organ source (see crates/kd-dsp/src/methods.rs, `Organ`).

Nine sine drawbars that hold, plus a decaying percussion tone. `gate_ms`, `release_ms`, `rotary`,
`fast` and `preamp` act in the engine and are not part of this render. Not a kdeval fitting target.
"""
import numpy as np

from .. import N, SR
from .common import Spec, noise_click, soft_drive

DRAWBARS = [0.5, 1.5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0]
BARS = ["b16", "b513", "b8", "b4", "b223", "b2", "b135", "b113", "b1"]

ORGAN = Spec([
    ("f0", 28, 2000, "log"), *[(b, 0.0, 8.0, "lin") for b in BARS],
    ("perc", 0.0, 1.5, "lin"), ("perc_harm", 2.0, 3.0, "lin"), ("perc_t60", 0.05, 1.5, "log"),
    ("click", 0.0, 0.6, "lin"), ("click_ms", 1, 20, "log"), ("drive", 0.5, 6, "log"),
    ("gate_ms", 50, 4000, "log"), ("release_ms", 5, 500, "log"), ("rotary", 0.0, 1.0, "lin"),
    ("fast", 0.0, 1.0, "lin"), ("preamp", 0.0, 1.0, "lin"),
])


def render_organ(p, sr=SR, n=N):
    i = np.arange(1, n + 1)
    phase = i * p["f0"] / sr
    levels = []
    for name, ratio in zip(BARS, DRAWBARS):
        bar = float(np.clip(np.rint(p[name]), 0, 8))
        levels.append(10 ** ((bar - 8) * 3 / 20) if bar > 0 and p["f0"] * ratio < 0.45 * sr else 0.0)
    y = sum(l * np.sin(2 * np.pi * phase * r) for l, r in zip(levels, DRAWBARS))
    y = y * 0.6 / max(sum(levels), 1.0) ** 0.7
    perc = p["perc"] * 10 ** (-3 * np.arange(n) / sr / p["perc_t60"])
    y = y + 0.5 * perc * np.sin(2 * np.pi * phase * np.rint(p["perc_harm"]))
    y = y * np.minimum(1.0, i / sr / 0.004)
    return soft_drive(y + noise_click(p["click"], p["click_ms"], 1500.0, n=n), p["drive"])
