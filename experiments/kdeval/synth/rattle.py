"""Python reference for the micro-impact source (see crates/kd-dsp/src/methods.rs, `Rattle`).

A stream of tiny impacts, each exciting a short damped resonance at a random frequency: a bouncing
ball (`accel` < 1: the gaps shrink), gravel or a chain falling (`accel` ~ 1, high rate, high
`jitter`), a rattling can (low rate, slow decay), glass shards, a coin settling. Gaps start at
1/`rate` seconds and are multiplied by `accel` after every impact (with `jitter` of random timing
error); each impact rings at f_lo * 2^(f_span * u) with T60 `hit_t60` and level 1 - amp_var * u'.
Up to 16 impacts ring at once (the oldest is stolen). The whole stream sits under one exponential
decay (`t60`). Random numbers come from an integer LCG so the Rust version matches exactly.
"""
import numpy as np

from .. import N, SR
from .common import Spec, soft_drive

VOICES = 16

RATTLE = Spec([
    ("rate", 3, 300, "log"), ("accel", 0.5, 1.5, "lin"), ("jitter", 0.0, 1.0, "lin"),
    ("f_lo", 200, 8000, "log"), ("f_span", 0.0, 4.0, "lin"),
    ("hit_t60", 0.004, 0.4, "log"), ("amp_var", 0.0, 1.0, "lin"),
    ("t60", 0.1, 4.0, "log"), ("drive", 0.5, 6, "log"),
])


def render_rattle(p, sr=SR, n=N):
    s = 987654321

    def u():
        nonlocal s
        s = (s * 1664525 + 1013904223) & 0xFFFFFFFF
        return s / 4294967296.0

    c1 = np.zeros(VOICES); c2 = np.zeros(VOICES); b = np.zeros(VOICES)
    y1 = np.zeros(VOICES); y2 = np.zeros(VOICES)
    nxt, gap, voice = 0.0, sr / p["rate"], 0
    amp_mul = 10 ** (-3.0 / (p["t60"] * sr))
    amp = 1.0
    out = np.zeros(n)
    for i in range(n):
        x = np.zeros(VOICES)
        while i >= nxt and gap >= 2.0:
            f = min(p["f_lo"] * 2.0 ** (p["f_span"] * u()), 0.45 * sr)
            a = 1.0 - p["amp_var"] * u()
            w = 2 * np.pi * f / sr
            rad = 10 ** (-3.0 / (p["hit_t60"] * sr))
            c1[voice] = 2 * rad * np.cos(w); c2[voice] = rad * rad; b[voice] = a * np.sin(w)
            y1[voice] = 0.0; y2[voice] = 0.0
            x[voice] = 1.0
            voice = (voice + 1) % VOICES
            nxt += gap * (1.0 + p["jitter"] * (u() - 0.5) * 2.0)
            gap *= p["accel"]
        y = c1 * y1 - c2 * y2 + b * x
        y2 = y1
        y1 = y
        out[i] = y.sum() * amp
        amp *= amp_mul
    return soft_drive(out, p["drive"])
