"""Python reference for the beater model and the resonator bank (see crates/kd-dsp/src/beater.rs).

Deterministic parts (contact force for felt / metal ball / plastic / wood, tone filter, resonator
bank) are checked against the Rust port through spec/golden.json. The brush is noise-based and is
only checked statistically (tests/test_beater.py).
"""
import numpy as np
from scipy.signal import lfilter

from .. import N, SR
from .common import Spec

KINDS = ["none", "felt", "metal ball", "plastic", "wood stick", "brush"]
BASE_MS = {1: 4.0, 2: 0.12, 3: 0.6, 4: 0.9}
BASE_HZ = {1: 1800.0, 2: 22000.0, 3: 12000.0, 4: 9000.0, 5: 5000.0}
WOOD_BOUNCES = [(9.0, 0.3), (17.0, 0.12)]


def _vel(v):
    return min(1.0, max(0.05, v))


def contact_len(kind, hardness, velocity, sr=SR):
    t_ms = BASE_MS[kind] * 4.0 ** (0.5 - hardness) * _vel(velocity) ** -0.2
    return max(2, int(round(t_ms * 1e-3 * sr)))


def _pulse(length):
    s = np.sin(np.pi * (np.arange(length) + 0.5) / length)
    return s * np.sqrt(np.maximum(s, 0.0))


def contact(kind, hardness, velocity, sr=SR, n=800):
    """(force, layer) for kinds 1-4: unit-area pulse, and the same pulse on a peak-1 scale."""
    length = contact_len(kind, hardness, velocity, sr)
    p = _pulse(length)
    area = p.sum()
    layer = np.zeros(n)
    layer[:length] += p[: max(0, min(length, n))]
    if kind == 4:
        for ms, w in WOOD_BOUNCES:
            off = int(round(ms * 1e-3 * sr))
            if off < n:
                m = min(length, n - off)
                layer[off:off + m] += w * p[:m]
    return layer / area, layer


def tone_filter(x, kind, hardness, velocity, mix=1.0, sr=SR):
    fc = BASE_HZ.get(kind, np.inf) * 4.0 ** (hardness - 0.5) * (0.4 + 0.6 * _vel(velocity))
    if mix <= 0 or not np.isfinite(fc) or fc >= 0.45 * sr:
        return np.asarray(x, float)
    a = np.exp(-2 * np.pi * fc / sr)
    y = lfilter([1 - a], [1, -a], lfilter([1 - a], [1, -a], x))
    return x + mix * (y - x)


# ----------------------------------------------------------------------------- resonator bank
N_RES = 8
RESON = Spec(
    [("f0", 40, 4000, "log")]
    + [(f"r{i}", 1.0, 12.0, "log") for i in range(1, N_RES)]
    + [(f"t{i}", 0.02, 2.0, "log") for i in range(N_RES)]
    + [(f"g{i}", 0.0, 1.0, "lin") for i in range(N_RES)]
    + [("doublet", 0.0, 1.0, "lin")]
)


def doublet_partners(n, doublet, seed=2468):
    """Frequency factor of each mode's partner (1 + up to 0.6 % x `doublet`), from an integer LCG."""
    s = seed
    out = []
    for _ in range(n):
        s = (s * 1664525 + 1013904223) & 0xFFFFFFFF
        out.append(1.0 + doublet * 0.006 * (0.4 + 0.6 * s / 4294967296.0))
    return out


def render_reson(p, exc=None, sr=SR, n=N):
    """Sum of 2-pole resonators driven by `exc` (default: a unit impulse = no beater)."""
    x = np.zeros(n)
    if exc is None:
        x[0] = 1.0
    else:
        x[: len(exc)] = exc[:n]
    out = np.zeros(n)
    partner = doublet_partners(N_RES, p.get("doublet", 0.0))
    for i in range(N_RES):
        ratio = 1.0 if i == 0 else p[f"r{i}"]
        f = min(p["f0"] * ratio, 0.45 * sr)
        w = 2 * np.pi * f / sr
        rad = 10 ** (-3.0 / (p[f"t{i}"] * sr))
        out += lfilter([p[f"g{i}"] * np.sin(w)], [1, -2 * rad * np.cos(w), rad * rad], x)
        if p.get("doublet", 0.0) > 0:  # a slightly detuned partner (80 % level): the mode beats
            w2 = 2 * np.pi * min(f * partner[i], 0.45 * sr) / sr
            out += lfilter([0.8 * p[f"g{i}"] * np.sin(w2)], [1, -2 * rad * np.cos(w2), rad * rad], x)
    return out
