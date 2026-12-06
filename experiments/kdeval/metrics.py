"""Objective similarity metrics between a reference and a candidate clip.

Two groups, so that fitting cannot simply game the evaluation:
  * FIT metrics   (mrstft, logmel)  - used as the optimiser's loss
  * HELD-OUT      (env, f0, t60, centroid, attack) - never optimised directly;
                  `heldout_score` is the number experiments are gated on.
All functions take equal-length mono float arrays at kdeval.SR.
"""
import numpy as np

from . import SR

EPS = 1e-12


# ---------------------------------------------------------------- spectra
def stft_mag(x, n_fft, hop):
    pad = n_fft // 2
    xp = np.pad(x, (pad, pad))
    frames = np.lib.stride_tricks.sliding_window_view(xp, n_fft)[::hop]
    return np.abs(np.fft.rfft(frames * np.hanning(n_fft), axis=1))


def _mel_fb(n_fft, n_mels=64, fmin=30.0, fmax=11000.0, sr=SR):
    def hz2mel(f): return 2595 * np.log10(1 + f / 700)
    def mel2hz(m): return 700 * (10 ** (m / 2595) - 1)
    pts = mel2hz(np.linspace(hz2mel(fmin), hz2mel(fmax), n_mels + 2))
    bins = np.fft.rfftfreq(n_fft, 1 / sr)
    fb = np.zeros((n_mels, len(bins)))
    for i in range(n_mels):
        lo, c, hi = pts[i], pts[i + 1], pts[i + 2]
        up = (bins - lo) / (c - lo)
        dn = (hi - bins) / (hi - c)
        fb[i] = np.clip(np.minimum(up, dn), 0, None)
    return fb


_FB = {}


def logmel_db(x, n_fft=1024, hop=240, n_mels=64, floor_db=-80.0, ref_power=None):
    key = (n_fft, n_mels)
    if key not in _FB:
        _FB[key] = _mel_fb(n_fft, n_mels)
    p = (stft_mag(x, n_fft, hop) ** 2) @ _FB[key].T
    ref = np.max(p) if ref_power is None else ref_power
    return np.maximum(10 * np.log10(p / (ref + EPS) + 1e-10), floor_db)


# ------------------------------------------------------------ FIT metrics
MR_SIZES = (256, 1024, 4096)


def mrstft(x, y, sizes=MR_SIZES):
    """Multi-resolution STFT: mean of spectral convergence + log-magnitude L1."""
    tot = 0.0
    for n in sizes:
        X, Y = stft_mag(x, n, n // 4), stft_mag(y, n, n // 4)
        sc = np.linalg.norm(Y - X) / (np.linalg.norm(Y) + EPS)
        floor = 1e-4 * np.max(Y) + EPS
        lm = np.mean(np.abs(np.log(Y + floor) - np.log(X + floor)))
        tot += sc + lm
    return tot / len(sizes)


def logmel(x, y):
    """Mean absolute log-mel difference in dB (reference peak sets 0 dB)."""
    ref = np.max((stft_mag(y, 1024, 240) ** 2) @ _mel_fb(1024).T)
    return float(np.mean(np.abs(logmel_db(x, ref_power=ref) - logmel_db(y, ref_power=ref))))


# --------------------------------------------------------- HELD-OUT metrics
def envelope_db(x, frame_ms=10.0, floor=-80.0):
    n = int(frame_ms * 1e-3 * SR)
    m = len(x) // n
    rms = np.sqrt(np.mean(x[: m * n].reshape(m, n) ** 2, axis=1))
    return np.maximum(20 * np.log10(rms / (np.max(rms) + EPS) + 1e-10), floor)


def env_err(x, y):
    """Mean |dB difference| of 10 ms RMS envelopes over frames audible in either clip."""
    ex, ey = envelope_db(x), envelope_db(y)
    act = np.maximum(ex, ey) > -60
    return float(np.mean(np.abs(ex - ey)[act])) if act.any() else 0.0


def f0_track(x, win=2048, hop=480, fmin=25.0, fmax=1000.0, rel_db=-15.0):
    """Lowest-strong-partial track -> (frequency Hz per frame, found mask, frame energy dB).

    Membranes have no true fundamental (autocorrelation reports meaningless subharmonics), so
    the "pitch" is the lowest spectral peak within `rel_db` of the frame's strongest peak below
    2 kHz. For harmonic kicks this equals f0; for toms/congas it follows the lowest mode."""
    nfft = 8192
    freqs = np.fft.rfftfreq(nfft, 1 / SR)
    band = (freqs >= fmin) & (freqs <= 2000.0)
    w = np.hanning(win)
    f0, found, en = [], [], []
    for s in range(0, len(x) - win, hop):
        fr = x[s:s + win] * w
        en.append(10 * np.log10(np.sum(fr ** 2) + EPS))
        mag = np.abs(np.fft.rfft(fr, nfft))
        m = np.where(band, mag, 0.0)
        top = m.max()
        if top < 1e-4:
            f0.append(0.0); found.append(False); continue
        thr = top * 10 ** (rel_db / 20)
        pk = np.flatnonzero((m[1:-1] >= m[:-2]) & (m[1:-1] > m[2:]) & (m[1:-1] >= thr)) + 1
        pk = pk[freqs[pk] <= fmax]
        if len(pk) == 0:
            f0.append(0.0); found.append(False); continue
        k = pk[0]
        a, b, c = np.log(m[k - 1] + EPS), np.log(m[k] + EPS), np.log(m[k + 1] + EPS)
        d = a - 2 * b + c
        k = k + (0.5 * (a - c) / d if d != 0 else 0.0)
        f0.append(k * SR / nfft); found.append(True)
    en = np.array(en)
    return np.array(f0), np.array(found), en - en.max()


def f0_cents(x, y):
    """Mean lowest-partial error in cents (capped at 600) over frames where the reference has a partial.

    Returns None when the reference has no pitched frames (e.g. noisy clap)."""
    fx, vx, _ = f0_track(x)
    fy, vy, ey = f0_track(y)
    use = vy & (ey > -40)
    if use.sum() < 3:
        return None
    err = np.where(vx & (fx > 0), np.abs(1200 * np.log2(np.maximum(fx, 1) / np.maximum(fy, 1))), 600.0)
    return float(np.mean(np.minimum(err[use], 600.0)))


def t60(x):
    """Decay time from Schroeder backward integration (T20 extrapolated to 60 dB)."""
    edc = np.cumsum((x ** 2)[::-1])[::-1]
    db = 10 * np.log10(edc / (edc[0] + EPS) + 1e-12)
    try:
        t5 = np.argmax(db <= -5) if (db <= -5).any() else None
        t25 = np.argmax(db <= -25) if (db <= -25).any() else None
        if t5 is None or t25 is None or t25 <= t5:
            return len(x) / SR
        return 3.0 * (t25 - t5) / SR
    except ValueError:
        return len(x) / SR


def t60_err(x, y):
    """|log2(T60_candidate / T60_reference)| in octaves."""
    return float(abs(np.log2(max(t60(x), 1e-3) / max(t60(y), 1e-3))))


def centroid_track(x, n_fft=1024, hop=240):
    S = stft_mag(x, n_fft, hop)
    f = np.fft.rfftfreq(n_fft, 1 / SR)
    en = 10 * np.log10(np.sum(S ** 2, axis=1) + EPS)
    return (S @ f) / (S.sum(axis=1) + EPS), en - en.max()


def centroid_err(x, y):
    """Mean |log2 centroid ratio| (octaves) over frames within 50 dB of the reference peak."""
    cx, _ = centroid_track(x)
    cy, ey = centroid_track(y)
    act = ey > -50
    return float(np.mean(np.abs(np.log2(np.maximum(cx, 1) / np.maximum(cy, 1)))[act]))


BAND_EDGES = [30, 60, 120, 240, 480, 960, 1920, 3840, 7680, 11500]


def band_db(x):
    """Long-term octave-band energy in dB relative to the clip's total energy."""
    P = (stft_mag(x, 4096, 1024) ** 2).mean(axis=0)
    f = np.fft.rfftfreq(4096, 1 / SR)
    e = np.array([P[(f >= lo) & (f < hi)].sum() for lo, hi in zip(BAND_EDGES[:-1], BAND_EDGES[1:])])
    return 10 * np.log10(e / (e.sum() + EPS) + 1e-10)


def ltas_err(x, y):
    """Mean |dB| difference of octave-band spectra, over bands audible (> -50 dB) in either clip.

    Coarse timbre check that is deliberately different from the fine STFT used for fitting."""
    bx, by = band_db(x), band_db(y)
    act = np.maximum(bx, by) > -50
    return float(np.mean(np.abs(bx - by)[act])) if act.any() else 0.0


def attack_ms(x):
    ev = envelope_db(x, frame_ms=1.0)
    return float(np.argmax(ev)) * 1.0


def attack_err(x, y):
    return abs(attack_ms(x) - attack_ms(y))


# ------------------------------------------------------------ aggregation
# metric -> (scale at which the per-metric score drops to 1/e, weight)
HELD_OUT = {
    "env": (6.0, 0.20),        # dB
    "f0": (150.0, 0.20),       # cents (dropped when reference is unpitched)
    "t60": (0.6, 0.15),        # octaves
    "centroid": (0.6, 0.15),   # octaves
    "attack": (8.0, 0.10),     # ms
    "ltas": (6.0, 0.20),       # dB, octave-band spectrum
}
FIT = {"mrstft": (1.2, 0.5), "logmel": (8.0, 0.5)}


def all_metrics(cand, ref):
    m = {
        "mrstft": float(mrstft(cand, ref)),
        "logmel": logmel(cand, ref),
        "env": env_err(cand, ref),
        "f0": f0_cents(cand, ref),
        "t60": t60_err(cand, ref),
        "centroid": centroid_err(cand, ref),
        "attack": attack_err(cand, ref),
        "ltas": ltas_err(cand, ref),
    }
    return m


def _score(metrics, table):
    """0-100 = 100 * exp(-sum_i w_i * m_i / s_i), weights renormalised over available metrics.

    Geometric (not arithmetic) so a large miss on ANY metric sinks the score: a noise burst
    that happens to match the envelope must not outrank a real kick."""
    num = den = 0.0
    for k, (scale, w) in table.items():
        v = metrics.get(k)
        if v is None:
            continue
        num += w * v / scale
        den += w
    return 100.0 * float(np.exp(-num / den)) if den else float("nan")


def heldout_score(metrics):
    """0-100 composite over the held-out metrics (see _score). The CI gate uses this."""
    return _score(metrics, HELD_OUT)


def fit_score(metrics):
    return _score(metrics, FIT)
