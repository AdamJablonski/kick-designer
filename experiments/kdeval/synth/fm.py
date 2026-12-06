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


# ------------------------------------------------------------------ 4-operator FM with algorithms
# Operator 1 is the main carrier (ratio 1, amplitude T60). Operators 2-4 have their own frequency
# ratio, index (as modulator) / level (index/12, as carrier) and exponential decay; operator 4 has
# self-feedback. ALGOS[a] = (modulators of op1, of op2, of op3, carriers). Ops are computed 4 -> 1.
ALGOS = [
    ([2], [3], [4], [1]),           # 0: 4 > 3 > 2 > 1 stack
    ([2], [3, 4], [], [1]),         # 1: (3 + 4) > 2 > 1
    ([2, 3], [], [4], [1]),         # 2: 4 > 3 > 1 and 2 > 1
    ([2, 3, 4], [], [], [1]),       # 3: 2, 3, 4 all into 1
    ([2], [], [4], [1, 3]),         # 4: two pairs: 2 > 1, 4 > 3
    ([4], [4], [4], [1, 2, 3]),     # 5: 4 into three carriers
    ([], [], [4], [1, 2, 3]),       # 6: 4 > 3, plus plain 1 and 2
    ([], [], [], [1, 2, 3, 4]),     # 7: additive (all carriers)
]

FM4 = Spec([
    ("f_end", 28, 1200, "log"), ("ratio", 1.0, 8.0, "log"), ("tau_ms", 2, 80, "log"),
    ("t60", 0.05, 1.8, "log"), ("algo", 0.0, 7.0, "lin"),
    ("r2", 0.25, 16.0, "log"), ("r3", 0.25, 16.0, "log"), ("r4", 0.25, 16.0, "log"),
    ("i2", 0.0, 12.0, "lin"), ("i3", 0.0, 12.0, "lin"), ("i4", 0.0, 12.0, "lin"),
    ("d2", 1, 1000, "log"), ("d3", 1, 1000, "log"), ("d4", 1, 1000, "log"),
    ("fb", 0.0, 1.0, "lin"), ("click", 0.0, 0.6, "lin"), ("click_ms", 1, 20, "log"),
    ("drive", 0.5, 6, "log"),
])


def render_fm4(p, sr=SR, n=N):
    t = np.arange(n) / sr
    fc = p["f_end"] * (1 + (p["ratio"] - 1) * np.exp(-t / (p["tau_ms"] * 1e-3)))
    ratio = [1.0, p["r2"], p["r3"], p["r4"]]
    ph = [np.cumsum(fc * r) / sr for r in ratio]
    env = [10 ** (-3 * t / p["t60"])] + [np.exp(-t / (p[f"d{k}"] * 1e-3)) for k in (2, 3, 4)]
    idx = [1.0, p["i2"], p["i3"], p["i4"]]
    mods1, mods2, mods3, car = ALGOS[int(np.clip(np.rint(p["algo"]), 0, 7))]
    mods = {1: mods1, 2: mods2, 3: mods3, 4: []}
    carriers = set(car)
    fb = p["fb"]
    out = np.zeros(n)
    s4 = 0.0
    for i in range(n):
        o = {}  # modulator contribution of each op this sample
        y = 0.0
        for k in (4, 3, 2, 1):
            m = sum(o[j] for j in mods[k])
            if k == 4:
                s4 = np.sin(2 * np.pi * ph[3][i] + fb * s4 + m)
                s = s4
            else:
                s = np.sin(2 * np.pi * ph[k - 1][i] + m)
            o[k] = idx[k - 1] * env[k - 1][i] * s
            if k in carriers:
                y += env[0][i] * s if k == 1 else idx[k - 1] / 12.0 * env[k - 1][i] * s
        out[i] = y / len(carriers)
    x = out + noise_click(p["click"], p["click_ms"], 3000.0, n=n)
    return soft_drive(x, p["drive"])
