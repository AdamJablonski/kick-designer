"""Generate web/public/presets.json: lab presets as experiment starting points.
Run from repo root: python3 experiments/tools/make_presets.py"""
import json, math, pathlib

root = pathlib.Path(__file__).resolve().parents[2]
SPEC = json.loads((root / "spec/methods.json").read_text())["methods"]

def default(m):
    return {p["name"]: (0.0 if p["name"] == "doublet" else math.sqrt(p["lo"] * p["hi"]) if p["scale"] == "log" else (p["lo"] + p["hi"]) / 2) for p in SPEC[m]}

def el(method, gain=1.0, delay=0.0, dur=400.0, attack=0.0, pan=None, width=None, shape=None, **kw):
    d = default(method)
    for k, v in kw.items():
        assert k in d, (method, k)
        d[k] = v
    params = []
    for p in SPEC[method]:
        params.append(min(p["hi"], max(p["lo"], d[p["name"]])))
    e = dict(enabled=True, method=method, gain=gain, delay_ms=delay, dur_ms=dur, attack_ms=attack, params=params)
    if pan is not None:
        e["pan"] = pan
    if width is not None:
        e["width"] = width
    if shape is not None:
        e["shape"] = dict(kind=shape[0], amount=shape[1])
    return e

def modal(f0, ratios, t60s, gains, **kw):
    kw.update({f"r{i+1}": r for i, r in enumerate(ratios)})
    kw.update({f"t{i}": t for i, t in enumerate(t60s)})
    kw.update({f"g{i}": g for i, g in enumerate(gains)})
    return kw | {"f0": f0}

DOUBLET_GROUPS = {"Industrial press": 0.6, "Hats and cymbals": 0.35, "Foley and found sounds": 0.5}
KINDS = ["none", "felt", "metal ball", "plastic", "wood stick", "brush"]
MEMB = [1.59, 2.14, 2.30, 2.65, 2.92]   # circular membrane (Bessel) mode ratios
P = []
GROUP = ["Electronic kicks"]
def group(g):
    GROUP[0] = g

def add(name, why, *els, master=0.7, beater=None, reverb=None):
    assert 1 <= len(els) <= 10, name
    assert name not in {x["name"] for x in P}, name
    if GROUP[0] in DOUBLET_GROUPS:  # plates, frames and pipes beat: give every resonant element detuned partners
        for e in els:
            if e["method"] in ("reson", "hat"):
                names = [q["name"] for q in SPEC[e["method"]]]
                k = names.index("doublet")
                if e["params"][k] == 0.0:
                    e["params"][k] = DOUBLET_GROUPS[GROUP[0]]
    d = dict(name=name, group=GROUP[0], inspiration=why, master=master, patch=list(els))
    if reverb:
        d["reverb"] = reverb
    if beater:
        assert beater[0] in KINDS, beater[0]
        d["beater"] = dict(kind=beater[0], hardness=beater[1], layer=beater[2], tone=beater[3])
    P.append(d)


def reson(f0, ratios, t60s, gains, **kw):
    """Resonator bank: 7 ratios (modes 2..8), 8 decay times, 8 gains."""
    kw.update({f"r{i+1}": r for i, r in enumerate(ratios)})
    kw.update({f"t{i}": t for i, t in enumerate(t60s)})
    kw.update({f"g{i}": g for i, g in enumerate(gains)})
    return kw | {"f0": f0}


SHELL = reson(190, [1.9, 2.7, 3.6, 4.4, 5.8, 7.1], [0.35, 0.25, 0.2, 0.15, 0.12, 0.1, 0.08, 0.06], [0.7, 0.5, 0.45, 0.35, 0.25, 0.2, 0.15, 0.1])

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
group("Layered")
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
group("Duffing")
add("Duffing soft", "Weak nonlinearity, subtle glide", el("duffing", f0=55, zeta=0.03, nl=8, click=0.1, drive=1.2))
add("Duffing stiff", "Strong hardening: big pitch glide down", el("duffing", f0=48, zeta=0.04, nl=60, click=0.15, drive=1.8))
add("Duffing ringing", "Low damping, long glide", el("duffing", f0=65, zeta=0.008, nl=35, dur=900, drive=1.2))
add("Duffing damped thud", "Heavy damping, dead-skin feel", el("duffing", f0=80, zeta=0.2, nl=20, click=0.2, drive=2.0))

# ---- Dispersion (allpass-chain chirp) --------------------------------------------
group("Dispersion")
add("Dispersion zap", "Short pulse through steep chirp", el("dispersion", pulse_ms=0.3, sections=120, a0=-0.9, a1=-0.5, t60=0.25, tail_f=50, tail_level=0.6, drive=2.0))
add("Dispersion boing", "Slow chirp, long sections", el("dispersion", pulse_ms=1.5, sections=140, a0=-0.95, a1=-0.8, t60=0.6, tail_f=60, tail_level=0.5, drive=1.5))
add("Dispersion thump", "Short chain, mostly tail sine", el("dispersion", pulse_ms=0.8, sections=40, a0=-0.6, a1=-0.4, t60=0.2, tail_f=52, tail_t60=0.7, tail_level=1.2, drive=2.0))

# ---- Cycle-by-cycle (per-harmonic shaping) ----------------------------------------
group("Cycle-by-cycle")
add("Cycle sweep", "Cycle-wise frequency glide", el("cycle", f_start=250, f_end=50, tau_cycles=6, t60=0.7, click=0.2, drive=1.5))
add("Cycle slow dive", "Long dive, harmonic mix drifting", el("cycle", f_start=500, f_end=42, tau_cycles=12, t60=1.0, m0=0.3, click=0.1, drive=1.5))
add("Cycle bent harmonics", "Phase offsets on harmonics for odd timbre", el("cycle", f_start=200, f_end=55, tau_cycles=5, t60=0.6, kc=12, dp1=0.1, dp2=-0.1, dp3=0.12, da1=3.0, da2=-3.0, da3=4.0, drive=2.5))

# ---- Modal / membranes --------------------------------------------------------------
group("Modal / membranes")
add("Floor tom", "Circular membrane modes, medium decay", el("modal", dur=900, **modal(90, MEMB, [0.5, 0.35, 0.3, 0.25, 0.2, 0.15], [1, 0.6, 0.5, 0.4, 0.3, 0.2], glide=0.1, glide_ms=60, click=0.3)))
add("Conga open", "Higher pitch, short glide, bright modes", el("modal", dur=700, **modal(250, MEMB, [0.4, 0.3, 0.25, 0.2, 0.15, 0.1], [1, 0.7, 0.5, 0.4, 0.3, 0.2], glide=0.04, glide_ms=30, click=0.4)))
add("Taiko", "Large drum: very low, long modes", el("modal", attack=1.5, dur=1400, **modal(60, MEMB, [1.2, 0.8, 0.7, 0.5, 0.4, 0.3], [1, 0.7, 0.6, 0.4, 0.3, 0.2], glide=0.12, glide_ms=90, click=0.35)))
add("Loose skin boom", "Slack head: big glide, rich low modes, low level", el("modal", attack=1.0, gain=0.7, dur=1000, **modal(75, [1.4, 1.9, 2.2, 2.6, 3.1], [0.9, 0.6, 0.5, 0.4, 0.3, 0.2], [1, 0.9, 0.7, 0.5, 0.4, 0.3], glide=0.24, glide_ms=140, click=0.1)))
add("Wood block box", "Inharmonic stiff box, short", el("modal", dur=300, **modal(180, [1.9, 3.1, 4.2, 4.8, 5.0], [0.12, 0.09, 0.07, 0.05, 0.04, 0.03], [1, 0.8, 0.6, 0.5, 0.3, 0.2], glide=0.0, click=0.3)))
add("Metal plate kick", "Dense inharmonic ratios", el("modal", dur=800, **modal(70, [1.5, 2.3, 3.7, 4.4, 5.0], [0.9, 0.7, 0.6, 0.5, 0.4, 0.3], [1, 0.7, 0.6, 0.5, 0.4, 0.3], glide=0.05, click=0.3)))

# ---- Hybrids / weird ---------------------------------------------------------------
group("Hybrids")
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
add("Sub only", "Pure low sine for reference (dry)", el("osc", attack=1.0, f_end=45, ratio=1.0, tau_ms=10, t60=0.9, click=0.0, drive=0.5), reverb=dict(kind="off"))
add("Click only", "Pure transient for reference (dry)", el("osc", f_end=420, ratio=1.0, tau_ms=2, t60=0.05, click=0.6, click_hp=3000, click_ms=3, drive=1.0), reverb=dict(kind="off"))

# ---- beaters (applied to every element) ---------------------------------------------
group("Beaters")
def tom_with(beater, name, why, gain_shell=0.5):
    add(name, why,
        el("modal", dur=900, **modal(95, MEMB, [0.5, 0.35, 0.3, 0.25, 0.2, 0.15], [1, 0.6, 0.5, 0.4, 0.3, 0.2], glide=0.1, glide_ms=60, click=0.0)),
        el("reson", gain=gain_shell, dur=500, **SHELL), beater=beater)

tom_with(("felt", 0.5, 0.35, 1.0), "Tom · felt mallet", "Long soft contact: warm, few high resonances")
tom_with(("metal ball", 0.5, 0.4, 1.0), "Tom · metal ball", "Very short hard contact: bright ping, every resonance excited")
tom_with(("plastic", 0.5, 0.3, 1.0), "Tom · plastic tip", "Medium-hard contact: clear but not harsh")
tom_with(("wood stick", 0.5, 0.4, 1.0), "Tom · wood stick", "Hard contact with a small bounce 9 ms later")
tom_with(("brush", 0.3, 0.6, 1.0), "Tom · brush", "Noise-like swell, dulled; resonators ring softly")
add("Kick · felt beater", "Soft beater on a bass drum: thud, no click", el("osc", f_end=52, ratio=2.4, tau_ms=14, t60=0.6, click=0.0, drive=1.2), el("reson", gain=0.4, dur=400, **reson(120, [1.8, 2.6, 3.9, 5.0, 6.1, 7.3], [0.4, 0.3, 0.25, 0.2, 0.15, 0.1, 0.08, 0.06], [0.6, 0.4, 0.3, 0.2, 0.2, 0.1, 0.1, 0.05])), beater=("felt", 0.4, 0.4, 1.0))
add("Kick · wood beater", "Wooden beater: defined click and a double tap", el("osc", f_end=54, ratio=3.0, tau_ms=11, t60=0.5, click=0.0, drive=1.5), el("reson", gain=0.4, dur=300, **SHELL), beater=("wood stick", 0.5, 0.5, 1.0))
add("Kick · plastic beater", "Hard plastic beater: modern kick click", el("osc", f_end=55, ratio=4.0, tau_ms=9, t60=0.45, click=0.0, drive=2.2), beater=("plastic", 0.6, 0.6, 1.0))
add("Kick · metal ball beater", "Needle-sharp transient on top of a round body", el("osc", f_end=50, ratio=3.2, tau_ms=12, t60=0.6, click=0.0, drive=1.5), beater=("metal ball", 0.5, 0.7, 1.0))

# ---- hit resonances (resonator bank driven by the beater) ---------------------------
group("Hit resonances")
add("Shell resonance kick", "808 body plus a ringing shell excited by the hit", el("osc", f_end=48, ratio=3.0, tau_ms=14, t60=0.7, click=0.1, drive=1.3), el("reson", gain=0.6, dur=500, **SHELL), beater=("plastic", 0.5, 0.2, 1.0))
add("Cavity boom", "Tube/Helmholtz-like low cavity ringing after the hit", el("reson", dur=1400, **reson(62, [2.0, 3.1, 4.2, 5.3, 6.4, 7.5, 8.6], [0.9, 0.6, 0.45, 0.3, 0.2, 0.15, 0.1, 0.08], [1.0, 0.5, 0.35, 0.25, 0.15, 0.1, 0.08, 0.05])), beater=("felt", 0.5, 0.1, 1.0), master=0.6)
add("Snare-like shell", "Dense mid-high shell ring, short", el("reson", dur=600, **reson(220, [1.5, 2.1, 2.9, 3.7, 4.6, 5.8, 7.2], [0.28, 0.22, 0.2, 0.17, 0.14, 0.12, 0.1, 0.08], [0.8, 0.6, 0.6, 0.5, 0.45, 0.35, 0.3, 0.2])), beater=("wood stick", 0.6, 0.5, 1.0))
add("Rim ring tom", "Tom with a high rim resonance that rings on", el("modal", dur=800, **modal(110, MEMB, [0.45, 0.3, 0.25, 0.2, 0.15, 0.12], [1, 0.6, 0.5, 0.4, 0.3, 0.2], glide=0.08, click=0.0)), el("reson", gain=0.35, dur=1200, **reson(1480, [1.02, 1.5, 2.02, 2.5, 3.1, 3.8, 4.5], [0.7, 0.6, 0.5, 0.4, 0.3, 0.25, 0.2, 0.15], [1.0, 0.5, 0.4, 0.3, 0.2, 0.15, 0.1, 0.1])), beater=("wood stick", 0.5, 0.4, 1.0))
add("Sympathetic strings", "Harmonic series ringing like sympathetic strings", el("reson", gain=0.8, dur=1800, **reson(165, [2, 3, 4, 5, 6, 7, 8], [1.6, 1.5, 1.4, 1.2, 1.0, 0.9, 0.8, 0.7], [1.0, 0.7, 0.55, 0.4, 0.3, 0.25, 0.2, 0.15])), beater=("felt", 0.4, 0.15, 0.6))
add("Metal ball on plate", "Inharmonic plate ringing under a hard ball strike", el("reson", gain=0.8, dur=1500, **reson(520, [2.76, 5.4, 8.93, 1.59, 4.1, 6.7, 10.4], [1.4, 1.2, 1.0, 0.9, 0.7, 0.5, 0.4, 0.3], [1.0, 0.8, 0.6, 0.5, 0.45, 0.35, 0.3, 0.2])), beater=("metal ball", 0.5, 0.5, 1.0), master=0.5)
add("Brush swell", "Slow brush wash exciting a low drum body", el("modal", dur=1100, **modal(80, MEMB, [0.9, 0.6, 0.5, 0.4, 0.3, 0.2], [1, 0.8, 0.6, 0.5, 0.4, 0.3], glide=0.05, click=0.0)), beater=("brush", 0.1, 0.8, 1.0))

# ---- bass guitar (FM ratio 1:1 is the classic bass spectrum; keys play it chromatically) -----
group("Bass guitar")
E1, A1 = 41.2, 55.0
DRY = dict(kind="off")
STRING = lambda f0, t=1.2: reson(f0, [2, 3, 4, 5, 6, 7, 8], [t, t * 0.8, t * 0.65, t * 0.5, t * 0.4, t * 0.32, t * 0.25, t * 0.2], [0.6, 0.45, 0.35, 0.25, 0.2, 0.14, 0.1, 0.07])
add("Bass · fingered", "Round finger pluck: 1:1 FM with a slowly closing index",
    el("fm", dur=1800, attack=0.8, f_end=E1, ratio=1.0, tau_ms=10, t60=1.6, mod_ratio=1.0, index=1.8, index_ms=180, fb=0.15, drive=1.5),
    beater=("felt", 0.45, 0.15, 0.9), reverb=DRY)
add("Bass · picked", "Plectrum attack, brighter index, faint string ring",
    el("fm", dur=1600, f_end=E1, ratio=1.0, tau_ms=10, t60=1.4, mod_ratio=1.0, index=3.0, index_ms=90, fb=0.3, drive=2.0),
    el("reson", gain=0.25, dur=1200, **STRING(E1, 0.9)), beater=("plastic", 0.6, 0.5, 1.0), reverb=DRY)
add("Bass · slap", "Thumb slap: fast bright index burst plus a popped harmonic",
    el("fm", dur=1400, f_end=E1, ratio=1.02, tau_ms=6, t60=1.1, mod_ratio=1.0, index=6.0, index_ms=25, fb=0.4, drive=2.5),
    el("fm", gain=0.35, dur=120, f_end=330, ratio=1.0, tau_ms=2, t60=0.12, mod_ratio=2.0, index=3.0, index_ms=10, fb=0.0, drive=1.5),
    beater=("wood stick", 0.7, 0.8, 1.0), reverb=DRY)
add("Bass · fretless", "Soft attack, slide-in pitch, long singing index",
    el("fm", dur=2000, attack=4.0, f_end=E1, ratio=1.0, tau_ms=10, t60=1.8, mod_ratio=1.0, index=1.2, index_ms=400, fb=0.1, drive=1.3),
    el("osc", gain=0.45, dur=1600, attack=4.0, f_end=E1, ratio=1.06, tau_ms=60, t60=1.5, click=0.0, drive=1.0),
    beater=("felt", 0.3, 0.05, 0.8), reverb=DRY)
add("Bass · palm muted", "Short damped notes for driving lines",
    el("fm", dur=450, f_end=E1, ratio=1.0, tau_ms=8, t60=0.25, mod_ratio=1.0, index=2.5, index_ms=40, fb=0.2, drive=2.0),
    beater=("plastic", 0.5, 0.35, 0.7), reverb=DRY)
add("Bass · upright", "Harmonic string resonances excited by a finger, woody body",
    el("osc", dur=1600, attack=1.0, f_end=E1, ratio=1.01, tau_ms=15, t60=1.0, click=0.0, drive=1.2),
    el("reson", gain=0.7, dur=1600, **STRING(E1, 1.1)),
    el("modal", gain=0.2, dur=300, **modal(110, [1.9, 3.1, 4.2, 4.8, 5.0], [0.12, 0.09, 0.07, 0.05, 0.04, 0.03], [1, 0.8, 0.6, 0.5, 0.3, 0.2], glide=0.0, click=0.0)),
    beater=("felt", 0.55, 0.3, 0.9), reverb=dict(kind="room", time=0.8, mix=0.04, damp=0.5))
add("Bass · harmonics", "12th-fret / 5th-fret harmonics: soft, glassy upper partials",
    el("fm", dur=1800, attack=1.5, f_end=4 * E1, ratio=1.0, tau_ms=5, t60=1.6, mod_ratio=1.0, index=0.6, index_ms=300, fb=0.0, drive=1.0),
    el("fm", gain=0.4, dur=1800, attack=1.5, f_end=2 * E1, ratio=1.0, tau_ms=5, t60=1.4, mod_ratio=2.0, index=0.3, index_ms=300, fb=0.0, drive=1.0),
    beater=("plastic", 0.3, 0.1, 1.0), reverb=dict(kind="plate", time=2.0, mix=0.05, damp=0.4))
add("Bass · overdriven", "Saturated rock bass: driven FM plus a clean sub",
    el("fm", dur=1600, f_end=E1, ratio=1.0, tau_ms=8, t60=1.3, mod_ratio=1.0, index=2.5, index_ms=150, fb=0.45, drive=6.0),
    el("osc", gain=0.6, dur=1600, f_end=E1, ratio=1.0, tau_ms=8, t60=1.3, click=0.0, drive=0.8),
    beater=("plastic", 0.6, 0.4, 0.8), reverb=DRY, master=0.6)
add("Bass · chorused", "Two slightly detuned FM strings: wide, moving",
    el("fm", gain=0.7, dur=1800, f_end=A1, ratio=1.0, tau_ms=10, t60=1.5, mod_ratio=1.0, index=2.0, index_ms=160, fb=0.2, drive=1.6),
    el("fm", gain=0.7, dur=1800, delay=3, f_end=A1 * 1.006, ratio=1.0, tau_ms=10, t60=1.5, mod_ratio=2.0, index=1.0, index_ms=200, fb=0.1, drive=1.6),
    beater=("felt", 0.5, 0.2, 0.9), reverb=DRY)
add("Bass · sub pluck", "Electronic pluck bass: tiny pitch drop, driven sine, 2:1 FM edge",
    el("osc", dur=1400, f_end=A1, ratio=1.15, tau_ms=6, t60=1.2, click=0.05, drive=2.5),
    el("fm", gain=0.35, dur=600, f_end=A1, ratio=1.0, tau_ms=5, t60=0.4, mod_ratio=2.0, index=3.0, index_ms=30, fb=0.0, drive=1.5),
    reverb=DRY)

# ---- deep drums ---------------------------------------------------------------------------------
group("Deep drums")
HALL = lambda mix, t=4.0, damp=0.45: dict(kind="hall", time=t, mix=mix, damp=damp)
TIMP = [1.5, 1.98, 2.44, 2.9, 3.4]     # air-loaded kettle drum: near-harmonic modes
add("Deep · sub cannon", "Huge slow sweep with a skin layer, very long",
    el("osc", dur=2000, f_end=30, ratio=3.5, tau_ms=25, t60=1.8, click=0.05, drive=1.6),
    el("modal", gain=0.25, dur=900, **modal(70, MEMB, [0.6, 0.4, 0.3, 0.25, 0.2, 0.15], [1, 0.6, 0.4, 0.3, 0.2, 0.1], glide=0.15, glide_ms=80, click=0.0)),
    beater=("felt", 0.5, 0.2, 1.0), reverb=HALL(0.06))
add("Deep · timpani", "Kettle drum: near-harmonic modes, slight glide, long ring",
    el("modal", dur=2000, **modal(65, TIMP, [1.8, 1.5, 1.2, 0.9, 0.7, 0.5], [1, 0.8, 0.6, 0.45, 0.3, 0.2], glide=0.03, glide_ms=60, click=0.0)),
    beater=("felt", 0.55, 0.25, 0.9), reverb=HALL(0.1))
add("Deep · surdo", "Samba bass drum: membrane modes on a long sub",
    el("modal", dur=1500, **modal(55, MEMB, [1.4, 0.9, 0.7, 0.5, 0.4, 0.3], [1, 0.7, 0.5, 0.4, 0.3, 0.2], glide=0.08, glide_ms=90, click=0.0)),
    el("osc", gain=0.6, dur=1500, f_end=52, ratio=1.4, tau_ms=20, t60=1.4, click=0.0, drive=1.0),
    beater=("felt", 0.6, 0.4, 1.0), reverb=HALL(0.05))
add("Deep · taiko hall", "Big taiko in a big room: low modes plus shell",
    el("modal", attack=1.5, dur=1800, **modal(50, MEMB, [1.5, 1.0, 0.8, 0.6, 0.45, 0.35], [1, 0.7, 0.6, 0.4, 0.3, 0.2], glide=0.12, glide_ms=100, click=0.0)),
    el("reson", gain=0.3, dur=900, **reson(120, [1.7, 2.5, 3.3, 4.4, 5.6, 6.9, 8.2], [0.5, 0.4, 0.3, 0.25, 0.2, 0.15, 0.1, 0.08], [0.6, 0.45, 0.35, 0.25, 0.2, 0.12, 0.08, 0.05])),
    beater=("wood stick", 0.4, 0.4, 0.8), reverb=HALL(0.12, 4.5))
add("Deep · frame drum", "Loose hand-held frame drum: big glide, soft palm",
    el("modal", attack=2.0, dur=1400, **modal(70, [1.4, 1.9, 2.2, 2.6, 3.1], [0.9, 0.6, 0.5, 0.4, 0.3, 0.2], [1, 0.9, 0.7, 0.5, 0.4, 0.3], glide=0.22, glide_ms=150, click=0.0)),
    el("reson", gain=0.35, dur=1200, **reson(48, [2.0, 3.1, 4.2, 5.3, 6.4, 7.5, 8.6], [0.8, 0.5, 0.4, 0.3, 0.2, 0.15, 0.1, 0.08], [1.0, 0.4, 0.3, 0.2, 0.12, 0.08, 0.05, 0.04])),
    beater=("felt", 0.25, 0.2, 0.7), reverb=HALL(0.06))
add("Deep · FM boom", "Sub-octave modulator thickens a deep dive",
    el("fm", dur=2000, f_end=34, ratio=4.0, tau_ms=20, t60=1.8, mod_ratio=0.5, index=2.5, index_ms=60, fb=0.0, click=0.05, drive=2.0),
    reverb=HALL(0.05))
add("Deep · duffing bloom", "Ringing nonlinear spring blooming over a sub",
    el("duffing", dur=2000, f0=38, zeta=0.006, nl=45, click=0.05, drive=1.3),
    el("osc", gain=0.5, dur=1800, delay=6, attack=3.0, f_end=34, ratio=1.3, tau_ms=30, t60=1.6, click=0.0, drive=0.8),
    reverb=HALL(0.05))
add("Deep · cavern", "Helmholtz cavity ringing in a long dark hall",
    el("osc", dur=1500, f_end=40, ratio=2.5, tau_ms=18, t60=1.0, click=0.0, drive=1.4),
    el("reson", gain=0.6, dur=2000, **reson(45, [2.0, 2.9, 4.1, 5.2, 6.3, 7.6, 8.8], [1.6, 0.9, 0.6, 0.4, 0.3, 0.2, 0.15, 0.1], [1.0, 0.45, 0.3, 0.2, 0.12, 0.08, 0.05, 0.03])),
    beater=("felt", 0.4, 0.1, 0.6), reverb=dict(kind="hall", time=6.0, mix=0.15, damp=0.75), master=0.6)
add("Deep · dub kick", "Long round kick sent into a plate",
    el("osc", dur=1800, attack=1.0, f_end=42, ratio=2.2, tau_ms=22, t60=1.3, click=0.05, drive=1.3),
    reverb=dict(kind="plate", time=2.5, mix=0.1, damp=0.5))
add("Deep · gong kick", "Sub kick with an inharmonic FM gong shimmer",
    el("osc", dur=1800, f_end=38, ratio=3.0, tau_ms=16, t60=1.4, click=0.05, drive=1.5),
    el("fm", gain=0.3, dur=2000, delay=4, attack=3.0, f_end=90, ratio=1.05, tau_ms=40, t60=1.8, mod_ratio=1.41, index=4.0, index_ms=300, fb=0.1, drive=1.2),
    el("reson", gain=0.2, dur=1800, **reson(180, [2.76, 5.4, 8.93, 1.59, 4.1, 6.7, 10.4], [1.6, 1.4, 1.2, 1.0, 0.8, 0.6, 0.5, 0.4], [0.8, 0.6, 0.5, 0.4, 0.35, 0.3, 0.2, 0.15])),
    beater=("felt", 0.5, 0.15, 0.9), reverb=HALL(0.08))

# ---- minimal techno / FM-altered drums (in the spirit of Christian Vogel) -------------------------
group("Minimal / FM altered")
add("Minimal · tick kick", "Short dry kick with a tiny FM click on top",
    el("osc", dur=350, f_end=55, ratio=4.0, tau_ms=5, t60=0.22, click=0.15, click_ms=2, drive=2.0),
    el("fm", gain=0.3, dur=60, f_end=900, ratio=1.0, tau_ms=2, t60=0.05, mod_ratio=3.5, index=5.0, index_ms=4, fb=0.0, drive=1.5),
    reverb=dict(kind="off"))
add("Vogel · FM grind kick", "Kick whose body is torn by an irrational-ratio modulator and drive",
    el("fm", dur=600, f_end=50, ratio=5.0, tau_ms=8, t60=0.45, mod_ratio=1.41, index=7.0, index_ms=30, fb=0.5, click=0.1, drive=4.0),
    master=0.6)
add("Vogel · clank", "Metallic FM clank: inharmonic 3.17 ratio, metal ball strike",
    el("fm", dur=500, f_end=310, ratio=1.3, tau_ms=3, t60=0.3, mod_ratio=3.17, index=9.0, index_ms=60, fb=0.3, drive=2.5),
    beater=("metal ball", 0.6, 0.4, 1.0))
add("Vogel · feedback hat", "Operator feedback at maximum turns FM into noise: a hi-hat",
    el("fm", dur=150, f_end=1200, ratio=1.0, tau_ms=2, t60=0.08, mod_ratio=7.3, index=12.0, index_ms=200, fb=1.0, drive=3.0),
    master=0.5, reverb=dict(kind="off"))
add("Minimal · rim shot", "Short FM tick plus a high rim resonance",
    el("fm", dur=120, f_end=520, ratio=1.5, tau_ms=2, t60=0.06, mod_ratio=2.76, index=6.0, index_ms=8, fb=0.0, drive=2.0),
    el("reson", gain=0.4, dur=300, **reson(1650, [1.5, 2.1, 2.7, 3.3, 4.1, 5.2, 6.4], [0.12, 0.1, 0.08, 0.07, 0.06, 0.05, 0.04, 0.03], [1.0, 0.6, 0.5, 0.4, 0.3, 0.2, 0.15, 0.1])),
    beater=("wood stick", 0.7, 0.6, 1.0))
add("Vogel · warped conga", "Conga skin bent by a sub-octave modulator",
    el("fm", dur=600, f_end=180, ratio=1.8, tau_ms=15, t60=0.35, mod_ratio=0.5, index=3.0, index_ms=80, fb=0.2, drive=1.8),
    el("modal", gain=0.3, dur=500, **modal(240, MEMB, [0.3, 0.25, 0.2, 0.15, 0.12, 0.1], [1, 0.6, 0.5, 0.4, 0.3, 0.2], glide=0.05, glide_ms=30, click=0.0)),
    beater=("plastic", 0.5, 0.3, 1.0))
add("Minimal · clave", "Dry woody FM clave for off-beats",
    el("fm", dur=120, f_end=900, ratio=1.0, tau_ms=2, t60=0.07, mod_ratio=1.0, index=1.5, index_ms=10, fb=0.0, drive=1.2),
    beater=("wood stick", 0.6, 0.3, 1.0), reverb=dict(kind="room", time=0.8, mix=0.05, damp=0.4))
add("Vogel · metal tom", "Tom with a 2.41 modulator and a plate resonance underneath",
    el("fm", dur=900, f_end=140, ratio=2.5, tau_ms=20, t60=0.6, mod_ratio=2.41, index=5.0, index_ms=120, fb=0.15, drive=2.0),
    el("reson", gain=0.25, dur=900, **reson(420, [2.76, 5.4, 8.93, 1.59, 4.1, 6.7, 10.4], [0.7, 0.6, 0.5, 0.45, 0.35, 0.25, 0.2, 0.15], [1.0, 0.8, 0.6, 0.5, 0.45, 0.35, 0.3, 0.2])),
    beater=("metal ball", 0.4, 0.3, 1.0))
add("Minimal · dub perc", "Soft FM blip thrown into a plate (Basic-Channel-ish chord-perc)",
    el("fm", dur=400, f_end=260, ratio=1.2, tau_ms=6, t60=0.2, mod_ratio=1.5, index=2.0, index_ms=30, fb=0.0, drive=1.2),
    reverb=dict(kind="plate", time=2.0, mix=0.12, damp=0.45))
add("Vogel · glitch zap", "Laser dive through maximal index and feedback, plus a dispersion chirp",
    el("fm", dur=400, f_end=70, ratio=8.0, tau_ms=4, t60=0.25, mod_ratio=11.0, index=12.0, index_ms=3, fb=0.8, drive=5.0),
    el("dispersion", gain=0.4, dur=150, pulse_ms=0.3, sections=110, a0=-0.9, a1=-0.5, t60=0.15, tail_level=0.0, drive=2.0),
    master=0.55)

# ---- atonal clang: the metal cluster source (docs/synthesis.md section 17) -------------------
group("Metal cluster")
add("Metal · 808 hat", "Six 808 squares, band-passed: the classic closed hat",
    el("metal", gain=0.5, dur=120, f_end=205, ratio=1.0, tau_ms=2, t60=0.07, warp=0.0, lo=4000, hi=12000, drive=1.5),
    reverb=dict(kind="off"))
add("Metal · open hat", "The same cluster with a long decay",
    el("metal", gain=0.5, dur=700, f_end=205, ratio=1.0, tau_ms=2, t60=0.5, warp=0.0, lo=3500, hi=13000, drive=1.5),
    reverb=dict(kind="off"))
add("Metal · cowbell", "Low, narrow cluster: two bands of clang",
    el("metal", gain=0.5, dur=500, f_end=205, ratio=1.0, tau_ms=2, t60=0.35, warp=0.0, lo=600, hi=1800, drive=2.0))
add("Metal · warped clang", "Ratios stretched (warp 0.6) so nothing sits on a harmonic",
    el("metal", gain=0.45, dur=900, f_end=140, ratio=1.4, tau_ms=6, t60=0.7, warp=0.6, lo=1200, hi=9000, drive=2.0),
    reverb=dict(kind="plate", time=1.6, mix=0.1, damp=0.45))
add("Metal · clang kick", "Sine kick with a short metal burst on top",
    el("osc", dur=350, f_end=52, ratio=4.0, tau_ms=6, t60=0.3, click=0.1, click_ms=2, drive=2.0),
    el("metal", gain=0.25, dur=100, f_end=330, ratio=1.0, tau_ms=2, t60=0.05, warp=0.3, lo=2000, hi=9000, drive=1.5))

# ---- industrial: a 50 t stamping press (docs/synthesis.md section 18) ------------------------
group("Industrial press")
FRAME = [2.76, 5.40, 8.93, 1.59, 4.1, 6.7, 10.4]   # free-plate ratios: a thick steel frame / bed
BEAM = [1.0, 2.76, 5.40, 8.93, 13.3, 18.6, 25.0]    # free-free beam / thick plate, widely spaced
add("Press · 50 t stamp", "Ram hits the die: 22 Hz floor boom, groaning frame, steel clank, hiss, concrete hall",
    el("osc", gain=1.0, dur=3200, f_end=21, ratio=2.4, tau_ms=70, t60=2.8, click=0.0, drive=1.6, shape=("asym", 0.3)),
    el("duffing", gain=0.8, dur=2200, f0=31, zeta=0.012, nl=45, drive=2.5, shape=("fold", 0.35)),
    el("reson", gain=0.7, delay=1, dur=3000, **reson(47, FRAME, [3.2, 2.8, 2.4, 2.0, 1.7, 1.3, 1.0, 0.8], [1.0, 0.8, 0.7, 0.6, 0.5, 0.4, 0.3, 0.25])),
    el("hat", gain=0.5, delay=2, dur=3000, f_lo=140, span=3.2, chaos=0.9, t60=2.2, damp=0.9, edge=0.15, bloom=0.7, snap=1.5, click=0.0, drive=2.2, width=0.8),
    el("metal", gain=0.35, delay=3, dur=1200, f_end=70, ratio=1.0, tau_ms=2, t60=1.0, warp=0.7, lo=300, hi=4000, drive=2.5),
    el("osc", gain=0.2, delay=5, dur=900, f_end=60, ratio=1.0, tau_ms=2, t60=0.05, click=0.6, click_hp=5500, click_ms=450, drive=1.0, width=1.0),
    el("duffing", gain=0.5, delay=190, dur=1600, f0=36, zeta=0.02, nl=40, drive=2.2, shape=("fold", 0.25)),
    el("metal", gain=0.3, delay=190, dur=700, f_end=110, ratio=1.0, tau_ms=2, t60=0.45, warp=0.5, lo=500, hi=5000, drive=2.0),
    master=0.5, beater=("metal ball", 0.95, 0.9, 0.5), reverb=dict(kind="hall", time=5.5, mix=0.3, damp=0.55))
add("Press · 50 t blanking", "Punch through plate: whip-crack, then the frame unloads with a groaning rebound",
    el("osc", gain=0.5, dur=80, f_end=500, ratio=1.0, tau_ms=2, t60=0.05, click=0.7, click_hp=3000, click_ms=3, drive=2.0),
    el("osc", gain=1.0, delay=2, dur=2800, f_end=24, ratio=2.8, tau_ms=40, t60=2.2, click=0.0, drive=1.8, shape=("asym", 0.35)),
    el("duffing", gain=0.9, delay=1, dur=1800, f0=38, zeta=0.02, nl=55, drive=3.0, shape=("fold", 0.4)),
    el("reson", gain=0.6, delay=2, dur=2600, **reson(62, BEAM, [2.4, 2.0, 1.8, 1.5, 1.2, 0.9, 0.7, 0.5], [1.0, 0.8, 0.7, 0.6, 0.5, 0.4, 0.3, 0.2])),
    el("hat", gain=0.5, delay=40, attack=20, dur=2400, f_lo=220, span=3.0, chaos=1.0, t60=1.8, damp=0.8, edge=0.3, bloom=1.0, snap=0.5, click=0.0, drive=2.0, width=0.9),
    el("metal", gain=0.3, delay=35, dur=900, f_end=130, ratio=1.0, tau_ms=2, t60=0.6, warp=0.6, lo=600, hi=6000, drive=2.0),
    master=0.5, beater=("metal ball", 1.0, 1.0, 0.4), reverb=dict(kind="hall", time=4.5, mix=0.25, damp=0.55))
add("Press · hydraulic descent", "Pump drone and valve hiss building for 400 ms, then a slow, massive contact",
    el("osc", gain=0.5, attack=400.0, dur=2400, f_end=48, ratio=1.0, tau_ms=10, t60=2.0, click=0.0, drive=1.5),
    el("osc", gain=0.25, attack=300.0, dur=1800, f_end=96, ratio=1.0, tau_ms=10, t60=1.2, click=0.0, drive=3.0, shape=("asym", 0.5)),
    el("osc", gain=0.3, attack=5.0, dur=1800, f_end=60, ratio=1.0, tau_ms=2, t60=0.05, click=0.6, click_hp=4500, click_ms=700, drive=1.2, width=1.0),
    el("hat", gain=0.4, attack=250.0, dur=2400, f_lo=300, span=2.5, chaos=0.8, t60=1.6, damp=0.6, edge=0.4, bloom=1.0, click=0.0, drive=1.6, width=0.7),
    el("osc", gain=1.0, delay=430, dur=3200, f_end=20, ratio=2.5, tau_ms=80, t60=3.0, click=0.0, drive=1.5, shape=("asym", 0.3)),
    el("duffing", gain=0.7, delay=430, dur=2200, f0=30, zeta=0.012, nl=40, drive=2.4, shape=("fold", 0.3)),
    el("reson", gain=0.6, delay=430, dur=3000, **reson(45, FRAME, [3.0, 2.6, 2.2, 1.8, 1.5, 1.2, 0.9, 0.7], [1.0, 0.8, 0.7, 0.6, 0.5, 0.4, 0.3, 0.25])),
    master=0.5, beater=("felt", 0.2, 0.5, 0.5), reverb=dict(kind="hall", time=6.0, mix=0.3, damp=0.5))
add("Press · forge hammer", "Drop hammer on an anvil: bright steel strike, ringing anvil, short body",
    el("osc", gain=0.7, dur=500, f_end=58, ratio=3.5, tau_ms=8, t60=0.4, click=0.5, click_hp=2500, click_ms=3, drive=4.0),
    el("reson", gain=0.7, delay=1, dur=2200, **reson(150, BEAM, [1.8, 1.5, 1.2, 1.0, 0.8, 0.6, 0.5, 0.4], [1.0, 0.9, 0.8, 0.7, 0.6, 0.5, 0.4, 0.3])),
    el("hat", gain=0.5, delay=1, dur=2200, f_lo=900, span=3.5, chaos=0.7, t60=1.6, damp=0.5, edge=0.7, bloom=0.2, snap=2.5, click=0.0, drive=2.0, width=0.6),
    el("metal", gain=0.35, delay=1, dur=500, f_end=210, ratio=1.0, tau_ms=2, t60=0.35, warp=0.3, lo=1200, hi=9000, drive=2.0),
    master=0.5, beater=("metal ball", 1.0, 1.0, 0.8), reverb=dict(kind="plate", time=2.2, mix=0.15, damp=0.45))

# ---- hats and cymbals: the dense plate source (docs/synthesis.md section 19) ------------------
group("Hats and cymbals")
add("Hat · plate closed", "32-mode plate, very short: tight, bright, no pitch",
    el("hat", gain=0.7, dur=300, f_lo=3500, span=2.3, chaos=0.8, t60=0.06, damp=0.8, edge=0.65, bloom=0.0, snap=1.5, click=0.15, click_ms=8, drive=1.8),
    beater=("plastic", 0.9, 0.3, 1.0), reverb=dict(kind="off"))
add("Hat · plate pedal chick", "Closed with a foot-chick body",
    el("hat", gain=0.7, dur=300, f_lo=2200, span=2.8, chaos=1.0, t60=0.05, damp=1.0, edge=0.4, bloom=0.0, snap=3.0, click=0.1, click_ms=5, drive=2.0),
    el("osc", gain=0.25, dur=50, f_end=300, ratio=1.0, tau_ms=2, t60=0.03, click=0.4, click_hp=1500, click_ms=6),
    beater=("plastic", 0.8, 0.4, 1.0), reverb=dict(kind="off"))
add("Hat · plate half-open", "Sizzling half-open: slower decay with a swelling shimmer",
    el("hat", gain=0.7, dur=900, f_lo=3200, span=2.5, chaos=0.9, t60=0.35, damp=0.7, edge=0.6, bloom=0.5, snap=1.0, click=0.1, click_ms=20, drive=1.8),
    beater=("plastic", 0.9, 0.3, 1.0), reverb=dict(kind="off"))
add("Hat · plate open", "Long open hat: dense, washy, decays high-first",
    el("hat", gain=0.7, dur=1800, f_lo=3000, span=2.6, chaos=1.0, t60=0.9, damp=0.8, edge=0.6, bloom=0.4, snap=0.8, click=0.08, click_ms=30, drive=1.6),
    beater=("plastic", 0.9, 0.3, 1.0), reverb=dict(kind="off"))
add("Hat · plate ride", "Ride: low bell body plus a long wash",
    el("hat", gain=0.7, dur=2500, f_lo=1800, span=3.0, chaos=0.6, t60=1.7, damp=0.9, edge=0.45, bloom=0.3, snap=1.5, click=0.0, drive=1.4),
    el("reson", gain=0.3, dur=1500, **reson(580, [2.76, 5.4, 8.93, 1.59, 4.1, 6.7, 10.4], [1.2, 1.0, 0.8, 0.6, 0.5, 0.4, 0.3, 0.2], [1.0, 0.7, 0.5, 0.4, 0.3, 0.25, 0.2, 0.15])),
    beater=("plastic", 0.9, 0.5, 1.0), reverb=dict(kind="plate", time=1.6, mix=0.08, damp=0.5))
add("Hat · plate crash", "Crash: wide span, strong bloom, long tail",
    el("hat", gain=0.6, dur=3500, f_lo=1100, span=3.8, chaos=1.0, t60=2.3, damp=0.9, edge=0.5, bloom=1.0, snap=2.0, click=0.15, click_ms=40, drive=1.8, width=0.7),
    beater=("plastic", 0.7, 0.4, 1.0), reverb=dict(kind="plate", time=2.0, mix=0.1, damp=0.5))
add("Hat · plate splash", "Small thin cymbal: high, fast bloom",
    el("hat", gain=0.65, dur=1300, f_lo=4200, span=2.2, chaos=1.0, t60=0.55, damp=0.7, edge=0.7, bloom=0.8, snap=2.0, click=0.1, click_ms=25, drive=1.8),
    beater=("plastic", 1.0, 0.3, 1.0), reverb=dict(kind="off"))
add("Hat · soft-mallet gong", "Low plate struck with felt: the beater decides everything",
    el("hat", gain=0.7, dur=3500, f_lo=260, span=2.8, chaos=0.5, t60=2.4, damp=0.6, edge=0.2, bloom=0.8, snap=0.0, click=0.0, drive=1.3, width=0.6),
    beater=("felt", 0.3, 0.6, 1.0), reverb=dict(kind="hall", time=3.0, mix=0.12, damp=0.5))
add("Hat · 808 + plate", "Square cluster for the chick, plate for the air",
    el("metal", gain=0.35, dur=200, f_end=205, ratio=1.0, tau_ms=2, t60=0.08, warp=0.0, lo=4000, hi=12000, drive=1.5),
    el("hat", gain=0.5, dur=400, f_lo=5000, span=1.8, chaos=1.0, t60=0.12, damp=0.6, edge=0.8, bloom=0.0, snap=1.0, click=0.2, click_ms=10, drive=1.8),
    beater=("plastic", 0.7, 0.3, 1.0), reverb=dict(kind="off"))

# ---- foley and sound design: found sounds, mostly out of the plate and cluster sources ---------
group("Foley and found sounds")
add("Foley · anvil", "Steel anvil struck with a hammer",
    el("hat", gain=0.7, dur=2500, f_lo=700, span=3.2, chaos=0.5, t60=1.8, damp=0.4, edge=0.55, bloom=0.0, snap=3.0, click=0.0, drive=1.8),
    el("reson", gain=0.6, dur=2200, **reson(420, BEAM, [1.6, 1.4, 1.2, 1.0, 0.8, 0.6, 0.5, 0.4], [1.0, 0.9, 0.8, 0.7, 0.6, 0.5, 0.4, 0.3])),
    beater=("metal ball", 1.0, 1.0, 0.7), reverb=dict(kind="room", time=0.8, mix=0.1, damp=0.5))
add("Foley · garbage can lid", "Thin sheet-metal lid dropped on concrete: wobble then rattle",
    el("hat", gain=0.7, dur=2200, f_lo=380, span=3.4, chaos=1.0, t60=1.3, damp=0.7, edge=0.5, bloom=0.3, snap=3.0, click=0.1, click_ms=15, drive=2.2, width=0.5),
    el("metal", gain=0.3, delay=90, dur=500, f_end=180, ratio=1.0, tau_ms=2, t60=0.3, warp=0.6, lo=800, hi=7000, drive=2.0),
    el("metal", gain=0.2, delay=160, dur=400, f_end=200, ratio=1.0, tau_ms=2, t60=0.22, warp=0.6, lo=800, hi=7000, drive=2.0),
    beater=("plastic", 0.8, 0.5, 1.0), reverb=dict(kind="room", time=1.0, mix=0.12, damp=0.4))
add("Foley · steel pipe", "Hollow pipe: tube modes and a long dull ring",
    el("reson", gain=0.9, dur=3000, **reson(240, [2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0], [1.8, 1.6, 1.4, 1.2, 1.0, 0.8, 0.7, 0.6], [1.0, 0.7, 0.5, 0.45, 0.4, 0.3, 0.25, 0.2])),
    el("hat", gain=0.3, dur=1500, f_lo=1500, span=2.0, chaos=0.4, t60=0.5, damp=0.5, edge=0.7, snap=2.0, click=0.0, drive=1.5),
    beater=("metal ball", 0.8, 0.8, 0.8), reverb=dict(kind="hall", time=2.5, mix=0.12, damp=0.5))
add("Foley · glass shatter", "Crack, bright fall, then tinkling fragments",
    el("hat", gain=0.5, dur=1800, f_lo=5500, span=1.8, chaos=1.0, t60=0.7, damp=0.4, edge=0.9, bloom=0.3, snap=3.5, click=0.3, click_ms=60, drive=2.5, width=1.0),
    el("hat", gain=0.3, delay=120, dur=900, f_lo=6500, span=1.4, chaos=1.0, t60=0.25, damp=0.4, edge=0.9, snap=3.0, click=0.1, click_ms=10, drive=2.0, pan=-0.4),
    el("hat", gain=0.25, delay=210, dur=700, f_lo=7500, span=1.2, chaos=1.0, t60=0.18, damp=0.4, edge=0.9, snap=3.0, click=0.1, click_ms=10, drive=2.0, pan=0.5),
    el("hat", gain=0.2, delay=330, dur=600, f_lo=6000, span=1.6, chaos=1.0, t60=0.15, damp=0.4, edge=0.9, snap=3.0, click=0.05, click_ms=10, drive=2.0, pan=0.2),
    beater=("plastic", 1.0, 0.6, 1.0), reverb=dict(kind="room", time=0.9, mix=0.1, damp=0.3))
add("Foley · steel door slam", "Heavy door in a concrete corridor: boom, latch clank, ringing leaf",
    el("osc", gain=1.0, dur=1800, f_end=32, ratio=3.0, tau_ms=30, t60=1.4, click=0.4, click_hp=300, click_ms=40, drive=2.0),
    el("hat", gain=0.5, delay=2, dur=2200, f_lo=190, span=3.2, chaos=0.8, t60=1.6, damp=0.9, edge=0.3, bloom=0.5, snap=2.0, click=0.0, drive=2.2, width=0.7),
    el("metal", gain=0.45, delay=60, dur=500, f_end=240, ratio=1.0, tau_ms=2, t60=0.25, warp=0.2, lo=1500, hi=9000, drive=2.0),
    beater=("felt", 0.7, 0.6, 0.6), reverb=dict(kind="hall", time=3.2, mix=0.22, damp=0.45))
add("Foley · chain drop", "Chain falling onto steel: staggered clanks of random pitch",
    *[el("metal", gain=0.35 - 0.02 * i, delay=d, dur=450, f_end=f, ratio=1.0, tau_ms=2, t60=0.28, warp=0.4, lo=1000 + 80 * i, hi=8000, drive=2.0, pan=(-0.5 if i % 2 else 0.5))
      for i, (d, f) in enumerate([(0, 230), (38, 190), (71, 260), (96, 210), (118, 300), (136, 240), (151, 280), (163, 320)])],
    beater=("plastic", 0.9, 0.4, 1.0), reverb=dict(kind="room", time=1.0, mix=0.12, damp=0.4))
add("Foley · rusty hinge", "Slow metallic squeal: a chaotic FM wobble on a plate",
    el("fm4", gain=0.4, attack=60.0, dur=1800, f_end=520, ratio=1.0, tau_ms=300, t60=1.5, algo=3, r2=2.41, r3=3.17, r4=0.5, i2=3.0, i3=2.0, i4=2.5, d2=900, d3=500, d4=700, fb=0.6, click=0.0, drive=3.0),
    el("hat", gain=0.4, attack=40.0, dur=1800, f_lo=900, span=2.0, chaos=1.0, t60=1.4, damp=0.3, edge=0.6, bloom=1.0, snap=0.0, click=0.2, click_ms=200, drive=2.5),
    master=0.5, reverb=dict(kind="room", time=1.2, mix=0.15, damp=0.4))
add("Foley · boiler tank", "Steel tank hit from inside: very low plate modes, long boom, no brightness",
    el("duffing", gain=0.9, dur=3200, f0=44, zeta=0.015, nl=25, drive=2.0),
    el("hat", gain=0.7, dur=3200, f_lo=95, span=2.6, chaos=0.7, t60=2.6, damp=0.5, edge=0.1, bloom=0.8, snap=0.5, click=0.0, drive=2.0, width=0.8),
    el("reson", gain=0.5, dur=3000, **reson(78, FRAME, [3.0, 2.8, 2.5, 2.2, 1.9, 1.5, 1.1, 0.8], [1.0, 0.8, 0.7, 0.6, 0.5, 0.4, 0.3, 0.25])),
    beater=("felt", 0.3, 0.5, 0.5), master=0.55, reverb=dict(kind="hall", time=4.0, mix=0.25, damp=0.6))
add("Foley · bowed saw", "Musical saw bent into S-curve: pitched glassy partials, slow swell",
    el("reson", gain=0.7, attack=5.0, dur=3200, **reson(520, [2.0, 3.01, 4.02, 5.04, 6.08, 7.15, 8.3], [2.5, 2.0, 1.6, 1.3, 1.0, 0.8, 0.6, 0.5], [1.0, 0.45, 0.3, 0.2, 0.15, 0.1, 0.08, 0.06])),
    el("fm", gain=0.15, attack=300.0, dur=3000, f_end=520, ratio=1.0, tau_ms=2, t60=2.5, mod_ratio=1.003, index=1.5, index_ms=800, fb=0.0, drive=1.0),
    beater=("brush", 0.5, 0.6, 0.8), reverb=dict(kind="hall", time=3.0, mix=0.2, damp=0.4))
add("Foley · bouncing ball", "Steel ball bouncing to rest: gaps shrink geometrically, each bounce rings",
    el("rattle", gain=0.7, dur=2500, rate=5, accel=0.78, jitter=0.0, f_lo=900, f_span=0.3, hit_t60=0.08, amp_var=0.0, t60=1.6, drive=1.5),
    el("osc", gain=0.3, dur=1500, f_end=80, ratio=1.0, tau_ms=2, t60=0.4, click=0.0, drive=1.0),
    beater=("metal ball", 0.8, 0.3, 1.0), reverb=dict(kind="room", time=0.9, mix=0.12, damp=0.4))
add("Foley · gravel pour", "Dense random pebbles that thin out",
    el("rattle", gain=0.5, dur=2500, rate=260, accel=1.003, jitter=1.0, f_lo=1500, f_span=2.5, hit_t60=0.012, amp_var=0.9, t60=1.4, drive=2.0, width=1.0),
    reverb=dict(kind="room", time=0.8, mix=0.08, damp=0.4))
add("Foley · rattling can", "A can rolling on its edge: a slow irregular rattle",
    el("rattle", gain=0.6, dur=3000, rate=22, accel=0.99, jitter=0.7, f_lo=700, f_span=1.2, hit_t60=0.09, amp_var=0.6, t60=2.2, drive=2.0),
    el("hat", gain=0.3, dur=2500, f_lo=500, span=2.0, chaos=0.9, t60=0.9, damp=0.6, edge=0.4, bloom=0.2, snap=1.0, click=0.0, drive=1.6),
    beater=("plastic", 0.5, 0.3, 1.0), reverb=dict(kind="room", time=1.0, mix=0.1, damp=0.4))
add("Foley · coin spin", "Coin settling on a table: accelerating chatter that ends in a buzz",
    el("rattle", gain=0.6, dur=2500, rate=9, accel=0.84, jitter=0.0, f_lo=2400, f_span=0.15, hit_t60=0.05, amp_var=0.2, t60=1.8, drive=1.8),
    reverb=dict(kind="room", time=0.6, mix=0.08, damp=0.4))
add("Foley · chain on concrete", "Heavy chain dragged: dense clanks of different links",
    el("rattle", gain=0.5, dur=2500, rate=48, accel=1.0, jitter=0.9, f_lo=500, f_span=2.2, hit_t60=0.07, amp_var=0.7, t60=1.6, drive=2.5, width=0.8),
    el("metal", gain=0.15, dur=2000, f_end=160, ratio=1.0, tau_ms=2, t60=0.9, warp=0.5, lo=700, hi=6000, drive=2.0),
    reverb=dict(kind="hall", time=2.2, mix=0.15, damp=0.5))
add("Foley · steam release", "Pressure venting: a swelling high noise hiss with a metallic whistle edge",
    el("osc", gain=0.5, attack=5.0, dur=2500, f_end=50, ratio=1.0, tau_ms=2, t60=0.05, click=0.6, click_hp=6000, click_ms=1200, drive=1.2, width=1.0),
    el("hat", gain=0.3, attack=200.0, dur=2500, f_lo=6000, span=1.5, chaos=1.0, t60=1.5, damp=0.2, edge=0.9, bloom=1.0, click=0.3, click_ms=900, drive=1.8, width=1.0),
    master=0.5, reverb=dict(kind="room", time=1.5, mix=0.18, damp=0.3))

# ---- hybrid stacks: several methods in one voice ----------------------------------------------
group("Hybrid stacks")
add("Stack · FM skin + Duffing body", "FM attack, nonlinear spring body, shell ring",
    el("fm", gain=0.5, dur=150, f_end=200, ratio=2.0, tau_ms=4, t60=0.1, mod_ratio=2.76, index=5.0, index_ms=12, fb=0.2, drive=1.8),
    el("duffing", dur=700, f0=55, zeta=0.03, nl=30, drive=1.5),
    el("reson", gain=0.3, dur=500, **SHELL), beater=("plastic", 0.5, 0.3, 1.0))
add("Stack · chirp + skin + sub", "Dispersion chirp, membrane modes and a late sub",
    el("dispersion", gain=0.6, dur=150, pulse_ms=0.4, sections=80, t60=0.15, tail_level=0.0, drive=2.0),
    el("modal", gain=0.5, dur=600, **modal(100, MEMB, [0.4, 0.3, 0.25, 0.2, 0.15, 0.1], [1, 0.6, 0.5, 0.4, 0.3, 0.2], glide=0.1, click=0.0)),
    el("osc", gain=0.9, delay=6, attack=2.0, f_end=42, ratio=1.6, tau_ms=20, t60=1.0, click=0.0, drive=1.0))
add("Stack · cycle body + FM ring", "Harmonic-shaped dive with a bell ring after it",
    el("cycle", dur=700, f_start=320, f_end=48, tau_cycles=7, t60=0.6, click=0.15, drive=2.0),
    el("fm", gain=0.25, delay=10, attack=3.0, dur=1200, f_end=380, ratio=1.0, tau_ms=10, t60=1.2, mod_ratio=3.5, index=2.0, index_ms=250, fb=0.0, drive=1.0))
add("Stack · four-way", "Click osc, Duffing thump, membrane, FM grit: one of each",
    el("osc", gain=0.4, dur=40, f_end=300, ratio=1.0, tau_ms=2, t60=0.05, click=0.6, click_hp=4000),
    el("duffing", gain=0.8, delay=1, dur=500, f0=65, zeta=0.05, nl=20, drive=1.8),
    el("modal", gain=0.35, delay=1, dur=500, **modal(130, MEMB, [0.3, 0.25, 0.2, 0.15, 0.1, 0.08], [0.7, 0.5, 0.4, 0.3, 0.2, 0.1], glide=0.06, click=0.0)),
    el("fm", gain=0.3, delay=2, dur=300, f_end=55, ratio=3.0, tau_ms=8, t60=0.3, mod_ratio=0.5, index=4.0, index_ms=40, fb=0.3, drive=3.0))
add("Stack · resonant FM tom", "FM tom whose strike also rings a resonator bank and skin",
    el("fm", dur=800, f_end=120, ratio=2.0, tau_ms=18, t60=0.6, mod_ratio=1.0, index=1.5, index_ms=60, fb=0.0, drive=1.5),
    el("modal", gain=0.4, dur=700, **modal(120, MEMB, [0.5, 0.35, 0.3, 0.25, 0.2, 0.15], [1, 0.6, 0.5, 0.4, 0.3, 0.2], glide=0.1, click=0.0)),
    el("reson", gain=0.3, dur=600, **SHELL), beater=("wood stick", 0.5, 0.4, 1.0))
add("Stack · chirp-in Duffing", "Allpass chirp leads into a Duffing glide inside a cavity",
    el("dispersion", gain=0.7, dur=200, pulse_ms=1.0, sections=130, a0=-0.95, a1=-0.7, t60=0.2, tail_level=0.0, drive=1.5),
    el("duffing", delay=3, dur=900, f0=48, zeta=0.02, nl=50, drive=1.4),
    el("reson", gain=0.4, dur=1200, **reson(60, [2.0, 3.1, 4.2, 5.3, 6.4, 7.5, 8.6], [0.9, 0.6, 0.45, 0.3, 0.2, 0.15, 0.1, 0.08], [1.0, 0.5, 0.35, 0.25, 0.15, 0.1, 0.08, 0.05])),
    beater=("felt", 0.5, 0.1, 1.0), master=0.6)
add("Stack · industrial", "Gabber body, FM noise layer and a struck metal plate",
    el("osc", dur=700, f_end=48, ratio=4.5, tau_ms=12, t60=0.6, click=0.2, drive=6.0),
    el("fm", gain=0.25, dur=250, f_end=800, ratio=1.0, tau_ms=2, t60=0.2, mod_ratio=7.3, index=12.0, index_ms=200, fb=1.0, drive=3.0),
    el("reson", gain=0.3, dur=900, **reson(520, [2.76, 5.4, 8.93, 1.59, 4.1, 6.7, 10.4], [0.8, 0.7, 0.6, 0.5, 0.4, 0.3, 0.25, 0.2], [1.0, 0.8, 0.6, 0.5, 0.45, 0.35, 0.3, 0.2])),
    beater=("metal ball", 0.6, 0.3, 1.0), master=0.5)
add("Stack · wood + bell + sub", "Wood block knock, FM bell partials, sub underneath",
    el("modal", dur=300, **modal(180, [1.9, 3.1, 4.2, 4.8, 5.0], [0.12, 0.09, 0.07, 0.05, 0.04, 0.03], [1, 0.8, 0.6, 0.5, 0.3, 0.2], glide=0.0, click=0.0)),
    el("fm", gain=0.3, dur=1500, f_end=360, ratio=1.0, tau_ms=5, t60=1.4, mod_ratio=3.5, index=2.5, index_ms=400, fb=0.0, drive=1.0),
    el("osc", gain=0.7, dur=1000, f_end=45, ratio=2.0, tau_ms=15, t60=0.8, click=0.0, drive=1.0),
    beater=("wood stick", 0.5, 0.3, 1.0))

# ---- Inspired · Dudzic minimal -----------------------------------
group("Inspired · Dudzic minimal")
add("Dudzic · dry tick kick", "Short, dry, almost pitchless kick: a tuned tick with a soft body",
    el("osc", dur=220, f_end=62, ratio=2.2, tau_ms=12, t60=0.16, click=0.35, click_hp=3500, click_ms=2.5, drive=1.1), master=0.65, reverb={"kind": "off"})
add("Dudzic · tuned thud", "Round mid-low thud at a fixed pitch, as in a sparse minimal loop",
    el("osc", dur=380, f_end=55, ratio=1.5, tau_ms=28, t60=0.28, click=0.15, click_hp=2500, click_ms=3, drive=1.15), master=0.65, reverb={"kind": "off"})
add("Dudzic · rubber pluck", "Pitch-bent rubbery pluck with a quick fall",
    el("fm", dur=300, f_end=70, ratio=3.0, tau_ms=14, t60=0.22, mod_ratio=1.0, index=2.5, index_ms=10, fb=0.0, click=0.1, click_ms=3, drive=1.3), master=0.6, reverb={"kind": "off"})
add("Dudzic · click clave", "Tiny woody click with a metallic edge",
    el("metal", dur=90, f_end=900, ratio=1.0, tau_ms=2, t60=0.05, warp=0.2, lo=800, hi=5000, click=0.4, click_ms=2, drive=1.3),
    el("osc", gain=0.5, dur=80, f_end=680, ratio=1.2, tau_ms=4, t60=0.06, click=0.3, click_hp=4000, click_ms=1.5, drive=1.1), master=0.55, reverb={"kind": "off"})
add("Dudzic · muted conga", "Hand-damped low conga with a short tail",
    el("duffing", dur=260, f0=150, zeta=0.05, nl=25, click=0.15, click_hp=2500, click_ms=3, drive=1.2),
    el("osc", gain=0.4, dur=120, f_end=210, ratio=1.6, tau_ms=8, t60=0.1, click=0.2, click_hp=3000, click_ms=2, drive=1.1), master=0.6)
add("Dudzic · dub chord stab hit", "Soft pitched hit that sits in a dub chord rhythm",
    el("fm", dur=500, f_end=196, ratio=1.05, tau_ms=40, t60=0.4, mod_ratio=2.0, index=1.2, index_ms=80, fb=0.0, click=0.0, click_ms=3, drive=1.2), master=0.6)
add("Dudzic · pin drop hat", "Very short bright tick used as a closed hat",
    el("hat", dur=70, f_lo=5200, span=2.2, chaos=0.7, t60=0.05, damp=0.9, edge=0.2, bloom=0.1, snap=1.0, click=0.2, click_ms=2, drive=1.8), master=0.5, reverb={"kind": "off"})
add("Dudzic · soft shaker", "Quiet noisy shaker-like hat with a soft attack",
    el("hat", dur=200, f_lo=4200, span=1.8, chaos=0.9, t60=0.14, damp=0.7, edge=0.1, bloom=0.4, snap=0.2, click=0.0, click_ms=3, drive=1.5), master=0.5, reverb={"kind": "off"})
add("Dudzic · rim tick", "Dry rim shot, narrow and bright",
    el("metal", dur=70, f_end=1500, ratio=1.0, tau_ms=2, t60=0.04, warp=0.35, lo=1500, hi=7000, click=0.5, click_ms=1.5, drive=1.6),
    el("osc", gain=0.6, dur=60, f_end=420, ratio=2.0, tau_ms=3, t60=0.05, click=0.2, click_hp=5000, click_ms=1.5, drive=1.2), master=0.55, reverb={"kind": "off"})
add("Dudzic · hollow box", "Hollow wooden box tone, short and dry",
    el("duffing", dur=340, f0=110, zeta=0.03, nl=15, click=0.1, click_hp=2500, click_ms=3, drive=1.2),
    el("reson", gain=0.3, dur=200, f0=110, r1=1.9, r2=3.1, r3=4.4, r4=1.0, r5=0.6, r6=0.4, r7=0.3, t0=1.0, t1=0.8, t2=0.5, t3=0.4, t4=0.3, t5=0.25, t6=0.2, t7=0.18, g0=0.15, g1=0.12, g2=0.1, g3=0.08, g4=0.07, g5=0.06, g6=0.05, g7=0.04), master=0.6)
add("Dudzic · low blip", "Sub-heavy blip with almost no tail",
    el("osc", dur=300, f_end=42, ratio=1.4, tau_ms=35, t60=0.22, click=0.05, click_hp=1500, click_ms=3, drive=1.0), master=0.7, reverb={"kind": "off"})
add("Dudzic · cold FM tom", "Cold, digital tom with a small FM bite",
    el("fm", dur=420, f_end=105, ratio=2.2, tau_ms=30, t60=0.35, mod_ratio=1.41, index=3.0, index_ms=25, fb=0.0, click=0.1, click_ms=3, drive=1.4), master=0.6)
add("Dudzic · glassy ping", "Short glassy ping, tuned high",
    el("fm", dur=260, f_end=1100, ratio=1.0, tau_ms=10, t60=0.2, mod_ratio=3.5, index=2.0, index_ms=20, fb=0.0, click=0.0, click_ms=2, drive=1.2), master=0.45)
add("Dudzic · dust hat", "Open-ish dusty hat with a medium decay",
    el("hat", dur=420, f_lo=3800, span=2.6, chaos=0.8, t60=0.28, damp=0.55, edge=0.35, bloom=0.5, snap=0.6, click=0.1, click_ms=3, drive=2.0), master=0.5)
add("Dudzic · sub tick", "A sub body under a very short click: minimal pulse",
    el("osc", dur=320, f_end=48, ratio=1.3, tau_ms=30, t60=0.25, click=0.0, click_hp=1500, click_ms=3, drive=1.0),
    el("osc", gain=0.4, dur=40, f_end=900, ratio=1.0, tau_ms=2, t60=0.03, click=0.6, click_hp=6000, click_ms=1.2, drive=1.2), master=0.7, reverb={"kind": "off"})
add("Dudzic · off-grid blip", "Slightly detuned blip with a small bend, for offbeat accents",
    el("fm", dur=260, f_end=310, ratio=1.35, tau_ms=18, t60=0.2, mod_ratio=1.5, index=1.5, index_ms=30, fb=0.0, click=0.05, click_ms=3, drive=1.2), master=0.6)

# ---- Inspired · Landstrumm raw -----------------------------------
group("Inspired · Landstrumm raw")
add("Landstrumm · raw acid kick", "Punchy kick with a gritty, driven body",
    el("osc", dur=450, shape=("asym", 0.35), f_end=52, ratio=4.5, tau_ms=14, t60=0.4, click=0.3, click_hp=3000, click_ms=3, drive=3.5), master=0.55, reverb={"kind": "off"})
add("Landstrumm · squelch zap", "Resonant, squelchy downward zap with high FM index",
    el("fm", dur=500, shape=("fold", 0.2), f_end=120, ratio=6.0, tau_ms=60, t60=0.5, mod_ratio=2.0, index=6.0, index_ms=120, fb=0.35, click=0.0, click_ms=3, drive=2.5), master=0.5, reverb={"kind": "off"})
add("Landstrumm · wobbly bass hit", "Bass note with a wobble from feedback FM",
    el("fm", dur=700, f_end=55, ratio=1.1, tau_ms=90, t60=0.8, mod_ratio=0.5, index=3.5, index_ms=200, fb=0.3, click=0.0, click_ms=3, drive=2.0), master=0.55, reverb={"kind": "off"})
add("Landstrumm · filthy stab", "Short harsh stab with a bit-crushed top",
    el("fm", dur=380, shape=("crush", 0.4), f_end=220, ratio=1.2, tau_ms=30, t60=0.35, mod_ratio=1.41, index=4.5, index_ms=40, fb=0.6, click=0.1, click_ms=3, drive=3.0), master=0.5, reverb={"kind": "off"})
add("Landstrumm · pitch drop kick", "Fast pitch dive from high to low with a long sine tail",
    el("osc", dur=600, f_end=45, ratio=9.0, tau_ms=9, t60=0.6, click=0.2, click_hp=3500, click_ms=2.5, drive=2.0), master=0.6, reverb={"kind": "off"})
add("Landstrumm · gritty snare", "Noise-driven snare-like hit with a short shell tone",
    el("hat", dur=260, f_lo=2100, span=2.8, chaos=0.95, t60=0.22, damp=0.35, edge=0.5, bloom=0.2, snap=0.9, click=0.4, click_ms=2, drive=3.0),
    el("osc", gain=0.8, dur=160, f_end=185, ratio=2.0, tau_ms=10, t60=0.12, click=0.0, click_hp=3000, click_ms=2, drive=1.8), master=0.5)
add("Landstrumm · rave hoover", "Broken, detuned stab with fast pitch bend",
    el("fm", dur=900, shape=("fold", 0.25), f_end=165, ratio=2.2, tau_ms=120, t60=1.2, mod_ratio=1.5, index=5.0, index_ms=300, fb=0.5, click=0.0, click_ms=3, drive=2.5), master=0.45)
add("Landstrumm · dirty sub", "Overdriven sub that distorts the second harmonic",
    el("osc", dur=800, shape=("asym", 0.4), f_end=40, ratio=1.5, tau_ms=60, t60=0.7, click=0.0, click_hp=1500, click_ms=3, drive=5.0), master=0.5, reverb={"kind": "off"})
add("Landstrumm · broken clap", "Rough clap-like burst, noisy and short",
    el("hat", dur=180, f_lo=1500, span=3.0, chaos=1.0, t60=0.12, damp=0.25, edge=0.5, bloom=0.1, snap=1.0, click=0.3, click_ms=3, drive=3.5),
    el("hat", gain=0.7, delay=14, dur=160, f_lo=1500, span=3.0, chaos=1.0, t60=0.1, damp=0.25, edge=0.5, bloom=0.1, snap=1.0, click=0.0, click_ms=3, drive=3.5), master=0.5)
add("Landstrumm · acid ping", "Resonant ping with a quick pitch slide, like a plucked acid note",
    el("fm", dur=360, f_end=330, ratio=3.5, tau_ms=25, t60=0.3, mod_ratio=1.0, index=2.5, index_ms=15, fb=0.2, click=0.0, click_ms=2, drive=2.0), master=0.5, reverb={"kind": "off"})
add("Landstrumm · metal tom", "Tom with a nasty metallic ring",
    el("osc", dur=420, f_end=95, ratio=2.5, tau_ms=20, t60=0.4, click=0.2, click_hp=3000, click_ms=3, drive=1.6),
    el("metal", gain=0.4, dur=220, f_end=420, ratio=1.0, tau_ms=4, t60=0.18, warp=0.5, lo=300, hi=3000, click=0.0, click_ms=3, drive=2.0), master=0.55)
add("Landstrumm · bleep cannon", "High-to-low bleep with a hard click",
    el("osc", dur=380, f_end=110, ratio=12.0, tau_ms=6, t60=0.3, click=0.4, click_hp=4000, click_ms=2, drive=1.8), master=0.5, reverb={"kind": "off"})
add("Landstrumm · crushed hat", "Hat bitcrushed into a harsh fizz",
    el("hat", dur=130, shape=("decimate", 0.5), f_lo=6000, span=2.0, chaos=0.9, t60=0.1, damp=0.8, edge=0.3, bloom=0.1, snap=0.9, click=0.0, click_ms=3, drive=3.0), master=0.45, reverb={"kind": "off"})
add("Landstrumm · rubber bass", "Soft, slapped rubber bass thump",
    el("duffing", dur=500, f0=68, zeta=0.04, nl=40, click=0.25, click_hp=2500, click_ms=3, drive=2.0), master=0.6)
add("Landstrumm · sweep stab", "Rising-feel stab with a slow FM sweep",
    el("fm", dur=700, f_end=260, ratio=0.8, tau_ms=150, t60=0.9, mod_ratio=3.0, index=5.0, index_ms=250, fb=0.4, click=0.0, click_ms=3, drive=2.2), master=0.5)
add("Landstrumm · scrap kick", "Kick with scrapy FM noise riding on top",
    el("osc", dur=420, f_end=50, ratio=5.0, tau_ms=12, t60=0.35, click=0.2, click_hp=3000, click_ms=3, drive=2.5),
    el("fm", gain=0.4, dur=90, f_end=180, ratio=2.0, tau_ms=10, t60=0.1, mod_ratio=7.0, index=6.0, index_ms=10, fb=0.7, click=0.0, click_ms=2, drive=3.0), master=0.55, reverb={"kind": "off"})
add("Landstrumm · gate stab", "Chord-like stab cut short as if by a gate",
    el("fm", dur=210, f_end=147, ratio=1.5, tau_ms=40, t60=0.25, mod_ratio=2.0, index=2.0, index_ms=60, fb=0.2, click=0.0, click_ms=2, drive=1.6),
    el("fm", gain=0.7, dur=210, f_end=220, ratio=1.5, tau_ms=40, t60=0.25, mod_ratio=2.0, index=2.0, index_ms=60, fb=0.2, click=0.0, click_ms=2, drive=1.6), master=0.5, reverb={"kind": "off"})

# ---- Inspired · Surgeon industrial -------------------------------
group("Inspired · Surgeon industrial")
add("Surgeon · hard punch kick", "Short, hard kick with a pitch-dive punch and a clipped tail",
    el("osc", dur=360, shape=("fold", 0.25), f_end=48, ratio=7.0, tau_ms=10, t60=0.3, click=0.4, click_hp=3500, click_ms=2.5, drive=3.0), master=0.5, reverb={"kind": "off"})
add("Surgeon · folded sub", "Long sub folded into odd harmonics",
    el("osc", dur=1200, shape=("fold", 0.5), f_end=36, ratio=2.0, tau_ms=80, t60=1.2, click=0.0, click_hp=1500, click_ms=3, drive=3.5), master=0.45, reverb={"kind": "off"})
add("Surgeon · machine stamp", "Mechanical press thud with a dull metallic clank",
    el("osc", dur=700, f_end=40, ratio=3.0, tau_ms=30, t60=0.6, click=0.2, click_hp=2000, click_ms=3, drive=2.5),
    el("metal", gain=0.5, dur=450, f_end=130, ratio=1.2, tau_ms=6, t60=0.35, warp=0.6, lo=200, hi=2500, click=0.2, click_ms=3, drive=2.5), master=0.5)
add("Surgeon · concrete clank", "Heavy, dull clank like steel on concrete",
    el("metal", dur=800, f_end=180, ratio=1.0, tau_ms=10, t60=0.5, warp=0.7, lo=250, hi=3500, click=0.3, click_ms=3, drive=2.5),
    el("osc", gain=0.7, dur=400, f_end=55, ratio=2.0, tau_ms=25, t60=0.3, click=0.0, click_hp=2000, click_ms=3, drive=2.0), master=0.5)
add("Surgeon · noise burst", "Hard noise burst, like a closed industrial hat",
    el("hat", dur=180, f_lo=3000, span=3.5, chaos=1.0, t60=0.12, damp=0.4, edge=0.6, bloom=0.1, snap=1.0, click=0.3, click_ms=3, drive=3.5), master=0.45, reverb={"kind": "off"})
add("Surgeon · rotor hat", "Open hat with a rotating, metallic edge",
    el("hat", dur=700, f_lo=4200, span=3.0, chaos=0.7, t60=0.5, damp=0.35, edge=0.5, bloom=0.4, snap=0.8, click=0.0, click_ms=3, drive=2.5), master=0.45)
add("Surgeon · pipe hit", "Steel pipe hit with a long ring",
    el("metal", dur=1400, f_end=310, ratio=1.0, tau_ms=25, t60=0.9, warp=0.4, lo=400, hi=4000, click=0.3, click_ms=2, drive=2.0),
    el("reson", gain=0.3, dur=1200, f0=310, r1=2.4, r2=4.1, r3=5.7, r4=1.0, r5=0.8, r6=0.5, r7=0.4, t0=1.0, t1=0.8, t2=0.6, t3=0.4, t4=0.3, t5=0.25, t6=0.2, t7=0.18, g0=0.15, g1=0.12, g2=0.1, g3=0.08, g4=0.07, g5=0.06, g6=0.05, g7=0.04), master=0.5)
add("Surgeon · drone tom", "Low tom with a long resonant drone",
    el("duffing", dur=1400, shape=("asym", 0.25), f0=75, zeta=0.012, nl=60, click=0.2, click_hp=2500, click_ms=3, drive=2.5), master=0.5)
add("Surgeon · wall kick", "Wide, long kick with a distorted tail, for a wall-of-sound low end",
    el("osc", dur=900, shape=("fold", 0.35), f_end=44, ratio=5.0, tau_ms=18, t60=0.9, click=0.2, click_hp=3000, click_ms=3, drive=4.0),
    el("duffing", gain=0.5, dur=800, f0=55, zeta=0.02, nl=50, click=0.0, click_hp=2500, click_ms=3, drive=3.0), master=0.45, reverb={"kind": "off"})
add("Surgeon · rail clang", "Piercing clang with an inharmonic ring",
    el("metal", dur=1000, f_end=520, ratio=1.0, tau_ms=18, t60=0.7, warp=0.8, lo=600, hi=6000, click=0.4, click_ms=2, drive=2.5), master=0.45)
add("Surgeon · static snap", "Short static snap used as a snare replacement",
    el("hat", dur=220, f_lo=2500, span=3.5, chaos=1.0, t60=0.16, damp=0.3, edge=0.7, bloom=0.1, snap=1.0, click=0.5, click_ms=2, drive=4.0),
    el("osc", gain=0.6, dur=140, f_end=210, ratio=2.5, tau_ms=8, t60=0.1, click=0.0, click_hp=3000, click_ms=2, drive=2.2), master=0.45, reverb={"kind": "off"})
add("Surgeon · compressor kick", "Boomy kick that sounds squashed, with a flat decay",
    el("osc", dur=700, shape=("asym", 0.3), f_end=50, ratio=3.5, tau_ms=20, t60=0.7, click=0.1, click_hp=3000, click_ms=3, drive=3.0), master=0.5, reverb={"kind": "off"})
add("Surgeon · bolt gun", "Sharp impact with a falling metallic tail",
    el("fm", dur=500, f_end=90, ratio=10.0, tau_ms=8, t60=0.4, mod_ratio=3.0, index=6.0, index_ms=20, fb=0.5, click=0.4, click_ms=2, drive=3.5),
    el("metal", gain=0.4, dur=300, f_end=350, ratio=1.0, tau_ms=5, t60=0.3, warp=0.6, lo=300, hi=5000, click=0.2, click_ms=2, drive=2.5), master=0.45, reverb={"kind": "off"})
add("Surgeon · boiler thump", "Hollow, resonant thump from a big metal tank",
    el("duffing", dur=1000, f0=62, zeta=0.02, nl=35, click=0.2, click_hp=2500, click_ms=3, drive=2.2),
    el("reson", gain=0.35, dur=900, f0=62, r1=2.1, r2=3.3, r3=4.9, r4=1.0, r5=0.7, r6=0.5, r7=0.4, t0=1.0, t1=0.8, t2=0.6, t3=0.4, t4=0.3, t5=0.25, t6=0.2, t7=0.18, g0=0.15, g1=0.12, g2=0.1, g3=0.08, g4=0.07, g5=0.06, g6=0.05, g7=0.04), master=0.5)
add("Surgeon · fold perc", "Short percussive hit with heavy wavefolding",
    el("fm", dur=240, shape=("fold", 0.6), f_end=240, ratio=2.0, tau_ms=16, t60=0.2, mod_ratio=1.41, index=4.0, index_ms=25, fb=0.4, click=0.2, click_ms=2, drive=2.5), master=0.45, reverb={"kind": "off"})
add("Surgeon · tape hiss hat", "Long hissing hat with a slow decay",
    el("hat", dur=1200, f_lo=5000, span=2.0, chaos=1.0, t60=0.8, damp=0.3, edge=0.4, bloom=0.6, snap=0.5, click=0.0, click_ms=3, drive=2.0), master=0.4)
add("Surgeon · dead room tom", "Dead, damp tom with only a short ring",
    el("osc", dur=300, f_end=88, ratio=2.2, tau_ms=18, t60=0.22, click=0.15, click_hp=3000, click_ms=3, drive=1.8),
    el("duffing", gain=0.4, dur=240, f0=95, zeta=0.05, nl=30, click=0.0, click_hp=2500, click_ms=3, drive=1.5), master=0.55, reverb={"kind": "off"})

out = root / "web/public/presets.json"
out.write_text(json.dumps(dict(version=1, presets=P), indent=1))
print(len(P), "presets ->", out)
