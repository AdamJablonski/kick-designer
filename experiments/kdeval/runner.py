"""Run experiments against references, write JSON + WAV + a markdown summary."""
import json
import time
from pathlib import Path

import numpy as np

from . import SR
from .adversary import adv_fit, audit
from .audio import load_file, write_wav
from .fit import Target, render_clip, snes_fit
from .metrics import all_metrics, fit_score, heldout_score
from .synth import references as syn
from .synth.experiments import EXPERIMENTS

BUDGETS = {"tiny": 120, "small": 500, "full": 3000}


def get_reference(name, cache_dir):
    if name in syn.SYNTHETIC:
        return syn.make(name)
    from . import refs
    entry = next(e for e in refs.verified() if e["id"] == name)
    return load_file(refs.fetch(entry, cache_dir))


def run_one(exp, ref_name, ref, budget, seed, out_dir, adversarial=True):
    target = Target(ref)
    t0 = time.time()
    plain = snes_fit(exp, target, budget, seed)
    res = {"experiment": exp, "reference": ref_name, "budget": budget, "seed": seed, "variants": {}}
    variants = {"plain": plain["u"]}
    if adversarial:
        variants["adversarial"] = adv_fit(exp, target, budget, seed, warm={"u": snes_fit(exp, target, budget // 2, seed)["u"]})["u"]
    spec = EXPERIMENTS[exp][0]
    for name, u in variants.items():
        x = render_clip(exp, u)
        m = all_metrics(x, ref)
        a = audit(ref, x, seed=seed)
        res["variants"][name] = {
            "metrics": m, "heldout_score": heldout_score(m), "fit_score": fit_score(m),
            "audit": a, "params": {k: float(v) for k, v in spec.decode(u).items()}}
        write_wav(out_dir / f"{exp}__{ref_name}__{name}.wav", x)
    write_wav(out_dir / f"ref__{ref_name}.wav", ref)
    res["seconds"] = round(time.time() - t0, 1)
    res["fit_history"] = [round(h, 4) for h in plain["history"][::max(1, len(plain["history"]) // 40)]]
    return res


def run(exps, refs, budget, seed, out, cache_dir, adversarial=True):
    out = Path(out); out.mkdir(parents=True, exist_ok=True)
    results = []
    for rn in refs:
        ref = get_reference(rn, cache_dir)
        for e in exps:
            r = run_one(e, rn, ref, BUDGETS.get(budget, budget), seed, out, adversarial)
            (out / f"{e}__{rn}.json").write_text(json.dumps(r, indent=1))
            results.append(r)
            v = r["variants"]["plain"]
            print(f"{e:11s} {rn:6s} heldout={v['heldout_score']:5.1f} AUC={v['audit']['auc']:.2f} {r['seconds']}s", flush=True)
    return results


def summary_md(results):
    L = ["| experiment | reference | variant | held-out | fit | AUC (95% CI) | mrstft | logmel dB | env dB | pitch ct | T60 oct | centroid oct | attack ms |",
         "|---|---|---|--:|--:|---|--:|--:|--:|--:|--:|--:|--:|"]
    L[1] = "|" + "---|" * 3 + "--:|--:|---|" + "--:|" * 7
    for r in results:
        for vn, v in r["variants"].items():
            m, a = v["metrics"], v["audit"]
            f0 = "n/a" if m["f0"] is None else f"{m['f0']:.0f}"
            L.append(f"| {r['experiment']} | {r['reference']} | {vn} | {v['heldout_score']:.1f} | {v['fit_score']:.1f} | "
                     f"{a['auc']:.2f} ({a['ci95'][0]:.2f}-{a['ci95'][1]:.2f}) | {m['mrstft']:.2f} | {m['logmel']:.1f} | "
                     f"{m['env']:.1f} | {f0} | {m['t60']:.2f} | {m['centroid']:.2f} | {m['attack']:.0f} |")
    return "\n".join(L)
