"""Synthetic references: deterministic, independent of the experiment synths, licence-free (CC0).

These are NOT recordings. They are stand-ins with known construction so experiments can be
scored automatically on every run:
  808      - pinged resonator with onset bend (different construction from `osc`)
  909      - triangle-shaped oscillator, two-stage pitch envelope, noise click
  tom      - 2D FDTD circular membrane, nonlinear (Kirchhoff) tension -> real pitch glide
  conga    - same FDTD, rim-ward strike, higher pitch, heavier damping
  loose    - same FDTD, very low tension, large displacement, strong pitch glide
"""
import numpy as np
from scipy.signal import butter, sosfilt

from .. import N, SR
from ..audio import prepare
from .common import noise_click, soft_drive, t_axis


def ref_808():
    t = t_axis()
    f = 51.0 * (1 + 0.16 * np.exp(-t / 0.022))
    y = np.sin(2 * np.pi * np.cumsum(f) / SR) * 10 ** (-3 * t / 0.85)
    y = np.tanh(1.8 * y)
    lp = butter(1, 2500 / (SR / 2), "low", output="sos")
    return sosfilt(lp, y)


def ref_909():
    t = t_axis()
    f = 54 * (1 + 3.2 * np.exp(-t / 0.010) + 0.5 * np.exp(-t / 0.07))
    ph = np.cumsum(f) / SR
    tri = 2 * np.abs(2 * (ph - np.floor(ph + 0.5))) - 1
    body = np.sin(np.pi / 2 * tri) * 10 ** (-3 * t / 0.42)
    return soft_drive(body + noise_click(0.35, 6, 3500, seed=99), 2.5)


def fdtd(f01, strike_r, pickup_r, mallet_ms, sigma0, sigma1, kappa, e_ref, R=13, force=2.0e5, return_peak=False):
    """Explicit FDTD of a clamped circular membrane with tension modulation.

    u_tt = c^2 (1 + kappa <u^2>/e_ref) lap(u)  (kappa = tension rise at peak amplitude) - 2 s0 u_t + 2 s1 lap(u_t) + F.  Crude (R=13 nodes), so
    modal dispersion is large; it is an independent plausible-physics source, not ground truth.
    """
    h = 1.0
    c = 2 * np.pi * R * f01 / 2.4048
    k = 1.0 / SR
    lam2 = (c * k / h) ** 2
    assert lam2 <= 0.5, f"CFL violated ({lam2:.3f})"
    yy, xx = np.mgrid[-R - 1:R + 2, -R - 1:R + 2]
    mask = (xx ** 2 + yy ** 2 <= R ** 2).astype(float)
    sx, sy = int(round(R + 1 + strike_r * R)), R + 1
    px, py = int(round(R + 1 + pickup_r * R)), R + 1 - 3
    g = np.exp(-(((xx - (sx - R - 1)) ** 2 + (yy - (sy - R - 1)) ** 2) / (2 * 1.3 ** 2)))
    L = max(2, int(mallet_ms * 1e-3 * SR))
    pulse = 0.5 * (1 - np.cos(2 * np.pi * np.arange(L) / L))
    u = np.zeros_like(mask); u1 = np.zeros_like(mask)
    out = np.empty(N)
    n_nodes = mask.sum()
    e_peak = 0.0
    for n in range(N):
        lap = np.zeros_like(u); lap1 = np.zeros_like(u)
        lap[1:-1, 1:-1] = u[2:, 1:-1] + u[:-2, 1:-1] + u[1:-1, 2:] + u[1:-1, :-2] - 4 * u[1:-1, 1:-1]
        lap1[1:-1, 1:-1] = u1[2:, 1:-1] + u1[:-2, 1:-1] + u1[1:-1, 2:] + u1[1:-1, :-2] - 4 * u1[1:-1, 1:-1]
        e = float((u * u).sum() / n_nodes)
        e_peak = max(e_peak, e)
        tens = 1.0 + kappa * e / e_ref
        un = 2 * u - (1 - sigma0 * k) * u1 + lam2 * tens * lap + (2 * sigma1 * k / h ** 2) * (lap - lap1)
        if n < L:
            un += k * k * force * pulse[n] * g
        un = un * mask / (1 + sigma0 * k)
        out[n] = (un[py, px] - u[py, px]) * SR
        u1, u = u, un
    return (out, e_peak) if return_peak else out


def ref_tom():
    return fdtd(f01=118, strike_r=0.35, pickup_r=0.65, mallet_ms=2.0, sigma0=5.0, sigma1=0.004, kappa=0.35, e_ref=1.0e-4)


def ref_conga():
    return fdtd(f01=270, strike_r=0.8, pickup_r=0.4, mallet_ms=1.0, sigma0=14.0, sigma1=0.003, kappa=0.15, e_ref=1.8e-6)


def ref_loose():
    """Loose skin: low tension (f01 62 Hz), large displacement, strong tension modulation."""
    return fdtd(f01=62, strike_r=0.3, pickup_r=0.6, mallet_ms=4.0, sigma0=3.0, sigma1=0.002, kappa=1.2, e_ref=1.5e-3)


SYNTHETIC = {"808": ref_808, "909": ref_909, "tom": ref_tom, "conga": ref_conga, "loose": ref_loose}


def make(name):
    return prepare(SYNTHETIC[name](), SR)
