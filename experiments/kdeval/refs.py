"""Reference manifest: only CC0 / public-domain, hash-pinned, human-verified audio is fetched."""
import hashlib
import os
import urllib.request
from pathlib import Path

import yaml

MANIFEST = Path(__file__).resolve().parent.parent / "references" / "MANIFEST.yaml"
ALLOWED = {"CC0-1.0", "PDM-1.0"}
MAX_BYTES = 20_000_000
UA = "kick-designer-eval/0.1 (open-source research; +https://github.com/AdamJablonski/kick-designer)"


def load(path=MANIFEST):
    return yaml.safe_load(Path(path).read_text())


def problems(entry):
    """Policy violations for one manifest entry (empty list = ok for its declared status)."""
    out = []
    if entry.get("status") == "missing":
        return out
    if entry.get("license") not in ALLOWED:
        out.append(f"licence {entry.get('license')!r} not in {sorted(ALLOWED)}")
    if not str(entry.get("source_page", "")).startswith("https://"):
        out.append("source_page must be an https URL")
    if entry.get("status") == "verified":
        if not str(entry.get("url", "")).startswith("https://"):
            out.append("verified entries need an https url")
        if len(str(entry.get("sha256") or "")) != 64:
            out.append("verified entries need a 64-hex sha256")
        if not entry.get("verified_by") or not entry.get("verified_on"):
            out.append("verified entries need verified_by and verified_on")
    return out


def verified(manifest=None):
    m = manifest or load()
    return [e for e in m["references"] if e.get("status") == "verified"]


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 16), b""):
            h.update(chunk)
    return h.hexdigest()


def fetch(entry, cache_dir):
    """Download once into the cache, enforce size cap, verify sha256. Returns the file path."""
    bad = problems(entry)
    if bad:
        raise ValueError(f"{entry['id']}: " + "; ".join(bad))
    dest = Path(cache_dir) / f"{entry['id']}{Path(entry['url']).suffix or '.bin'}"
    if dest.exists() and sha256_file(dest) == entry["sha256"]:
        return dest
    dest.parent.mkdir(parents=True, exist_ok=True)
    req = urllib.request.Request(entry["url"], headers={"User-Agent": UA})
    with urllib.request.urlopen(req, timeout=60) as r, open(dest, "wb") as f:
        total = 0
        while chunk := r.read(1 << 16):
            total += len(chunk)
            if total > MAX_BYTES:
                f.close(); os.unlink(dest)
                raise ValueError(f"{entry['id']}: larger than {MAX_BYTES} bytes")
            f.write(chunk)
    if sha256_file(dest) != entry["sha256"]:
        os.unlink(dest)
        raise ValueError(f"{entry['id']}: sha256 mismatch")
    return dest
