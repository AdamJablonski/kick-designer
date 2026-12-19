"""Python reference for the dense-plate hat / cymbal / sheet-metal source (see crates/kd-dsp/src/methods.rs, `Hat`).

A thin metal plate has hundreds of audible modes, getting denser with frequency, which ring
inharmonically and die faster the higher they are. This models that with `N_MODES` two-pole
resonators on a log-spaced lattice of `span` octaves above `f_lo`, each displaced by a
deterministic pseudo-random jitter (`chaos`), with decay `t60 * (f_lo/f)^damp`, level skewed by
`edge` (0 = bell/low modes, 1 = edge/high modes), a per-mode swell (`bloom`: high modes ring up
later, the crash-cymbal shimmer) and a short `snap` boost of the stick contact. The resonators are
driven by the beater's contact force (a unit impulse when there is no beater), so a harder beater
makes a brighter hat. With a low `f_lo`, wide `span` and long `t60` it is a generic sheet-metal,
pan, pot or glass generator.
"""
import numpy as np
from scipy.signal import lfilter

from .. import N, SR
from .beater import doublet_partners
from .common import Spec, noise_click, soft_drive

N_MODES = 32

HAT = Spec([
    ("f_lo", 200, 9000, "log"), ("span", 0.5, 5.0, "lin"), ("chaos", 0.0, 1.0, "lin"),
    ("t60", 0.03, 2.5, "log"), ("damp", 0.0, 2.0, "lin"), ("edge", 0.0, 1.0, "lin"),
    ("bloom", 0.0, 1.0, "lin"), ("snap", 0.0, 4.0, "lin"),
    ("click", 0.0, 0.6, "lin"), ("click_ms", 1, 30, "log"), ("drive", 0.5, 6, "log"),
    ("doublet", 0.0, 1.0, "lin"),
])


def modes(p, sr=SR):
    """(frequency Hz, t60 s, level, swell time constant s) of every mode; integer LCG so Rust matches."""
    s = 12345
    fs, ts, gs, taus = [], [], [], []
    for k in range(N_MODES):
        s = (s * 1664525 + 1013904223) & 0xFFFFFFFF
        ja = s / 4294967296.0
        s = (s * 1664525 + 1013904223) & 0xFFFFFFFF
        gb = s / 4294967296.0
        pos = min(max((k + (ja - 0.5) * p["chaos"] * 2.4) / (N_MODES - 1), 0.0), 1.0)
        f = min(p["f_lo"] * 2.0 ** (p["span"] * pos), 0.45 * sr)
        t60 = max(p["t60"] * (p["f_lo"] / f) ** p["damp"], 0.004)
        g = (0.35 + 0.65 * gb) * (f / p["f_lo"]) ** (p["edge"] - 0.5)
        fs.append(f)
        ts.append(t60)
        gs.append(g)
        taus.append(p["bloom"] * 0.03 * pos)
    return fs, ts, gs, taus


def render_hat(p, exc=None, sr=SR, n=N):
    x = np.zeros(n)
    if exc is None:
        x[0] = 1.0
    else:
        x[: len(exc)] = exc[:n]
    fs, ts, gs, taus = modes(p, sr)
    dbl = p["doublet"] > 0
    norm = 1.5 / np.sqrt(sum(g * g for g in gs) * (1.64 if dbl else 1.0))
    partner = doublet_partners(N_MODES, p["doublet"], seed=54321)
    i = np.arange(n)
    out = np.zeros(n)
    for k, (f, t60, g, tau) in enumerate(zip(fs, ts, gs, taus)):
        w = 2 * np.pi * f / sr
        rad = 10 ** (-3.0 / (t60 * sr))
        y = lfilter([g * np.sin(w)], [1, -2 * rad * np.cos(w), rad * rad], x)
        if dbl:  # detuned partner at 80 % level: the mode beats
            w2 = 2 * np.pi * min(f * partner[k], 0.45 * sr) / sr
            y = y + lfilter([0.8 * g * np.sin(w2)], [1, -2 * rad * np.cos(w2), rad * rad], x)
        m = 1.0 if tau <= 0 else 1 - np.exp(-1.0 / (tau * sr))
        out += y * (1 - (1 - m) ** (i + 1))
    out *= norm * (1 + p["snap"] * np.exp(-i / (0.002 * sr)))
    out += noise_click(p["click"], p["click_ms"], 7000.0, n=n)
    return soft_drive(out, p["drive"])
