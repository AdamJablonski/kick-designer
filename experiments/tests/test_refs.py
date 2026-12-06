import hashlib

import pytest

from kdeval import refs
from kdeval.synth.references import SYNTHETIC, make


def test_manifest_obeys_policy():
    m = refs.load()
    assert all(not refs.problems(e) for e in m["references"])
    # nothing is downloaded unless a maintainer has verified it
    assert all(e["status"] in ("candidate", "verified", "missing") for e in m["references"])


@pytest.mark.parametrize("lic", ["CC-BY-4.0", "CC-BY-NC-4.0", "proprietary", None])
def test_non_cc0_licence_rejected(lic):
    e = {"id": "x", "license": lic, "source_page": "https://e.org/", "status": "candidate"}
    assert refs.problems(e)


def test_verified_needs_hash_and_signoff():
    e = {"id": "x", "license": "CC0-1.0", "source_page": "https://e.org/", "status": "verified",
         "url": "https://e.org/a.wav", "sha256": None}
    assert len(refs.problems(e)) >= 2


def test_fetch_refuses_unverified(tmp_path):
    e = {"id": "x", "license": "CC-BY-4.0", "source_page": "https://e.org/", "status": "verified",
         "url": "https://e.org/a.wav", "sha256": "0" * 64, "verified_by": "a", "verified_on": "b"}
    with pytest.raises(ValueError):
        refs.fetch(e, tmp_path)


def test_fetch_uses_cache_without_network(tmp_path):
    data = b"RIFFxxxx"
    f = tmp_path / "x.wav"; f.write_bytes(data)
    e = {"id": "x", "license": "CC0-1.0", "source_page": "https://e.org/", "status": "verified",
         "url": "https://e.org/a.wav", "sha256": hashlib.sha256(data).hexdigest(),
         "verified_by": "a", "verified_on": "b"}
    assert refs.fetch(e, tmp_path) == f


def test_synthetic_references_deterministic_and_distinct():
    a = {n: make(n) for n in SYNTHETIC}
    assert all((make(n) == a[n]).all() for n in SYNTHETIC)
    names = list(a)
    for i in range(len(names)):
        for j in range(i + 1, len(names)):
            assert abs(a[names[i]] - a[names[j]]).max() > 0.1
