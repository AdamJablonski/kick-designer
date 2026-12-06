"""Adversarial evaluation ("GAN-style") of re-creation quality, CPU-only and tiny.

audit()      Trains a small discriminator (numpy MLP on log-mel features) to tell the reference
             from the candidate, each under the same random augmentations. Held-out ROC-AUC
             near 0.5 means indistinguishable to this critic; near 1.0 means it spots the fake.
             This is an *independent* check: the critic never influenced the generator.

adv_fit()    Generator = parameter distribution of a synthesis method (SNES). Discriminator is
             retrained each round against the generator's current samples. The generator
             minimises fit-loss + lam * (-log D(real)). Final audit uses a FRESH critic.

Not a replacement for human judgement; a cheap, deterministic, automatable proxy.
"""
import numpy as np
from scipy.signal import lfilter

from . import N, SR
from .fit import SNES, Target, evaluate, render_clip, BAD
from .metrics import logmel_db
from .synth.experiments import EXPERIMENTS


def augment(x, rng):
    """Natural hit-to-hit variation: the critic may only use differences larger than this.

    pitch +-25 cents (sd), decay +-1 dB/s-equivalent, tilt +-0.35, 0-3 ms timing, -40..-60 dB noise."""
    t = np.arange(N) / SR
    r = 2 ** (rng.normal(0, 25) / 1200)
    x = np.interp(np.arange(N) * r, np.arange(N), x, right=0.0)
    x = x * np.exp(-t * rng.uniform(-1.0, 1.0))
    sh = int(rng.integers(0, int(0.003 * SR)))
    x = np.concatenate([np.zeros(sh), x])[:N]
    x = x + rng.standard_normal(N) * 0.9 * 10 ** (-rng.uniform(40, 60) / 20)
    x = lfilter([1.0, rng.uniform(-0.35, 0.35)], [1.0], x)
    return x * (0.9 / (np.max(np.abs(x)) + 1e-12))


def features(x):
    return ((logmel_db(x, n_fft=1024, hop=480) + 80.0) / 80.0).ravel()


class MLP:
    def __init__(self, d, h=32, seed=0):
        r = np.random.default_rng(seed)
        self.W1 = r.normal(0, 1 / np.sqrt(d), (d, h)); self.b1 = np.zeros(h)
        self.W2 = r.normal(0, 1 / np.sqrt(h), (h, 1)); self.b2 = np.zeros(1)
        self.m = [np.zeros_like(p) for p in self.params()]
        self.v = [np.zeros_like(p) for p in self.params()]
        self.t = 0
        self.mu = 0.0; self.sd = 1.0

    def params(self):
        return [self.W1, self.b1, self.W2, self.b2]

    def logit(self, X):
        return (np.tanh(((X - self.mu) / self.sd) @ self.W1 + self.b1) @ self.W2 + self.b2).ravel()

    def fit(self, X, y, epochs=120, lr=3e-3, l2=1e-3, standardise=True):
        if standardise:
            self.mu, self.sd = X.mean(0), X.std(0) + 1e-3
        Xs = (X - self.mu) / self.sd
        for _ in range(epochs):
            H = np.tanh(Xs @ self.W1 + self.b1)
            p = 1 / (1 + np.exp(-(H @ self.W2 + self.b2).ravel()))
            g = ((p - y) / len(y))[:, None]
            gW2 = H.T @ g + l2 * self.W2; gb2 = g.sum(0)
            gH = (g @ self.W2.T) * (1 - H ** 2)
            gW1 = Xs.T @ gH + l2 * self.W1; gb1 = gH.sum(0)
            self.t += 1
            for i, (p_, g_) in enumerate(zip(self.params(), [gW1, gb1, gW2, gb2])):
                self.m[i] = 0.9 * self.m[i] + 0.1 * g_
                self.v[i] = 0.999 * self.v[i] + 0.001 * g_ ** 2
                p_ -= lr * (self.m[i] / (1 - 0.9 ** self.t)) / (np.sqrt(self.v[i] / (1 - 0.999 ** self.t)) + 1e-8)
        return self


def auc(pos, neg):
    """ROC-AUC = P(score_pos > score_neg) (Mann-Whitney), ties count half."""
    pos, neg = np.asarray(pos), np.asarray(neg)
    gt = (pos[:, None] > neg[None, :]).mean()
    eq = (pos[:, None] == neg[None, :]).mean()
    return float(gt + 0.5 * eq)


def audit(ref, cand, seed=0, n=100, boot=200):
    """Held-out AUC of a freshly trained critic: reference (label 1) vs candidate (label 0)."""
    rng = np.random.default_rng(seed)
    R = np.array([features(augment(ref, rng)) for _ in range(n)])
    C = np.array([features(augment(cand, rng)) for _ in range(n)])
    k = int(n * 0.7)
    Xtr = np.vstack([R[:k], C[:k]]); ytr = np.r_[np.ones(k), np.zeros(k)]
    D = MLP(Xtr.shape[1], seed=seed).fit(Xtr, ytr)
    sp, sn = D.logit(R[k:]), D.logit(C[k:])
    a = auc(sp, sn)
    bs = [auc(rng.choice(sp, len(sp)), rng.choice(sn, len(sn))) for _ in range(boot)]
    return {"auc": a, "ci95": [float(np.percentile(bs, 2.5)), float(np.percentile(bs, 97.5))],
            "indistinguishability": float(1 - 2 * max(0.0, a - 0.5))}


def adv_fit(exp, target, budget, seed=0, rounds=4, lam=0.3, warm=None):
    """Half the budget warm-starts with plain SNES (given via `warm`), half is adversarial."""
    dim = EXPERIMENTS[exp][0].dim
    rng = np.random.default_rng(seed + 7)
    opt = SNES(dim, seed + 13, mu=warm["u"], sigma=0.08)
    ref_f = np.array([features(augment(target.ref, rng)) for _ in range(48)])
    D = MLP(ref_f.shape[1], seed=seed)
    per_round = max(opt.pop, (budget // 2) // rounds)
    for _ in range(rounds):
        Z = opt.ask()
        clips = [render_clip(exp, z) for z in Z]
        neg = np.array([features(augment(c, rng)) for c in clips if c is not None])
        if len(neg) >= 4:
            X = np.vstack([ref_f, neg]); y = np.r_[np.ones(len(ref_f)), np.zeros(len(neg))]
            D.fit(X, y, epochs=60, standardise=True)
        spent = 0
        while spent + opt.pop <= per_round:
            Z = opt.ask()
            fit = np.empty(opt.pop)
            for i, z in enumerate(Z):
                x = render_clip(exp, z)
                if x is None:
                    fit[i] = BAD; continue
                logit = D.logit(features(augment(x, rng))[None])[0]
                fit[i] = target.loss(x) + lam * np.log1p(np.exp(-logit))   # -log D(real)
            opt.tell(fit); spent += opt.pop
    return {"u": opt.mu.copy()}
