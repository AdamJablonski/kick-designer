"""Loading and normalising audio so every clip is compared on equal terms."""
from math import gcd

import numpy as np
from scipy.signal import resample_poly

from . import N, SR


def to_mono(x):
    x = np.asarray(x, dtype=np.float64)
    return x.mean(axis=1) if x.ndim == 2 else x


def resample(x, sr_in, sr_out=SR):
    if sr_in == sr_out:
        return x
    g = gcd(int(sr_in), int(sr_out))
    return resample_poly(x, int(sr_out) // g, int(sr_in) // g)


def trim_to_onset(x, thresh_db=-40.0, pre_ms=1.0, sr=SR):
    """Drop leading silence: start 1 ms before the first sample above -40 dB of the peak."""
    peak = np.max(np.abs(x))
    if peak <= 0:
        return x
    idx = np.argmax(np.abs(x) >= peak * 10 ** (thresh_db / 20))
    return x[max(0, idx - int(pre_ms * 1e-3 * sr)):]


def prepare(x, sr_in=SR):
    """mono -> 24 kHz -> onset-aligned -> N samples -> 20 ms fade-out -> peak 0.9.

    Level is deliberately normalised away: loudness calibration is a separate concern.
    """
    x = resample(to_mono(x), sr_in)
    x = np.nan_to_num(x)
    x = trim_to_onset(x)
    x = np.pad(x, (0, max(0, N - len(x))))[:N].copy()
    nf = int(0.02 * SR)
    x[-nf:] *= np.hanning(2 * nf)[nf:]
    peak = np.max(np.abs(x))
    return x * (0.9 / peak) if peak > 0 else x


def load_file(path):
    import soundfile as sf
    x, sr = sf.read(path, always_2d=False)
    return prepare(x, sr)


def write_wav(path, x):
    import soundfile as sf
    sf.write(path, np.clip(x, -1, 1), SR, subtype="PCM_16")
