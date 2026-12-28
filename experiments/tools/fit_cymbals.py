"""Fit the `cymbal` source to recordings of real cymbals heard by overhead microphones.

The recordings are the `Samples/oh` takes of https://github.com/sfzinstruments/virtuosity_drums
(CC0). Each cymbal is stored as noise in 20 bands, each with a fast and a slow decay, plus its 48
strongest partials. Writes crates/kd-dsp/src/cymbal_data.rs.

Usage: python3 experiments/tools/fit_cymbals.py PATH_TO/virtuosity_drums/Samples/oh
"""
import pathlib, subprocess, sys
import numpy as np

SR = 48000
N_BANDS, N_MODES = 20, 48
HIT_T60 = 0.08
EDGES = np.geomspace(150.0, 22000.0, N_BANDS + 1)
# order = the values of the `kind` parameter
KINDS = [("closed hat", "hh/oh_hh_closed_vl3_rr1"), ("half-open hat", "hh/oh_hh_half_vl3_rr1"),
         ("open hat", "hh/oh_hh_open_vl3_rr1"), ("ride", "ride/oh_ride_ride_vl2_rr1"),
         ("ride bell", "ride/oh_ride_bell_vl2_rr1"), ("crash", "crash/oh_crash_crash_vl3_rr1"),
         ("sizzle crash", "crash/oh_crash_sizzle_vl2_rr1"), ("flat ride", "flatride/oh_flatride_ride_vl2_rr1"),
         ("pedal hat", "hh/oh_hh_pedal_vl3_rr1")]


def load(path):
    raw = subprocess.run(["ffmpeg", "-v", "error", "-i", str(path), "-ac", "2", "-ar", str(SR), "-f", "f32le", "-"],
                         capture_output=True, check=True).stdout
    x = np.frombuffer(raw, np.float32).reshape(-1, 2).astype(float)
    a = np.abs(x).max(1)
    start = np.nonzero(a > a.max() * 0.05)[0][0]
    return x[max(0, start - 48):]


def stft(x, n, hop):
    x = np.pad(x, (0, n))
    w = np.hanning(n)
    return np.array([np.fft.rfft(x[i:i + n] * w) for i in range(0, len(x) - n, hop)])


def modes(x):
    """Partials that stand out from their surroundings: frequency, starting level, RT60."""
    n, hop = 4096, 512
    P = np.abs(stft(x[:, 0], n, hop))
    early = np.sqrt((P[1:12] ** 2).mean(0))
    fr = SR / n
    found = []
    for k in range(int(200 / fr), int(16000 / fr)):
        if early[k] < early[k - 1] or early[k] <= early[k + 1]:
            continue
        floor = np.median(early[max(0, k - 30):k + 30])
        if early[k] < 2.2 * floor:
            continue
        a, b, c = np.log(early[k - 1:k + 2] + 1e-12)
        d = 0.5 * (a - c) / (a - 2 * b + c)
        track = P[:, k - 1:k + 2].max(1)
        pk = int(track[:40].argmax())
        below = np.nonzero(track[pk:] < track[pk] * 0.0316)[0]          # -30 dB
        end = pk + (below[0] if len(below) else len(track) - pk)
        end = max(end, pk + 4)
        t = np.arange(pk, end) * hop / SR
        slope = np.polyfit(t, 20 * np.log10(track[pk:end] + 1e-12), 1)[0]
        t60 = float(np.clip(-60 / min(slope, -1.0), 0.03, 12.0))
        amp = 2 * np.sqrt(max(early[k] ** 2 - floor ** 2, 0)) / np.hanning(n).sum()
        amp *= 10 ** (3 * min(6 * hop / SR, t60 / 6) / t60)              # back to the strike
        found.append(((k + d) * fr, float(amp), t60, k))
    found.sort(key=lambda m: -m[1] ** 2 * m[2])
    return found[:N_MODES]


def band_envelopes(x, found):
    """Mean square in each band over time, with the partials taken out."""
    n, hop = 1024, 256
    P = sum(np.abs(stft(x[:, c], n, hop)) ** 2 for c in (0, 1)) / 2
    fr = np.fft.rfftfreq(n, 1 / SR)
    flat = P.copy()
    for f, *_ in found:
        k = int(round(f / (SR / n)))
        lo, hi = max(0, k - 1), min(len(fr), k + 2)
        around = np.median(P[:, max(0, k - 8):k + 9], axis=1)
        flat[:, lo:hi] = np.minimum(P[:, lo:hi], around[:, None])
    w = np.hanning(n)
    scale = 2 / (n * (w ** 2).sum())
    env = []
    for lo, hi in zip(EDGES[:-1], EDGES[1:]):
        # a bin belongs to a band in proportion to their overlap
        df = SR / n
        cover = np.clip((np.minimum(fr + df / 2, hi) - np.maximum(fr - df / 2, lo)) / df, 0, 1)
        env.append(flat @ cover * scale)
    return np.array(env), hop / SR


def fit_decay(e, dt):
    """e(t) ~ a1*10^(-6t/T1) + a2*10^(-6t/T2), after a bloom up to the peak."""
    sm = np.convolve(e, np.ones(5) / 5, "same")
    pk = int(sm[: int(0.4 / dt)].argmax())
    floor = np.percentile(sm[sm > 0], 3) * 2
    below = np.nonzero(sm[pk:] < max(sm[pk] * 1e-4, floor))[0]           # -40 dB or the noise floor
    end = pk + (below[0] if len(below) else len(sm) - pk)
    end = max(end, pk + 6)
    y = sm[pk:end]
    t = np.arange(pk, end) * dt
    w = 1.0 / (y + y.max() * 1e-4)
    grid = np.geomspace(0.03, 14.0, 36)
    D = 10 ** (-6 * t[:, None] / grid[None, :])
    best = None
    for i in range(len(grid)):
        for j in range(i, len(grid)):
            A = D[:, [i, j]] * w[:, None]
            a, *_ = np.linalg.lstsq(A, y * w, rcond=None)
            a = np.maximum(a, 0)
            err = np.sum((np.log(D[:, [i, j]] @ a + 1e-20) - np.log(y + 1e-20)) ** 2)
            if best is None or err < best[0]:
                best = (err, a[0], grid[i], a[1], grid[j])
    bloom = max(0.0, pk * dt - 0.008) / 2.5
    return [float(best[1]), float(best[2]), float(best[3]), float(best[4]), float(bloom)]


def responses():
    """Power the band filters (two RBJ band-passes in series) put into each measured band."""
    f = np.linspace(10, SR / 2 - 10, 6000)
    z = np.exp(-2j * np.pi * f / SR)
    M = np.zeros((N_BANDS, N_BANDS))
    for j in range(N_BANDS):
        lo, hi = EDGES[j], EDGES[j + 1]
        fc = min(np.sqrt(lo * hi), 0.42 * SR)
        q = 0.9 * fc / (hi - lo)
        w = 2 * np.pi * fc / SR
        al = np.sin(w) / (2 * q)
        H = al / (1 + al) * (1 - z ** 2) / (1 - 2 * np.cos(w) / (1 + al) * z + (1 - al) / (1 + al) * z ** 2)
        P = np.abs(H) ** 4 * (1 / 3) / len(f)                            # white noise in [-1, 1]
        for i in range(N_BANDS):
            M[i, j] = P[(f >= EDGES[i]) & (f < EDGES[i + 1])].sum()
    return M


def fit(path, M):
    x = load(path)
    found = modes(x)
    env, dt = band_envelopes(x, found)
    bands = [fit_decay(e, dt) for e in env]
    # the strike itself: what the first 30 ms hold beyond (or short of) the two decays
    t = (np.arange(int(0.03 * SR)) + 0.5) / SR
    for b, e in zip(bands, env):
        real = e[: int(0.03 / dt)].mean()

        def model(bloom):
            swell = 1 - np.exp(-t / bloom) if bloom > 1e-4 else 1.0
            return np.mean((b[0] * 10 ** (-6 * t / b[1]) + b[2] * 10 ** (-6 * t / b[3])) * swell ** 2)

        if model(b[4]) > 1.4 * real:                                    # it swells in: slow the rise
            lo, hi = max(b[4], 1e-4), 0.3
            for _ in range(30):
                mid = np.sqrt(lo * hi)
                lo, hi = (mid, hi) if model(mid) > real else (lo, mid)
            b[4] = float(lo)
        excess = max(real - model(b[4]), 0.0)
        b.append(float(excess / np.mean(10 ** (-6 * t / HIT_T60))))
    for part in (0, 2, 5):
        target = np.array([b[part] for b in bands])
        g = target / np.maximum(M.sum(0), 1e-12)
        for _ in range(60 if target.any() else 0):
            g *= target / np.maximum(M @ g, 1e-20)
            g = np.minimum(g, 1e4)
        for b, v in zip(bands, g):
            b[part] = float(np.sqrt(v))                                  # amplitude
    # level: the loudest 50 ms of every cymbal at the same RMS
    loud = np.sqrt(max(np.mean(x[i:i + 2400] ** 2) for i in range(0, min(len(x) - 2400, SR), 480)))
    k = 0.38 / loud
    for b in bands:
        b[0] *= k
        b[2] *= k
        b[5] *= k
    return bands, [(f, a * k, t) for f, a, t, _ in found]


def main():
    root = pathlib.Path(sys.argv[1])
    M = responses()
    out = ["// Generated by experiments/tools/fit_cymbals.py from overhead recordings of real cymbals",
           "// (virtuosity_drums, CC0). Do not edit by hand.", "",
           f"pub const N_BANDS: usize = {N_BANDS};", f"pub const N_MODES: usize = {N_MODES};",
           f"pub const N_KINDS: usize = {len(KINDS)};", "",
           "/// Band edges in Hz.", "pub const EDGES: [f32; N_BANDS + 1] = ["
           + ", ".join(f"{e:.1f}" for e in EDGES) + "];", ""]
    B, Md = [], []
    for name, f in KINDS:
        bands, ms = fit(root / (f + ".flac"), M)
        ms += [(1000.0, 0.0, 0.1)] * (N_MODES - len(ms))
        B.append((name, bands))
        Md.append((name, ms))
        print(name, len([m for m in ms if m[1] > 0]), "partials")
    out += ["/// Per kind and band: fast amplitude, its RT60, slow amplitude, its RT60, bloom time (s), and the",
            "/// amplitude of the strike itself, which dies in `HIT_T60` seconds.",
            f"pub const HIT_T60: f32 = {HIT_T60};", "#[rustfmt::skip]", "pub const BANDS: [[[f32; 6]; N_BANDS]; N_KINDS] = ["]
    for name, bands in B:
        out.append(f"    // {name}")
        out.append("    [")
        out += ["        [" + ", ".join(f"{v:.5}" if i in (1, 3, 4) else f"{v:.4e}" for i, v in enumerate(b)) + "],"
                for b in bands]
        out.append("    ],")
    out += ["];", "", "/// Per kind: partials as frequency (Hz), amplitude, RT60 (s).", "#[rustfmt::skip]",
            "pub const MODES: [[[f32; 3]; N_MODES]; N_KINDS] = ["]
    for name, ms in Md:
        out.append(f"    // {name}")
        out.append("    [")
        out += [f"        [{f:.1f}, {a:.4e}, {t:.3f}]," for f, a, t in ms]
        out.append("    ],")
    out += ["];", ""]
    dst = pathlib.Path(__file__).resolve().parents[2] / "crates/kd-dsp/src/cymbal_data.rs"
    dst.write_text("\n".join(out).replace("e+00", "e0"))
    print("wrote", dst)


if __name__ == "__main__":
    main()
