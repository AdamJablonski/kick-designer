import numpy as np

from kdeval.synth.experiments import render_osc
from kdeval.synth.fm import FM, render_fm


def params(**kw):
    p = FM.decode(np.full(FM.dim, 0.5))
    p.update(kw)
    return p


def test_zero_index_is_the_osc_kick():
    # with no modulation the FM drum is exactly the oscillator kick (same pitch/amp envelopes)
    p = params(index=0.0, click=0.0)
    o = {k: p[k] for k in ("f_end", "ratio", "tau_ms", "t60", "drive")} | {"click": 0.0, "click_hp": 3000, "click_ms": 5}
    assert np.allclose(render_fm(p), render_osc(o), atol=1e-12)


def test_index_and_feedback_brighten():
    def centroid(x):
        X = np.abs(np.fft.rfft(x))
        return (np.arange(len(X)) * X).sum() / X.sum()
    plain = render_fm(params(index=0.0, fb=0.0, click=0.0))
    fm = render_fm(params(index=6.0, fb=0.0, click=0.0))
    noisy = render_fm(params(index=6.0, fb=1.0, click=0.0))
    assert centroid(plain) < centroid(fm) < centroid(noisy)


def test_finite_and_bounded():
    rng = np.random.default_rng(1)
    for _ in range(5):
        p = FM.decode(rng.uniform(0, 1, FM.dim))
        x = render_fm(p)
        # soft_drive normalises by tanh(drive), so the ceiling is 1 / tanh(drive)
        assert np.all(np.isfinite(x)) and np.max(np.abs(x)) <= 1.0 / np.tanh(p["drive"]) + 1e-9


def test_fm4_without_modulation_is_the_osc_kick():
    from kdeval.synth.fm import FM4, render_fm4
    p = FM4.decode(np.full(FM4.dim, 0.5))
    p.update(algo=3.0, i2=0.0, i3=0.0, i4=0.0, click=0.0)  # one carrier, no modulators
    o = {k: p[k] for k in ("f_end", "ratio", "tau_ms", "t60", "drive")} | {"click": 0.0, "click_hp": 3000, "click_ms": 5}
    assert np.allclose(render_fm4(p, n=4000), render_osc(o)[:4000], atol=1e-12)


def test_fm4_every_algorithm_is_finite_and_distinct():
    from kdeval.synth.fm import FM4, render_fm4
    base = FM4.decode(np.full(FM4.dim, 0.5))
    base.update(click=0.0, i2=4.0, i3=4.0, i4=4.0)
    outs = [render_fm4(base | {"algo": float(a)}, n=3000) for a in range(8)]
    assert all(np.all(np.isfinite(x)) for x in outs)
    for a in range(8):
        for b in range(a + 1, 8):
            assert not np.allclose(outs[a], outs[b]), (a, b)
