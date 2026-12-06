"""Gradient-free fitting (SNES) of an experiment's parameters to a reference clip.

The fit loss uses only the FIT metrics (multi-resolution STFT + log-mel). Held-out metrics are
never optimised, so the reported score is not just the optimiser gaming its own objective.
"""
import numpy as np

from . import SR
from .audio import prepare
from .metrics import (EPS, MR_SIZES, _mel_fb, logmel_db, stft_mag)
from .synth.experiments import EXPERIMENTS

BAD = 1e3


class Target:
    """Reference clip with cached spectra, so a loss evaluation costs one candidate STFT set."""

    def __init__(self, ref):
        self.ref = ref
        self.Y = {n: stft_mag(ref, n, n // 4) for n in MR_SIZES}
        self.floor = {n: 1e-4 * self.Y[n].max() + EPS for n in MR_SIZES}
        self.ref_power = float(np.max((stft_mag(ref, 1024, 240) ** 2) @ _mel_fb(1024).T))
        self.ref_mel = logmel_db(ref, ref_power=self.ref_power)

    def loss(self, x):
        tot = 0.0
        for n in MR_SIZES:
            X, Y = stft_mag(x, n, n // 4), self.Y[n]
            sc = np.linalg.norm(Y - X) / (np.linalg.norm(Y) + EPS)
            lm = np.mean(np.abs(np.log(Y + self.floor[n]) - np.log(X + self.floor[n])))
            tot += sc + lm
        mel = np.mean(np.abs(logmel_db(x, ref_power=self.ref_power) - self.ref_mel))
        return tot / len(MR_SIZES) + mel / 10.0


def render_clip(exp, u):
    spec, render = EXPERIMENTS[exp]
    x = render(spec.decode(u))
    if not np.all(np.isfinite(x)) or np.max(np.abs(x)) < 1e-6:
        return None
    return prepare(x, SR)


def evaluate(exp, target, u):
    x = render_clip(exp, u)
    return BAD if x is None else target.loss(x)


class SNES:
    """Separable natural evolution strategy on the unit cube (ask/tell)."""

    def __init__(self, dim, seed, pop=None, mu=None, sigma=0.3):
        self.rng = np.random.default_rng(seed)
        self.dim = dim
        self.pop = pop or (4 + int(3 * np.log(dim)) + 6)
        self.mu = np.full(dim, 0.5) if mu is None else np.array(mu, float)
        self.sigma = np.full(dim, sigma)
        self.eta_sigma = (3 + np.log(dim)) / (5 * np.sqrt(dim))
        r = np.arange(1, self.pop + 1)
        u = np.maximum(0.0, np.log(self.pop / 2 + 1) - np.log(r))
        self.util = u / u.sum() - 1.0 / self.pop

    def ask(self):
        self.s = self.rng.standard_normal((self.pop, self.dim))
        self.z = np.clip(self.mu + self.sigma * self.s, 0.0, 1.0)
        return self.z

    def tell(self, fitness):
        order = np.argsort(fitness)            # best first
        s = self.s[order]
        self.mu = np.clip(self.mu + self.sigma * (self.util @ s), 0.0, 1.0)
        self.sigma = np.clip(self.sigma * np.exp(0.5 * self.eta_sigma * (self.util @ (s ** 2 - 1))), 1e-3, 0.7)


def snes_fit(exp, target, budget, seed=0, restarts=2):
    """Returns dict(u, loss, history, evals). Restarts split the budget; best-ever kept."""
    dim = EXPERIMENTS[exp][0].dim
    best_u, best_l, hist, used = None, np.inf, [], 0
    per = budget // restarts
    for r in range(restarts):
        opt = SNES(dim, seed * 101 + r, sigma=0.35)
        spent = 0
        while spent + opt.pop <= per:
            Z = opt.ask()
            f = np.array([evaluate(exp, target, z) for z in Z])
            spent += opt.pop
            i = int(np.argmin(f))
            if f[i] < best_l:
                best_l, best_u = float(f[i]), Z[i].copy()
            opt.tell(f)
            hist.append(best_l)
        used += spent
    return {"u": best_u, "loss": best_l, "history": hist, "evals": used}
