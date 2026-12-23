"""Fit the `shaker` source to recordings of real shakers, played down (forward) and up (return).

Recordings (all CC0): https://github.com/sgossner/VCSL "Idiophones/Struck Idiophones" and
https://github.com/sfzinstruments/virtuosity_drums Samples/perc/close. Put the takes of the folders
named in KINDS into one directory. Each stroke direction is stored as its loudness curve, the level of
24 bands and how grainy it is; bells and jingles also as 24 partials. Writes
crates/kd-dsp/src/shaker_data.rs.

Usage: python3 experiments/tools/fit_shakers.py DIR_WITH_WAVS
"""
import pathlib, sys
import numpy as np
from fit_cymbals import SR, load, modes

N_BANDS, N_POINTS, N_JINGLES = 24, 48, 24
EDGES = np.geomspace(600.0, 22000.0, N_BANDS + 1)
# order = the values of the `kind` parameter: (name, down takes, up takes, has jingles)
KINDS = [("large shaker", "LShaker_Shake1D", "LShaker_Shake1U", False),
         ("small shaker", "Mid_ShakerDouble_Down", "Mid_ShakerDouble_Up", False),
         ("small shaker, high and fast", "Mid_ShakerHighFaster_Down", "Mid_ShakerHighFaster_Up", False),
         ("small shaker, low and fast", "Mid_ShakerLowFaster_Down", "Mid_ShakerLowFaster_Up", False),
         ("cabasa", "Cabasa1_Rub_v2", "Cabasa1_Rub_v1", False),
         ("tambourine", "tambourine_down", "tambourine_up", True),
         ("orchestral tambourine", "Tamb1_Shake", "Tamb1_Shake", True),
         ("sleigh bells", "Sleighbells_Hit", "Sleighbells_Hit", True)]


def take(path):
    """The stroke itself, from where it rises out of the noise to where it falls back."""
    x = load(path).mean(1)
    spec = np.fft.rfft(x)
    spec[np.fft.rfftfreq(len(x), 1 / SR) < 500] = 0
    x = np.fft.irfft(spec, len(x))
    e = np.sqrt(np.convolve(x ** 2, np.ones(480) / 480, "same"))
    i = np.nonzero(e > e.max() * 0.06)[0]
    return x[max(0, i[0] - 240):i[-1] + 1]


def box(x, n):
    n = min(n, len(x))
    return np.convolve(x, np.ones(n) / n, "same")


def grain_stats(x):
    """How uneven the level is over 1 ms (single beads) and over 8 ms (clumps of them)."""
    e = (x[: len(x) // 48 * 48].reshape(-1, 48) ** 2).mean(1)
    fine = np.std(e / (box(e, 21) + 1e-20))
    m = box(e, 8)
    mid = np.std(m / (box(e, 60) + 1e-20))
    return np.array([fine, mid])


def band_cover(fr, df):
    return np.array([np.clip((np.minimum(fr + df / 2, hi) - np.maximum(fr - df / 2, lo)) / df, 0, 1)
                     for lo, hi in zip(EDGES[:-1], EDGES[1:])])


def responses():
    f = np.linspace(10, SR / 2 - 10, 6000)
    z = np.exp(-2j * np.pi * f / SR)
    M = np.zeros((N_BANDS, N_BANDS))
    for j, (lo, hi) in enumerate(zip(EDGES[:-1], EDGES[1:])):
        fc = min(np.sqrt(lo * hi), 0.42 * SR)
        w, al = 2 * np.pi * fc / SR, 0
        al = np.sin(w) / (2 * 0.9 * fc / (hi - lo))
        H = al / (1 + al) * (1 - z ** 2) / (1 - 2 * np.cos(w) / (1 + al) * z + (1 - al) / (1 + al) * z ** 2)
        P = np.abs(H) ** 4 * (1 / 3) / len(f)
        for i in range(N_BANDS):
            M[i, j] = P[(f >= EDGES[i]) & (f < EDGES[i + 1])].sum()
    return M


def direction(paths, M):
    takes = [take(p) for p in paths]
    length = float(np.median([len(x) for x in takes])) / SR
    # loudness curve: every take stretched to the same length, then averaged
    env = np.zeros(N_POINTS)
    for x in takes:
        e = np.sqrt(box(x ** 2, max(480, int(SR * 0.012))))
        env += np.interp(np.linspace(0, 1, N_POINTS), np.linspace(0, 1, len(e)), e / e.max())
    env /= env.max()
    env[0] = env[-1] = 0.0
    # spectrum while it sounds
    fr = np.fft.rfftfreq(1 << 16, 1 / SR)
    cover = band_cover(fr, SR / (1 << 16))
    level = np.zeros(N_BANDS)
    for x in takes:
        P = np.abs(np.fft.rfft(x, 1 << 16)) ** 2
        level += cover @ P / P[fr > 600].sum()
    level /= len(takes)
    g = level / np.maximum(M.sum(0), 1e-12)
    for _ in range(80):
        g *= level / np.maximum(M @ g, 1e-20)
        g = np.minimum(g, 1e6)
    amp = np.sqrt(g)
    amp *= 0.17 / np.sqrt((M @ g).sum())                     # same loudness at the top of the curve
    return length, env, amp, np.mean([grain_stats(x) for x in takes], 0), takes


def simulate(rng, env, length, amp, rate, grain_ms, clump):
    n = int(length * SR)
    hit = (rng.random(n) < rate / SR)
    a = np.where(hit, 0.15 + 2.2 * rng.random(n) ** 3, 0.0)
    k = np.exp(-1 / (grain_ms * 1e-3 * SR))
    L = int(8 * grain_ms * 1e-3 * SR) + 1
    s = np.convolve(a, k ** np.arange(L))[:n] + 0.02
    lp = np.convolve(rng.standard_normal(n + 512), np.hanning(512) / 256)[256:256 + n]
    mod = np.maximum(0, 1 + clump * lp / (lp.std() + 1e-12))
    x = s * mod * (2 * rng.random(n) - 1) * np.interp(np.linspace(0, 1, n), np.linspace(0, 1, N_POINTS), env)
    f = np.fft.rfftfreq(n, 1 / SR)
    shape = np.interp(f, np.sqrt(EDGES[:-1] * EDGES[1:]), amp, left=0, right=amp[-1])
    return np.fft.irfft(np.fft.rfft(x) * shape, n)


def fit_grain(env, length, amp, target):
    best = None
    for rate in (400, 900, 1800, 3500, 7000, 14000):
        for grain in (0.25, 0.6, 1.4, 3.0):
            for clump in (0.0, 0.2, 0.4, 0.65):
                rng = np.random.default_rng(1)
                st = np.mean([grain_stats(simulate(rng, env, length, amp, rate, grain, clump)) for _ in range(3)], 0)
                err = np.sum(np.log(st / target) ** 2)
                if best is None or err < best[0]:
                    best = (err, rate, grain, clump, st)
    return best[1:]


def main():
    root = pathlib.Path(sys.argv[1])
    M = responses()
    rows = []
    for name, down, up, jingles in KINDS:
        dirs = []
        for stem in (down, up):
            paths = sorted(p for p in root.glob("*.wav") if p.name.startswith(stem))
            assert paths, stem
            length, env, amp, st, takes = direction(paths, M)
            rate, grain, clump, got = fit_grain(env, length, amp, st)
            print(f"{name:30s} {stem:28s} {length*1000:4.0f} ms, grain {st.round(2)} -> {got.round(2)}"
                  f" at {rate}/s {grain} ms clump {clump}")
            dirs.append((length, env, amp, rate, grain, clump))
        found = []
        if jingles:
            found = modes(load(sorted(p for p in root.glob("*.wav") if p.name.startswith(down))[0]))[:N_JINGLES]
        total = max([a for _, a, _, _ in found], default=1.0)
        ms = [(f, a / total, t) for f, a, t, _ in found] + [(1000.0, 0.0, 0.05)] * (N_JINGLES - len(found))
        rows.append((name, dirs, ms))
    num = lambda v: ", ".join(f"{x:.4e}" for x in v)
    out = ["// Generated by experiments/tools/fit_shakers.py from recordings of real shakers",
           "// (VCSL and virtuosity_drums, both CC0). Do not edit by hand.", "",
           f"pub const N_BANDS: usize = {N_BANDS};", f"pub const N_POINTS: usize = {N_POINTS};",
           f"pub const N_JINGLES: usize = {N_JINGLES};", f"pub const N_KINDS: usize = {len(KINDS)};", "",
           "/// Band edges in Hz.", "pub const EDGES: [f32; N_BANDS + 1] = ["
           + ", ".join(f"{e:.1f}" for e in EDGES) + "];", "",
           "pub struct Stroke {", "    pub seconds: f32,", "    /// Loudness over the stroke, 0..1.",
           "    pub env: [f32; N_POINTS],", "    pub bands: [f32; N_BANDS],",
           "    /// Bead collisions per second, how long each rings (ms), how much they bunch.",
           "    pub rate: f32,", "    pub grain_ms: f32,", "    pub clump: f32,", "}", "",
           "#[rustfmt::skip]", "pub const STROKES: [[Stroke; 2]; N_KINDS] = ["]
    for name, dirs, _ in rows:
        out.append(f"    // {name}: down, up")
        out.append("    [")
        for length, env, amp, rate, grain, clump in dirs:
            out.append(f"        Stroke {{ seconds: {length:.4}, rate: {rate:.1f}, grain_ms: {grain:.3}, clump: {clump:.3},")
            out.append(f"            env: [{num(env)}],")
            out.append(f"            bands: [{num(amp)}] }},")
        out.append("    ],")
    out += ["];", "", "/// Jingles and bells: frequency (Hz), relative level, RT60 (s).", "#[rustfmt::skip]",
            "pub const JINGLES: [[[f32; 3]; N_JINGLES]; N_KINDS] = ["]
    for name, _, ms in rows:
        out.append(f"    // {name}")
        out.append("    [" + ", ".join(f"[{f:.1f}, {a:.3e}, {t:.3f}]" for f, a, t in ms) + "],")
    out += ["];", ""]
    dst = pathlib.Path(__file__).resolve().parents[2] / "crates/kd-dsp/src/shaker_data.rs"
    dst.write_text("\n".join(out).replace("e+00", "e0"))
    print("wrote", dst)


if __name__ == "__main__":
    main()
