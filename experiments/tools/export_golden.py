"""Export parameter specs and golden renders so the Rust ports can be checked against Python.

Usage (from experiments/):  python tools/export_golden.py ../spec/golden.json
Golden cases use click = 0 (noise streams differ between numpy and Rust by design).
"""
import json
import sys

import numpy as np

from kdeval import N, SR
from kdeval.synth.beater import KINDS, RESON, contact, render_reson, tone_filter
from kdeval.synth.experiments import EXPERIMENTS
from kdeval.synth.fm import FM, FM4, render_fm, render_fm4
from kdeval.synth.metal import METAL, render_metal
from kdeval.synth.hat import HAT, render_hat
from kdeval.synth.rattle import RATTLE, render_rattle
from kdeval.synth.tine import TINE, render_tine
from kdeval.synth.organ import ORGAN, render_organ

# also off in golden cases: the velocity response (the engine triggers at full velocity)
# (the organ's rotary speaker and preamp are the engine's, not the source's)
NO_CLICK = {"click": 0.0, "vel_sens": 0.0, "rotary": 0.0, "preamp": 0.0}
# parameters that scale with pitch when a note is transposed (single source for the lab and kd-host)
PITCH = {"osc": ["f_end"], "duffing": ["f0"], "dispersion": ["tail_f"], "cycle": ["f_start", "f_end"],
         "modal": ["f0"], "reson": ["f0"], "fm": ["f_end"], "fm4": ["f_end"], "metal": ["f_end"], "hat": ["f_lo"], "rattle": ["f_lo"], "tine": ["f0"], "organ": ["f0"]}


def case(spec, render, u):
    p = spec.decode(np.array(u))
    p.update({k: 0.0 for k in NO_CLICK if k in p})
    x = render(p)
    return {"params": [float(p[n]) for n, *_ in spec.items],
            "head": [round(float(v), 9) for v in x[:256]],
            "tail": [round(float(v), 9) for v in x[256::8]],
            "peak": float(np.max(np.abs(x)))}


def beater_cases():
    cases = []
    imp = np.zeros(256)
    imp[0] = 1.0
    for kind in (1, 2, 3, 4):
        for h, v in ((0.5, 1.0), (0.2, 0.6), (0.9, 0.3)):
            force, layer = contact(kind, h, v, SR, 800)
            tone = tone_filter(imp, kind, h, v, 0.8, SR)
            cases.append({"kind": kind, "name": KINDS[kind], "hardness": h, "velocity": v, "sr": SR,
                          "force": [round(float(x), 10) for x in force],
                          "layer": [round(float(x), 10) for x in layer],
                          "tone_mix": 0.8, "tone": [round(float(x), 10) for x in tone]})
    return cases


def main(out):
    rng = np.random.default_rng(2024)
    doc = {"sr": SR, "n": N, "methods": {}}
    # the resonator bank and FM are methods here but not a kdeval fitting target (it needs an excitation)
    for name, (spec, render) in {**EXPERIMENTS, "reson": (RESON, render_reson), "fm": (FM, render_fm), "fm4": (FM4, render_fm4), "metal": (METAL, render_metal), "hat": (HAT, render_hat), "rattle": (RATTLE, render_rattle), "tine": (TINE, render_tine), "organ": (ORGAN, render_organ)}.items():
        cases = [case(spec, render, np.full(spec.dim, 0.5))]
        for _ in range(3):
            cases.append(case(spec, render, rng.uniform(0.05, 0.95, spec.dim)))
        if name == "fm4":  # one case per algorithm (slot 4 is `algo`)
            for a in range(8):
                u = rng.uniform(0.05, 0.95, spec.dim)
                u[4] = a / 7
                cases.append(case(spec, render, u))
        doc["methods"][name] = {
            "spec": [{"name": n, "lo": lo, "hi": hi, "scale": k} | ({"pitch": True} if n in PITCH.get(name, []) else {})
                     for n, lo, hi, k in spec.items],
            "cases": cases}
    doc["beater"] = beater_cases()
    with open(out, "w") as f:
        json.dump(doc, f, separators=(",", ":"))
    spec_only = {"sr": SR, "methods": {k: v["spec"] for k, v in doc["methods"].items()}}
    spec_path = out.replace("golden.json", "methods.json")
    # sources written in Rust only (shaker, cymbal, pot) keep their place after the Python ones
    with open(spec_path) as f:
        for k, v in json.load(f)["methods"].items():
            spec_only["methods"].setdefault(k, v)
    with open(spec_path, "w") as f:
        json.dump(spec_only, f, indent=1)
    print("wrote", out, {k: len(v["spec"]) for k, v in doc["methods"].items()})


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else "../spec/golden.json")
