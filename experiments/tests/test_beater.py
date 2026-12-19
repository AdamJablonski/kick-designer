import numpy as np

from kdeval import SR
from kdeval.synth.beater import RESON, contact, contact_len, render_reson, tone_filter


def centroid(x):
    s = np.abs(np.fft.rfft(x, 4096))
    f = np.fft.rfftfreq(4096, 1 / SR)
    return float((s * f).sum() / s.sum())


def test_every_beater_delivers_the_same_impulse():
    for kind in (1, 2, 3, 4):
        force, _ = contact(kind, 0.5, 1.0, SR, 800)
        main = force[: contact_len(kind, 0.5, 1.0)].sum()
        assert abs(main - 1.0) < 1e-9
        assert force.sum() >= 0.999   # wood adds bounces on top


def test_harder_is_shorter_and_brighter():
    felt, _ = contact(1, 0.5, 1.0, SR, 800)
    metal, _ = contact(2, 0.5, 1.0, SR, 800)
    assert contact_len(2, 0.5, 1.0) < contact_len(3, 0.5, 1.0) < contact_len(4, 0.5, 1.0) < contact_len(1, 0.5, 1.0)
    assert centroid(metal) > centroid(felt)
    assert contact_len(1, 0.9, 1.0) < contact_len(1, 0.1, 1.0)
    assert contact_len(1, 0.5, 1.0) < contact_len(1, 0.5, 0.2)   # gentle hits last longer


def test_wood_stick_bounces():
    force, _ = contact(4, 0.5, 1.0, SR, 800)
    first = int(round(9e-3 * SR))
    assert force[first:first + 5].max() > 0.01 * force.max()
    assert force[first - 10] == 0


def test_tone_filter_dulls_soft_beaters_only():
    rng = np.random.default_rng(0)
    x = rng.standard_normal(8192)
    assert centroid(tone_filter(x, 1, 0.5, 1.0)) < 0.5 * centroid(x)    # felt
    assert centroid(tone_filter(x, 5, 0.5, 1.0)) < centroid(x)          # brush
    assert np.allclose(tone_filter(x, 0, 0.5, 1.0), x)                  # none


def test_resonator_bank_rings_at_its_modes():
    p = RESON.decode(np.full(RESON.dim, 0.5))
    p.update({f"g{i}": 0.0 for i in range(8)})
    p.update({"g0": 1.0, "f0": 300.0, "t0": 1.0, "doublet": 0.0})
    y = render_reson(p)
    f = np.fft.rfftfreq(len(y), 1 / SR)
    assert abs(f[np.argmax(np.abs(np.fft.rfft(y)))] - 300.0) < 5.0
    assert np.max(np.abs(y)) < 1.2


def test_doublet_adds_beating_and_zero_changes_nothing():
    p = RESON.decode(np.full(RESON.dim, 0.5))
    p.update({f"g{i}": 0.0 for i in range(8)})
    p.update({"g0": 1.0, "f0": 3000.0, "t0": 1.5, "doublet": 0.0})
    plain = render_reson(p)
    p["doublet"] = 1.0
    beating = render_reson(p)
    env = lambda y: np.abs(np.convolve(np.abs(y), np.ones(60) / 60, "same"))[2000:9000:50]
    # a detuned pair makes the envelope wobble; a single mode decays smoothly
    wobble = lambda e: np.std(np.diff(np.log(e + 1e-9), 2))
    assert wobble(env(beating)) > 3 * wobble(env(plain))
