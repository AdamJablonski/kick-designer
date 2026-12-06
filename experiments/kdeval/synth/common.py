import numpy as np
from scipy.signal import butter, sosfilt

from .. import N, SR


class Spec:
    """Parameter space: unit cube [0,1]^d <-> named physical parameters."""

    def __init__(self, items):
        self.items = items            # (name, lo, hi, 'lin'|'log')
        self.dim = len(items)

    def decode(self, u):
        u = np.clip(u, 0.0, 1.0)
        out = {}
        for x, (name, lo, hi, kind) in zip(u, self.items):
            out[name] = lo * (hi / lo) ** x if kind == "log" else lo + (hi - lo) * x
        return out


def noise_click(level, t60_ms, hp_hz, n=N, seed=1234):
    """Deterministic high-passed noise burst with exponential decay."""
    if level <= 0:
        return np.zeros(n)
    rng = np.random.default_rng(seed)
    t = np.arange(n) / SR
    x = rng.standard_normal(n) * 10 ** (-3 * t / (t60_ms * 1e-3))
    sos = butter(2, min(hp_hz, SR * 0.45) / (SR / 2), "highpass", output="sos")
    return level * sosfilt(sos, x)


def soft_drive(x, drive):
    return np.tanh(drive * x) / np.tanh(drive)


def t_axis(n=N):
    return np.arange(n) / SR
