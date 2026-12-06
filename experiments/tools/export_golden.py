"""Export parameter specs and golden renders so the Rust ports can be checked against Python.

Usage (from experiments/):  python tools/export_golden.py ../spec/golden.json
Golden cases use click = 0 (noise streams differ between numpy and Rust by design).
"""
import json
import sys

import numpy as np

from kdeval import N, SR
from kdeval.synth.experiments import EXPERIMENTS

NO_CLICK = {"click": 0.0}


def case(spec, render, u):
    p = spec.decode(np.array(u))
    p.update({k: 0.0 for k in NO_CLICK if k in p})
    x = render(p)
    return {"params": [float(p[n]) for n, *_ in spec.items],
            "head": [round(float(v), 9) for v in x[:256]],
            "tail": [round(float(v), 9) for v in x[256::8]],
            "peak": float(np.max(np.abs(x)))}


def main(out):
    rng = np.random.default_rng(2024)
    doc = {"sr": SR, "n": N, "methods": {}}
    for name, (spec, render) in EXPERIMENTS.items():
        cases = [case(spec, render, np.full(spec.dim, 0.5))]
        for _ in range(3):
            cases.append(case(spec, render, rng.uniform(0.05, 0.95, spec.dim)))
        doc["methods"][name] = {
            "spec": [{"name": n, "lo": lo, "hi": hi, "scale": k} for n, lo, hi, k in spec.items],
            "cases": cases}
    with open(out, "w") as f:
        json.dump(doc, f, separators=(",", ":"))
    spec_only = {"sr": SR, "methods": {k: v["spec"] for k, v in doc["methods"].items()}}
    with open(out.replace("golden.json", "methods.json"), "w") as f:
        json.dump(spec_only, f, indent=1)
    print("wrote", out, {k: len(v["spec"]) for k, v in doc["methods"].items()})


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else "../spec/golden.json")
