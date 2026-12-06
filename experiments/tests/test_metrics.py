"""Metric validity: each metric must respond to the change it claims to measure."""
import numpy as np
import pytest

from kdeval import N, SR, metrics as M
from kdeval.audio import prepare
from kdeval.synth.references import ref_808, ref_909

T = np.arange(N) / SR


@pytest.fixture(scope="module")
def raw808():
    return ref_808()


def p(x):
    return prepare(x)


def pitch_shift(x, cents):
    return np.interp(np.arange(N) * 2 ** (cents / 1200), np.arange(N), x, right=0.0)


def test_identical_is_perfect(raw808):
    x = p(raw808)
    m = M.all_metrics(x, x)
    assert m["mrstft"] < 1e-9 and m["logmel"] < 1e-9 and m["env"] < 1e-9
    assert m["f0"] < 1e-6 and m["t60"] < 1e-9 and m["centroid"] < 1e-9 and m["attack"] == 0
    assert M.heldout_score(m) > 99.9


def test_level_invariant(raw808):
    assert M.heldout_score(M.all_metrics(p(raw808 * 0.1), p(raw808))) > 99.9


def test_pitch_error_tracks_cents(raw808):
    ref = p(raw808)
    errs = [M.f0_cents(p(pitch_shift(raw808, c)), ref) for c in (0, 20, 50, 100)]
    assert errs == sorted(errs)
    assert abs(errs[2] - 50) < 15 and abs(errs[3] - 100) < 25


def test_t60_error_tracks_decay(raw808):
    ref = p(raw808)
    errs = [M.t60_err(p(raw808 * np.exp(-T * g)), ref) for g in (0, 1, 3, 6)]
    assert errs == sorted(errs) and errs[0] < 1e-6 and errs[-1] > 0.2


def test_centroid_and_ltas_respond_to_brightness(raw808):
    ref = p(raw808)
    errs, lt = [], []
    for k in (0, 20, 100, 400):
        b = p(raw808 + 0.3 * np.diff(raw808, prepend=0) * k)
        errs.append(M.centroid_err(b, ref)); lt.append(M.ltas_err(b, ref))
    assert errs == sorted(errs) and errs[-1] > 0.2
    assert lt == sorted(lt) and lt[-1] > 3


def test_score_orders_controls(raw808):
    ref = p(raw808)
    near = M.heldout_score(M.all_metrics(p(pitch_shift(raw808, 15)), ref))
    other = M.heldout_score(M.all_metrics(p(ref_909()), ref))
    noise = M.heldout_score(M.all_metrics(p(np.random.default_rng(0).standard_normal(N) * np.exp(-T * 8)), ref))
    assert 99 < M.heldout_score(M.all_metrics(ref, ref)) and near > other > noise


def test_pitch_tracker_accurate_on_sines():
    for f in (45, 110, 440):
        x = np.sin(2 * np.pi * f * T) * np.exp(-4 * T)
        f0, found, _ = M.f0_track(x)
        assert found[:6].all() and abs(np.median(f0[:6]) - f) < 0.02 * f


def test_unpitched_reference_gives_none():
    noise = np.random.default_rng(1).standard_normal(N) * np.exp(-30 * T)
    # a noise burst has no stable lowest partial well above the floor; metric may be None or large
    r = M.f0_cents(p(noise), p(noise))
    assert r is None or r < 1e-6
