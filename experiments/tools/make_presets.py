"""Generate web/public/presets.json: lab presets as experiment starting points.
Run from repo root: python3 experiments/tools/make_presets.py"""
import json, math, pathlib

root = pathlib.Path(__file__).resolve().parents[2]
SPEC = json.loads((root / "spec/methods.json").read_text())["methods"]

def default(m):
    return {p["name"]: (math.sqrt(p["lo"] * p["hi"]) if p["scale"] == "log" else (p["lo"] + p["hi"]) / 2) for p in SPEC[m]}

def el(method, gain=1.0, delay=0.0, dur=400.0, attack=0.0, **kw):
    d = default(method)
    for k, v in kw.items():
        assert k in d, (method, k)
        d[k] = v
    params = []
    for p in SPEC[method]:
        params.append(min(p["hi"], max(p["lo"], d[p["name"]])))
    return dict(enabled=True, method=method, gain=gain, delay_ms=delay, dur_ms=dur, attack_ms=attack, params=params)

def modal(f0, ratios, t60s, gains, **kw):
    kw.update({f"r{i+1}": r for i, r in enumerate(ratios)})
    kw.update({f"t{i}": t for i, t in enumerate(t60s)})
    kw.update({f"g{i}": g for i, g in enumerate(gains)})
    return kw | {"f0": f0}

MEMB = [1.59, 2.14, 2.30, 2.65, 2.92]   # circular membrane (Bessel) mode ratios
P = []
def add(name, why, *els, master=0.7):
    P.append(dict(name=name, inspiration=why, master=master, patch=list(els)))

# ---- electronic kicks -------------------------------------------------------
add("808 classic", "Long sine sweep, slow decay", el("osc", f_end=48, ratio=3.2, tau_ms=18, t60=1.1, click=0.1, drive=1.2))
add("808 short", "Tight 808 for fast patterns", el("osc", f_end=55, ratio=2.5, tau_ms=10, t60=0.35, click=0.15, drive=1.5))
add("808 sub boom", "Very low, long tail", el("osc", attack=2.0, f_end=32, ratio=2.0, tau_ms=30, t60=1.7, click=0.02, drive=0.8))
add("909 punch", "Fast sweep, heavy click, saturation", el("osc", f_end=52, ratio=5.0, tau_ms=7, t60=0.45, click=0.45, click_hp=3500, click_ms=3, drive=3.0))
add("909 long", "909 with extended body", el("osc", f_end=48, ratio=4.5, tau_ms=9, t60=0.9, click=0.3, drive=2.5))
add("Hard techno", "Distorted, short, high drive", el("osc", f_end=60, ratio=6.0, tau_ms=5, t60=0.3, click=0.35, drive=6.0))
add("Gabber", "Extreme drive, long body", el("osc", f_end=45, ratio=4.0, tau_ms=14, t60=0.8, click=0.2, drive=6.0))
add("Soft house", "Round, low click", el("osc", attack=1.0, f_end=50, ratio=2.2, tau_ms=15, t60=0.5, click=0.05, drive=1.0))
add("Clicky tiny", "Click-dominated micro kick", el("osc", f_end=90, ratio=3.0, tau_ms=4, t60=0.12, click=0.6, click_hp=6000, click_ms=2, drive=2.0))
add("Pitch dive", "Big ratio, laser-like dive", el("osc", f_end=40, ratio=8.0, tau_ms=45, t60=0.7, click=0.1, drive=1.5))

# ---- layered (attack method != body method) -------------------------------------
add("Layer: dispersion attack + osc body", "Chirpy allpass-chain beater over sine body",
    el("dispersion", gain=0.8, dur=120, pulse_ms=0.4, sections=70, t60=0.15, tail_level=0.2, drive=2.0),
    el("osc", gain=1.0, delay=2, f_end=50, ratio=2.5, tau_ms=14, t60=0.8, click=0.0))
add("Layer: noisy click + duffing body", "Transient plus nonlinear spring body",
    el("osc", gain=0.5, dur=30, f_end=420, ratio=1.0, tau_ms=2, t60=0.05, click=0.6, click_hp=5000, click_ms=2),
    el("duffing", gain=1.0, f0=60, zeta=0.03, nl=25, drive=1.5))
add("Layer: modal skin + sub sine", "Drum skin over 808 sub",
    el("modal", gain=0.7, dur=250, **modal(110, MEMB, [0.25, 0.2, 0.18, 0.15, 0.12, 0.1], [0.6, 0.4, 0.4, 0.3, 0.2, 0.15], glide=0.1, click=0.3)),
    el("osc", gain=0.9, f_end=45, ratio=2.2, tau_ms=16, t60=0.9, click=0.0))
add("Layer: three-stage", "Click, thump, sub on staggered onsets",
    el("osc", gain=0.4, dur=40, f_end=300, ratio=1.0, tau_ms=2, t60=0.05, click=0.6, click_hp=4000),
    el("duffing", gain=0.9, delay=1, dur=300, f0=70, zeta=0.05, nl=15, drive=1.8),
    el("osc", gain=0.8, delay=8, f_end=38, ratio=1.8, tau_ms=25, t60=1.3, click=0.0))
add("Layer: delayed sub", "Sub arrives 15 ms late: tight punch first",
    el("osc", gain=0.9, dur=150, f_end=70, ratio=4.0, tau_ms=6, t60=0.2, click=0.3),
    el("osc", gain=1.0, delay=15, attack=3.0, f_end=36, ratio=1.5, tau_ms=20, t60=1.2, click=0.0))

# ---- Duffing (nonlinear spring) ------------------------------------------------
add("Duffing soft", "Weak nonlinearity, subtle glide", el("duffing", f0=55, zeta=0.03, nl=8, click=0.1, drive=1.2))
add("Duffing stiff", "Strong hardening: big pitch glide down", el("duffing", f0=48, zeta=0.04, nl=60, click=0.15, drive=1.8))
add("Duffing ringing", "Low damping, long glide", el("duffing", f0=65, zeta=0.008, nl=35, dur=900, drive=1.2))
add("Duffing damped thud", "Heavy damping, dead-skin feel", el("duffing", f0=80, zeta=0.2, nl=20, click=0.2, drive=2.0))

# ---- Dispersion (allpass-chain chirp) --------------------------------------------
add("Dispersion zap", "Short pulse through steep chirp", el("dispersion", pulse_ms=0.3, sections=120, a0=-0.9, a1=-0.5, t60=0.25, tail_f=50, tail_level=0.6, drive=2.0))
add("Dispersion boing", "Slow chirp, long sections", el("dispersion", pulse_ms=1.5, sections=140, a0=-0.95, a1=-0.8, t60=0.6, tail_f=60, tail_level=0.5, drive=1.5))
add("Dispersion thump", "Short chain, mostly tail sine", el("dispersion", pulse_ms=0.8, sections=40, a0=-0.6, a1=-0.4, t60=0.2, tail_f=52, tail_t60=0.7, tail_level=1.2, drive=2.0))

# ---- Cycle-by-cycle (per-harmonic shaping) ----------------------------------------
add("Cycle sweep", "Cycle-wise frequency glide", el("cycle", f_start=250, f_end=50, tau_cycles=6, t60=0.7, click=0.2, drive=1.5))
add("Cycle slow dive", "Long dive, harmonic mix drifting", el("cycle", f_start=500, f_end=42, tau_cycles=12, t60=1.0, m0=0.3, click=0.1, drive=1.5))
add("Cycle bent harmonics", "Phase offsets on harmonics for odd timbre", el("cycle", f_start=200, f_end=55, tau_cycles=5, t60=0.6, kc=12, dp1=0.1, dp2=-0.1, dp3=0.12, da1=3.0, da2=-3.0, da3=4.0, drive=2.5))

# ---- Modal / membranes --------------------------------------------------------------
add("Floor tom", "Circular membrane modes, medium decay", el("modal", dur=900, **modal(90, MEMB, [0.5, 0.35, 0.3, 0.25, 0.2, 0.15], [1, 0.6, 0.5, 0.4, 0.3, 0.2], glide=0.1, glide_ms=60, click=0.3)))
add("Conga open", "Higher pitch, short glide, bright modes", el("modal", dur=700, **modal(250, MEMB, [0.4, 0.3, 0.25, 0.2, 0.15, 0.1], [1, 0.7, 0.5, 0.4, 0.3, 0.2], glide=0.04, glide_ms=30, click=0.4)))
add("Taiko", "Large drum: very low, long modes", el("modal", attack=1.5, dur=1400, **modal(60, MEMB, [1.2, 0.8, 0.7, 0.5, 0.4, 0.3], [1, 0.7, 0.6, 0.4, 0.3, 0.2], glide=0.12, glide_ms=90, click=0.35)))
add("Loose skin boom", "Slack head: big glide, rich low modes, low level", el("modal", attack=1.0, gain=0.7, dur=1000, **modal(75, [1.4, 1.9, 2.2, 2.6, 3.1], [0.9, 0.6, 0.5, 0.4, 0.3, 0.2], [1, 0.9, 0.7, 0.5, 0.4, 0.3], glide=0.24, glide_ms=140, click=0.1)))
add("Wood block box", "Inharmonic stiff box, short", el("modal", dur=300, **modal(180, [1.9, 3.1, 4.2, 4.8, 5.0], [0.12, 0.09, 0.07, 0.05, 0.04, 0.03], [1, 0.8, 0.6, 0.5, 0.3, 0.2], glide=0.0, click=0.3)))
add("Metal plate kick", "Dense inharmonic ratios", el("modal", dur=800, **modal(70, [1.5, 2.3, 3.7, 4.4, 5.0], [0.9, 0.7, 0.6, 0.5, 0.4, 0.3], [1, 0.7, 0.6, 0.5, 0.4, 0.3], glide=0.05, click=0.3)))

# ---- Hybrids / weird ---------------------------------------------------------------
add("Kick + tom", "Electronic body with drum-skin ring",
    el("osc", f_end=50, ratio=3.0, tau_ms=12, t60=0.6, click=0.25, drive=2.0),
    el("modal", gain=0.35, delay=3, dur=500, **modal(120, MEMB, [0.3, 0.25, 0.2, 0.15, 0.1, 0.08], [0.7, 0.5, 0.4, 0.3, 0.2, 0.1], glide=0.1, click=0.0)))
add("Rubber band", "Duffing wobble plus dispersion zap",
    el("duffing", f0=45, zeta=0.015, nl=70, dur=800, drive=1.5),
    el("dispersion", gain=0.4, delay=0, dur=200, pulse_ms=0.5, sections=90, t60=0.2, tail_level=0.0))
add("Cycle + modal fusion", "Harmonic-shaped dive layered with skin",
    el("cycle", gain=0.9, f_start=300, f_end=48, tau_cycles=8, t60=0.7, click=0.2, drive=2.0),
    el("modal", gain=0.4, dur=400, **modal(100, MEMB, [0.3, 0.2, 0.2, 0.15, 0.1, 0.1], [0.6, 0.4, 0.4, 0.3, 0.2, 0.1], click=0.0)))
add("Ten-element stack", "Stress test: all 10 element slots used",
    *[el("osc", gain=0.25, delay=i * 2.0, dur=250 + 60 * i, f_end=40 + 9 * i, ratio=2.0 + 0.4 * i, tau_ms=8 + 2 * i, t60=0.3 + 0.1 * i, click=0.05, drive=1.5) for i in range(10)], master=0.5)
add("Sub only", "Pure low sine for reference", el("osc", attack=1.0, f_end=45, ratio=1.0, tau_ms=10, t60=0.9, click=0.0, drive=0.5))
add("Click only", "Pure transient for reference", el("osc", f_end=420, ratio=1.0, tau_ms=2, t60=0.05, click=0.6, click_hp=3000, click_ms=3, drive=1.0))

out = root / "web/public/presets.json"
out.write_text(json.dumps(dict(version=1, presets=P), indent=1))
print(len(P), "presets ->", out)
