import numpy as np

from kdeval import N, SR
from kdeval.adversary import audit, auc
from kdeval.audio import prepare
from kdeval.fit import Target, snes_fit, render_clip
from kdeval.synth.experiments import EXPERIMENTS
from kdeval.synth.references import ref_808

RAW = ref_808()
REF = prepare(RAW)
T = np.arange(N) / SR


def test_every_experiment_renders_finite_clips():
    for name, (spec, render) in EXPERIMENTS.items():
        for u in (np.full(spec.dim, 0.5), np.zeros(spec.dim), np.ones(spec.dim)):
            x = render(spec.decode(u))
            assert x.shape == (N,) and np.isfinite(x).all(), name


def test_fit_improves_loss():
    t = Target(REF)
    spec = EXPERIMENTS["osc"][0]
    start = t.loss(render_clip("osc", np.full(spec.dim, 0.5)))
    r = snes_fit("osc", t, budget=300, seed=0)
    assert r["loss"] < 0.6 * start


def test_fit_is_deterministic():
    t = Target(REF)
    a = snes_fit("osc", t, budget=120, seed=3)
    b = snes_fit("osc", t, budget=120, seed=3)
    assert a["loss"] == b["loss"] and (a["u"] == b["u"]).all()


def test_auc_basics():
    assert auc([3, 4], [1, 2]) == 1.0 and auc([1, 2], [3, 4]) == 0.0 and auc([1], [1]) == 0.5


def test_critic_calibration():
    """Identical ~ chance; clear differences ~ 1; mild difference in between."""
    same = audit(REF, prepare(RAW), seed=1)["auc"]
    slight = audit(REF, prepare(np.interp(np.arange(N) * 2 ** (10 / 1200), np.arange(N), RAW, right=0.0)), seed=1)["auc"]
    noise = audit(REF, prepare(np.random.default_rng(0).standard_normal(N) * np.exp(-8 * T)), seed=1)["auc"]
    assert same < 0.65 and noise > 0.95 and same <= slight <= noise
