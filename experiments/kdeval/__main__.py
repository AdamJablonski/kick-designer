import argparse
import json
import sys
from pathlib import Path

from . import refs as R
from .runner import BUDGETS, run, summary_md
from .synth.experiments import EXPERIMENTS
from .synth.references import SYNTHETIC


def load_results(d):
    return [json.loads(p.read_text()) for p in sorted(Path(d).glob("*__*.json"))]


def gate(results_dir, baselines_path, tol):
    """Fail if any held-out score fell more than `tol` points below its baseline."""
    base = json.loads(Path(baselines_path).read_text()) if Path(baselines_path).exists() else {}
    bad, notes = [], []
    for r in load_results(results_dir):
        for vn, v in r["variants"].items():
            key = f"{r['experiment']}/{r['reference']}/{vn}"
            s = v["heldout_score"]
            if s != s or any(x is not None and x != x for x in v["metrics"].values()):
                bad.append(f"{key}: NaN metric")
            elif key not in base:
                notes.append(f"{key}: no baseline (score {s:.1f})")
            elif s < base[key] - tol:
                bad.append(f"{key}: {s:.1f} < baseline {base[key]:.1f} - {tol}")
            elif s > base[key] + tol:
                notes.append(f"{key}: improved to {s:.1f} (baseline {base[key]:.1f}); consider updating")
    print("\n".join(["GATE NOTES:"] + notes) if notes else "no notes")
    if bad:
        print("\nGATE FAILURES:\n" + "\n".join(bad)); return 1
    print("gate passed"); return 0


def main(argv=None):
    ap = argparse.ArgumentParser(prog="kdeval")
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--exp", default=",".join(EXPERIMENTS))
    r.add_argument("--refs", default=",".join(SYNTHETIC))
    r.add_argument("--budget", default="small", help=f"{list(BUDGETS)} or an integer")
    r.add_argument("--seed", type=int, default=0)
    r.add_argument("--out", default="results")
    r.add_argument("--cache", default=".refcache")
    r.add_argument("--no-adversarial", action="store_true")
    s = sub.add_parser("summary"); s.add_argument("--results", default="results")
    g = sub.add_parser("gate")
    g.add_argument("--results", default="results"); g.add_argument("--baselines", default="baselines.json")
    g.add_argument("--tolerance", type=float, default=8.0)
    b = sub.add_parser("baseline")
    b.add_argument("--results", default="results"); b.add_argument("--out", default="baselines.json")
    b.add_argument("--margin", type=float, default=2.0)
    rf = sub.add_parser("refs"); rf.add_argument("action", choices=["list", "check", "lock"])
    rf.add_argument("--id"); rf.add_argument("--url")
    a = ap.parse_args(argv)

    if a.cmd == "run":
        bud = BUDGETS.get(a.budget) or int(a.budget)
        res = run(a.exp.split(","), a.refs.split(","), bud, a.seed, a.out, a.cache, not a.no_adversarial)
        Path(a.out, "summary.md").write_text(summary_md(res))
    elif a.cmd == "summary":
        print(summary_md(load_results(a.results)))
    elif a.cmd == "gate":
        return gate(a.results, a.baselines, a.tolerance)
    elif a.cmd == "baseline":
        base = {f"{x['experiment']}/{x['reference']}/{vn}": round(v["heldout_score"] - a.margin, 1)
                for x in load_results(a.results) for vn, v in x["variants"].items()}
        Path(a.out).write_text(json.dumps(base, indent=1, sort_keys=True)); print(f"wrote {len(base)} baselines")
    elif a.cmd == "refs":
        m = R.load()
        if a.action == "list":
            for e in m["references"]:
                print(f"{e['id']:20s} {e['status']:10s} {e['license']:8s} {e['instrument']}")
        elif a.action == "check":
            fails = 0
            for e in m["references"]:
                p = R.problems(e)
                if p:
                    fails += 1; print(f"FAIL {e['id']}: " + "; ".join(p))
            print("manifest ok" if not fails else f"{fails} entries violate policy")
            return 1 if fails else 0
        else:
            e = next(x for x in m["references"] if x["id"] == a.id)
            import tempfile, os
            e = dict(e, url=a.url, sha256="0" * 64, status="verified", verified_by="x", verified_on="x")
            from urllib.request import Request, urlopen
            import hashlib
            h = hashlib.sha256(); n = 0
            with urlopen(Request(a.url, headers={"User-Agent": R.UA}), timeout=60) as resp:
                while c := resp.read(1 << 16):
                    n += len(c); h.update(c)
                    if n > R.MAX_BYTES: raise SystemExit("file too large")
            print(f"url: {a.url}\nsha256: {h.hexdigest()}\nbytes: {n}\n"
                  "Review the licence on the source page, then set status: verified, verified_by, verified_on by hand.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
