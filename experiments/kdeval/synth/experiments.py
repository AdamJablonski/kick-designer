"""Candidate synthesis methods under test. Each exposes SPEC and render(params) -> clip.

osc        - analog oscillator kick, the baseline (#2)
duffing    - nonlinear Duffing oscillator kick (#17)
dispersion - allpass-chain click->chirp kick (#18)
cycle      - cycle-by-cycle kick with free early cycles (#19)
modal      - 6-mode resonator bank (#4)
"""
import numpy as np
from scipy.signal import sosfilt

from .. import N, SR
from .common import Spec, noise_click, soft_drive, t_axis

# -------------------------------------------------------------------- osc
OSC = Spec([
    ("f_end", 28, 140, "log"), ("ratio", 1.0, 8.0, "log"), ("tau_ms", 2, 80, "log"),
    ("t60", 0.05, 1.8, "log"), ("click", 0.0, 0.6, "lin"), ("click_hp", 1000, 8000, "log"),
    ("click_ms", 1, 20, "log"), ("drive", 0.5, 6, "log"),
])


def render_osc(p):
    t = t_axis()
    f = p["f_end"] * (1 + (p["ratio"] - 1) * np.exp(-t / (p["tau_ms"] * 1e-3)))
    body = np.sin(2 * np.pi * np.cumsum(f) / SR) * 10 ** (-3 * t / p["t60"])
    x = body + noise_click(p["click"], p["click_ms"], p["click_hp"])
    return soft_drive(x, p["drive"])


# ---------------------------------------------------------------- duffing
DUFFING = Spec([
    ("f0", 28, 160, "log"), ("zeta", 0.004, 0.25, "log"), ("nl", 0.0, 80.0, "lin"),
    ("click", 0.0, 0.6, "lin"), ("click_hp", 1000, 8000, "log"), ("click_ms", 1, 20, "log"),
    ("drive", 0.5, 6, "log"),
])


def render_duffing(p, oversample=2):
    """x'' + 2 zeta w0 x' + w0^2 x (1 + nl x^2) = 0, struck with v0 = w0 (amplitude ~1).

    Start pitch ~= f0*sqrt(1+0.75*nl); the glide follows amplitude decay (physics, not an envelope).
    """
    w0 = 2 * np.pi * p["f0"]
    dt = 1.0 / (SR * oversample)
    c1, c2, nl = 2 * p["zeta"] * w0, w0 * w0, p["nl"]
    x, v = 0.0, w0
    out = np.empty(N)
    for n in range(N * oversample):
        a = -c1 * v - c2 * x * (1.0 + nl * x * x)
        v += a * dt          # semi-implicit (symplectic) Euler
        x += v * dt
        if n % oversample == 0:
            out[n // oversample] = x
    out = np.nan_to_num(out)
    out = out / (np.max(np.abs(out)) + 1e-12)
    return soft_drive(out + noise_click(p["click"], p["click_ms"], p["click_hp"]), p["drive"])


# ------------------------------------------------------------- dispersion
DISP = Spec([
    ("pulse_ms", 0.1, 3.0, "log"), ("sections", 20, 150, "lin"), ("a0", -0.98, -0.3, "lin"),
    ("a1", -0.98, -0.3, "lin"), ("t60", 0.05, 1.5, "log"), ("tail_f", 28, 160, "log"),
    ("tail_t60", 0.05, 1.5, "log"), ("tail_level", 0.0, 1.5, "lin"), ("drive", 0.5, 6, "log"),
])


def render_dispersion(p):
    m = int(round(p["sections"]))
    a = np.linspace(p["a0"], p["a1"], m)
    pulse = np.zeros(N)
    L = max(2, int(p["pulse_ms"] * 1e-3 * SR))
    pulse[:L] = np.sin(np.pi * np.arange(L) / L)
    sos = np.zeros((m, 6))
    sos[:, 0], sos[:, 1], sos[:, 3], sos[:, 4] = a, 1.0, 1.0, a   # H = (a + z^-1)/(1 + a z^-1)
    chirp = sosfilt(sos, pulse)
    t = t_axis()
    chirp = chirp / (np.max(np.abs(chirp)) + 1e-12) * 10 ** (-3 * t / p["t60"])
    tail = np.sin(2 * np.pi * p["tail_f"] * t) * 10 ** (-3 * t / p["tail_t60"]) * p["tail_level"]
    return soft_drive(chirp + tail, p["drive"])


# ------------------------------------------------------------------ cycle
K_FREE = 8   # first cycles get individual period and amplitude offsets
CYCLE = Spec(
    [("f_start", 50, 500, "log"), ("f_end", 28, 110, "log"), ("tau_cycles", 1, 20, "log"),
     ("t60", 0.05, 1.8, "log"), ("m0", 0.0, 1.0, "lin"), ("kc", 1, 25, "log"),
     ("click", 0.0, 0.6, "lin"), ("click_ms", 1, 20, "log"), ("drive", 0.5, 6, "log")]
    + [(f"dp{i}", -0.15, 0.15, "lin") for i in range(K_FREE)]
    + [(f"da{i}", -6.0, 6.0, "lin") for i in range(K_FREE)]
)


def render_cycle(p):
    """Body described as a list of cycles: per-cycle period, amplitude and waveform morph."""
    n_cyc = 120
    k = np.arange(n_cyc)
    f = p["f_end"] + (p["f_start"] - p["f_end"]) * np.exp(-k / p["tau_cycles"])
    P = SR / f
    P[:K_FREE] *= 1 + np.array([p[f"dp{i}"] for i in range(K_FREE)])
    amp_db = np.zeros(n_cyc)
    amp_db[:K_FREE] = [p[f"da{i}"] for i in range(K_FREE)]
    bounds = np.concatenate([[0.0], np.cumsum(P)])
    n = np.arange(N)
    ci = np.clip(np.searchsorted(bounds, n, side="right") - 1, 0, n_cyc - 1)
    phi = (n - bounds[ci]) / P[ci]
    morph = p["m0"] * np.exp(-ci / p["kc"])
    s = np.sin(2 * np.pi * phi)
    shaped = np.tanh(4 * s) / np.tanh(4)
    wave = (1 - morph) * s + morph * shaped
    t = t_axis()
    amp = 10 ** (-3 * t / p["t60"]) * 10 ** (amp_db[ci] / 20)
    return soft_drive(wave * amp + noise_click(p["click"], p["click_ms"], 3000), p["drive"])


# ------------------------------------------------------------------ modal
N_MODES = 6
MODAL = Spec(
    [("f0", 40, 400, "log"), ("glide", 0.0, 0.25, "lin"), ("glide_ms", 8, 200, "log"),
     ("click", 0.0, 0.6, "lin"), ("click_ms", 1, 20, "log")]
    + [(f"r{i}", 1.0, 5.0, "log") for i in range(1, N_MODES)]
    + [(f"t{i}", 0.03, 1.8, "log") for i in range(N_MODES)]
    + [(f"g{i}", 0.0, 1.0, "lin") for i in range(N_MODES)]
)


def render_modal(p):
    t = t_axis()
    glide = 1 + p["glide"] * np.exp(-t / (p["glide_ms"] * 1e-3))
    x = np.zeros(N)
    for i in range(N_MODES):
        r = 1.0 if i == 0 else p[f"r{i}"]
        ph = 2 * np.pi * np.cumsum(p["f0"] * r * glide) / SR
        x += p[f"g{i}"] * np.sin(ph) * 10 ** (-3 * t / p[f"t{i}"])
    x = x / (np.max(np.abs(x)) + 1e-12)
    return soft_drive(x + noise_click(p["click"], p["click_ms"], 3000), 1.0 + 1e-6)


EXPERIMENTS = {
    "osc": (OSC, render_osc),
    "duffing": (DUFFING, render_duffing),
    "dispersion": (DISP, render_dispersion),
    "cycle": (CYCLE, render_cycle),
    "modal": (MODAL, render_modal),
}
