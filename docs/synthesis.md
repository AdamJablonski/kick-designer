# Kick & Percussion Synthesis — Research Notes

Scope: synthesis methods for **kick drums** and **pitched/hand percussion** (conga, timpani,
taiko, darbuka), including classic electronic designs (TR-808, TR-909 and relatives) and
hybrid approaches. The aim is to pick methods that can be implemented across several
target architectures (microcontroller, DSP, desktop/plugin, browser, FPGA) and to record
their pseudo code, cost and limitations.

Related issues: #1 (this research), #2 subtractive, #3 FM, #4 spectral/modal resonators,
#5 physical modeling.

**Project constraints (decided):**

- **Target**: Raspberry Pi 4 or better (ARM Cortex-A72 or newer, 64-bit Linux, NEON SIMD).
- **Polyphony**: 16 simultaneous voices.
- **Fully synthesized**: no recorded audio. Sound comes from real-time synthesis, or from
  physical simulation **rendered in place on the Pi** (outside the audio thread) and played
  back at runtime (§12.5, §12.6). No desktop rendering step.
- **Attack and body may use different methods**: the engine is **modular**, with exciter /
  attack, body and output-shaping modules combined freely per voice.
- **At most 10 elements per instrument**: each hit is built by dynamically combining
  ≤ 10 synthesized elements with per-hit parameters (§12.6), instead of choosing among many
  pre-rendered sample variants.

Sections 1–11 survey all methods, including some that these constraints rule out.
[Section 12](#12-target-platform--engine-design) applies the constraints.
[Section 13](#13-exploratory-approaches) collects untested, unconventional ideas to
prototype. [Section 14](#14-niche-synthesis-methods) covers niche synthesis methods
(wavelets, atoms, microsound, nonlinear oscillators, delay networks) as candidate element
sources.

---

## Contents

1. [Acoustics primer](#1-acoustics-primer)
2. [Shared building blocks](#2-shared-building-blocks)
3. [Method A — Subtractive / "analog" oscillator kick (909-style)](#3-method-a--subtractive--analog-oscillator-kick)
4. [Method B — Pinged resonator (808-style bridged-T)](#4-method-b--pinged-resonator-808-style)
5. [Method C — FM / phase modulation](#5-method-c--fm--phase-modulation)
6. [Method D — Modal synthesis (resonator banks)](#6-method-d--modal-synthesis)
7. [Method E — Spectral / analysis-resynthesis modal](#7-method-e--spectral--analysis-resynthesis-modal)
8. [Method F — Physical modeling](#8-method-f--physical-modeling)
9. [Method G — Hybrid approaches](#9-method-g--hybrid-approaches)
10. [Instrument recipes](#10-instrument-recipes)
11. [Architecture viability matrix](#11-architecture-viability-matrix)
12. [Target platform & engine design](#12-target-platform--engine-design)
13. [Exploratory approaches](#13-exploratory-approaches)
14. [Niche synthesis methods](#14-niche-synthesis-methods)
15. [References](#15-references)

Pseudo code uses Python-like syntax. `fs` = sample rate, `n` = sample index,
`t = n / fs`, `TAU = 2π`.

---

## 1. Acoustics primer

### 1.1 Anatomy of a drum hit

Almost every drum sound, acoustic or electronic, splits into three parts that can be
designed separately:

| Part | Time span | Content | Perceptual role |
|------|-----------|---------|-----------------|
| **Transient / click** | 0–10 ms | broadband noise, impulse, beater/hand contact | attack, "punch", cuts through the mix |
| **Body / tone** | 10–300 ms | few strong low modes, often with a **downward pitch glide** | pitch, weight |
| **Tail / resonance** | 100 ms–several s | low mode decay, shell/kettle/body resonance, room | sustain, size |

### 1.2 Ideal circular membrane

A uniform, ideally flexible membrane clamped at its rim has modes `(m, n)` (m = nodal
diameters, n = nodal circles) at frequencies proportional to the zeros of Bessel functions
`J_m`. They are **inharmonic**, which is why an untreated membrane sounds "thuddy" and has
no clear pitch:

| Mode (m,n) | (0,1) | (1,1) | (2,1) | (0,2) | (3,1) | (1,2) | (4,1) | (2,2) | (0,3) | (5,1) |
|------------|-------|-------|-------|-------|-------|-------|-------|-------|-------|-------|
| f / f01    | 1.000 | 1.594 | 2.136 | 2.296 | 2.653 | 2.918 | 3.156 | 3.501 | 3.600 | 3.652 |

Strike position decides which modes get energy:

- **Center strike**: only axisymmetric modes `(0,n)` are excited → dull, "doum"/boom.
- **Off-center strike** (≈ 1/4–1/3 of the radius from the rim): many `(m,1)` modes → fuller, more tonal.
- **Rim strike**: high-order modes dominate → bright "tek"/slap.

Amplitude of mode `(m,n)` for a point strike at radius `r` (head radius `a`) is roughly
proportional to `|J_m(k_mn · r / a)|`, where `k_mn` is the n-th zero of `J_m`.

### 1.3 Real drums deviate from the ideal

- **Air loading and enclosed air** (kettle, shell) lower the low modes and move them
  toward a near-harmonic series. Timpani are the textbook case: modes `(1,1),(2,1),(3,1),(4,1),(5,1)`
  sit near **1 : 1.5 : 2 : 2.5 : 3**, giving a clear pitch, which is heard as the missing
  fundamental one octave below `(1,1)`.
- The **(0,1)** mode radiates efficiently, so it decays very quickly in kettle drums and
  barely contributes to pitch; in kick drums it *is* the boom.
- **Tension modulation**: large displacements stretch the head, raising its tension and
  pitch. As the amplitude decays, pitch falls. This is the physical origin of the
  **downward pitch glide** that electronic kicks exaggerate.
- **Two-headed drums** (kick, taiko, toms) have coupled heads through the enclosed air,
  which splits the low modes into pairs and causes beating.
- **Helmholtz resonance**: goblet drums (darbuka, djembe) have a body cavity with an opening
  that acts as a Helmholtz resonator: `f_H = c / (2π) · sqrt(A / (V · L_eff))`. This adds a
  strong low resonance to center strokes.

### 1.4 Typical ranges

| Instrument | Fundamental / body | Pitch glide | Decay (T60) | Notes |
|------------|--------------------|-------------|-------------|-------|
| Electronic kick (808) | 45–65 Hz | small (a few Hz, first ms) | 0.2–2 s (Decay knob) | almost pure sine |
| Electronic kick (909) | 50–70 Hz | large (≈ 2–4× start ratio, fast) | 0.2–0.8 s | sine-ish + click + noise |
| Acoustic kick | 50–90 Hz | moderate | 0.2–0.6 s (damped) | beater click 2–5 kHz |
| Conga (tumba → quinto) | 180–450 Hz | small | 0.15–0.5 s | open, slap, muted, bass strokes |
| Timpani | 80–200 Hz (perceived) | small at loud dynamics | 1–5 s | near-harmonic modes |
| Taiko (ōdaiko/nagado) | 50–120 Hz | noticeable at ff | 0.8–3 s | two heads, thick hide |
| Darbuka | doum 80–150 Hz (Helmholtz + membrane); tek > 1 kHz | small | 0.1–0.5 s | doum / tek / ka strokes |

---

## 2. Shared building blocks

These primitives appear in almost every method. Implement them once.

### 2.1 Envelopes

Exponential decays sound natural and are cheap as one multiply per sample:

```python
class ExpDecay:
    # T60 = time to fall by 60 dB
    def __init__(self, t60, fs):
        self.k = 10 ** (-3.0 / (t60 * fs))   # per-sample multiplier
        self.v = 0.0
    def trigger(self, level=1.0):
        self.v = level
    def tick(self):
        out = self.v
        self.v *= self.k
        return out
```

Attack/decay (AD) with a short linear or exponential attack avoids clicks when you don't
want them. A **curve parameter** (exponent applied to a linear ramp) is a cheap way to
offer "punchy ↔ soft" decay shapes.

### 2.2 Pitch envelope (the most important kick control)

```python
# f(t) = f_end + (f_start - f_end) * exp(-t / tau)
class PitchEnv:
    def __init__(self, f_start, f_end, tau, fs):
        self.f_end = f_end
        self.delta = f_start - f_end
        self.k = exp(-1.0 / (tau * fs))
        self.d = self.delta
    def trigger(self):
        self.d = self.delta
    def tick(self):
        f = self.f_end + self.d
        self.d *= self.k
        return f
```

Rule: **integrate frequency into phase**. Never compute `sin(TAU * f(t) * t)`; that
produces a wrong (doubled) sweep and discontinuities.

```python
phase += f / fs
phase -= floor(phase)          # wrap to [0,1)
out = sin(TAU * phase)
```

Typical kick values: `f_start` 150–400 Hz, `f_end` 40–65 Hz, `tau` 5–40 ms. A second,
slower pitch envelope (`tau` 100–300 ms, depth a few Hz) adds the "808 droop".

### 2.3 Oscillators

- **Sine**: table lookup with linear interpolation (256–4096 entries) or a polynomial
  approximation. On MCUs without an FPU use a Q15/Q31 table.
- **Coupled-form / quadrature oscillator** (no table, stable in fixed point):

```python
# rotates (x, y) by angle w each sample; renormalize occasionally
c, s = cos(w), sin(w)
x, y = c*x - s*y, s*x + c*y
```

  With a pitch envelope `w` changes every sample, so `c, s` must be updated. Use a
  table or approximation for `cos/sin` of small angles. A phase accumulator plus table is
  usually simpler.

- **Triangle → sine shaper** (analog style): `y = sin(π/2 · tri)` or a cubic
  `y = 1.5·tri − 0.5·tri³`. Gives the slightly impure 909-like tone.

### 2.4 Noise

- White: xorshift32 or LCG; one per voice for decorrelation.
- Filtered noise bursts (HP/BP, 2–10 kHz, 2–20 ms) are the standard click/attack layer.

### 2.5 Filters

- **State-variable filter (TPT/ZDF form)**: stable under fast modulation and gives LP/BP/HP
  at once. Use it for tone shaping and click filtering.
- **Biquad (RBJ cookbook)**: fine for static EQ. Use direct form II transposed in float.
  In fixed point, high-Q low-frequency biquads lose precision, so prefer the SVF or
  coupled-form resonator there.

### 2.6 Resonator (two-pole, "ping" filter)

The workhorse of methods B, D and E. A complex one-pole recursion is a numerically good,
easy-to-tune damped sinusoid generator:

```python
class Resonator:
    # z[n] = p * z[n-1] + x[n],  p = r * e^{jθ}
    def __init__(self, freq, t60, fs):
        self.set(freq, t60, fs)
        self.re = self.im = 0.0
    def set(self, freq, t60, fs):
        r = 10 ** (-3.0 / (t60 * fs))
        th = TAU * freq / fs
        self.pr, self.pi = r * cos(th), r * sin(th)
    def tick(self, x):
        re = self.pr*self.re - self.pi*self.im + x
        im = self.pi*self.re + self.pr*self.im
        self.re, self.im = re, im
        return im                         # imag part = decaying sine for impulse input
```

Cost: 4 mul + 3 add per sample. Frequency and decay can be changed per sample without
blow-ups as long as `r < 1`. The real-coefficient equivalent is a biquad with poles at
`r·e^{±jθ}`: `y[n] = 2r·cos(θ)·y[n-1] − r²·y[n-2] + x[n]`.

### 2.7 Saturation / waveshaping

Kicks are almost always driven: `tanh`, soft clip `x − x³/3` (for |x| ≤ 1), or asymmetric
shaping for even harmonics. Nonlinearities create harmonics that let a 50 Hz sine be heard
on small speakers. They also **alias**. Oversample 2–4× around the shaper, or use
antiderivative antialiasing (ADAA), when drive is high or the input contains highs (click,
FM).

### 2.8 Velocity and humanisation

Map velocity to more than just amplitude:

- pitch-envelope depth (harder hit → higher start pitch, physically correct),
- click/transient level and brightness (exciter cutoff),
- decay (slightly longer at higher velocities for acoustic models),
- small random per-hit offsets: ±1–3 cents pitch, ±5% decay, noise seed. This avoids the
  "machine gun" effect without samples.

---

## 3. Method A — Subtractive / "analog" oscillator kick

Issue #2. This is the TR-909 lineage: a VCO with a fast pitch envelope, an amplitude
envelope, a separate click/noise attack, then filtering and saturation. "Subtractive" here
means *source + shaping*. The source is already almost a sine, so the filter mostly trims
the click and adds tone.

### 3.1 Signal flow

```
trigger ─┬─► PitchEnv ─► Osc (sine/tri→sine) ─► VCA(AmpEnv) ─┐
         ├─► Click (pulse + HP noise burst) ─► VCA(fast) ────┼─► Mix ─► Drive ─► Tone LPF ─► out
         └─► (optional) Sub osc / 2nd body osc ──────────────┘
```

### 3.2 Pseudo code

```python
class AnalogKick:
    def __init__(self, fs):
        self.fs = fs
        self.phase = 0.0
        self.pitch = PitchEnv(f_start=300, f_end=50, tau=0.012, fs=fs)
        self.amp   = ExpDecay(t60=0.5, fs=fs)
        self.click = ExpDecay(t60=0.008, fs=fs)
        self.hp    = SVF(mode='hp', cutoff=3000, q=0.7, fs=fs)
        self.tone  = SVF(mode='lp', cutoff=4000, q=0.5, fs=fs)
        self.drive = 2.0

    def trigger(self, velocity):
        self.phase = 0.0            # phase reset → consistent attack (0 = zero crossing)
        self.pitch.trigger()
        self.amp.trigger(velocity)
        self.click.trigger(velocity)

    def tick(self):
        f = self.pitch.tick()
        self.phase = (self.phase + f / self.fs) % 1.0
        body = sin(TAU * self.phase) * self.amp.tick()
        clk  = self.hp.tick(white_noise()) * self.click.tick()
        x = body + 0.3 * clk
        x = tanh(self.drive * x) / tanh(self.drive)
        return self.tone.tick(x)
```

### 3.3 Design notes

- **Phase reset to 0** gives a clean start. Starting at 90° (cosine) gives a hard initial
  step, an intentional "knock" used in many hardcore/techno kicks.
- The 909 "Attack" control mixes in a short pulse plus filtered noise. The "Tune" control
  changes the depth/decay of the pitch envelope rather than just the end pitch.
- Two pitch envelopes (fast + slow) cover most modern kick shapes: a fast drop of 4–8
  octaves in 5–20 ms, then a slow drop of a few Hz over 100–300 ms.
- **Toms/congas**: same structure with a higher end pitch (100–400 Hz), smaller sweep,
  and 1–2 extra oscillators at inharmonic ratios (e.g. 1.59, 2.14) for a membrane
  character. This turns into a small additive/modal model (see Method D).

### 3.4 Limitations

- Static spectrum: one sine body has no evolving overtones. Acoustic drums need many more
  partials (use Method D or F).
- The "machine" consistency is a feature for electronic styles, a flaw for acoustic
  emulation.
- Drive and FM-like fast pitch sweeps alias at high `f_start`. Oversample the shaper.

### 3.5 Cost

~15–30 operations per sample per voice (float). Viable everywhere, including 8-bit MCUs
with a table oscillator and fixed-point envelopes.

---

## 4. Method B — Pinged resonator (808-style)

The TR-808 bass drum has no free-running oscillator. A **bridged-T network** with
feedback sits just below self-oscillation. A trigger pulse "pings" it, and it rings at
≈ 50–60 Hz with a decay set by the Decay control (the feedback amount). A low-pass "Tone"
control shapes the output. The trigger pulse briefly loads the network, which produces a
small pitch drop and a soft transient at the start.

Digital equivalent: **an impulse-excited two-pole resonator**. The same idea gives the 808
toms/congas (bridged-T at higher frequencies) and rimshots.

### 4.1 Pseudo code

```python
class PingKick:
    def __init__(self, fs, freq=52.0, decay=0.8):
        self.fs = fs
        self.res = Resonator(freq, decay, fs)
        self.base_f, self.decay = freq, decay
        self.bend = ExpDecay(t60=0.03, fs=fs)      # short pitch bend at onset
        self.tone = OnePoleLP(cutoff=3000, fs=fs)
        self.exc = 0.0

    def trigger(self, velocity, accent=False):
        a = velocity * (1.5 if accent else 1.0)
        self.exc = a                              # impulse; or a 1-2 ms half-sine pulse
        self.bend.trigger(0.15 * a)               # +15% pitch at onset, decays fast

    def tick(self):
        f = self.base_f * (1.0 + self.bend.tick())
        self.res.set(f, self.decay, self.fs)      # cheap enough per sample; or every N samples
        y = self.res.tick(self.exc)
        self.exc = 0.0
        return self.tone.tick(soft_clip(y))
```

Exciting with a **short pulse (0.5–2 ms)** instead of a single-sample impulse controls
brightness: a longer pulse means a softer attack. Low-pass filtering the excitation does
the same.

### 4.2 Long decays and "808 bass"

Modern 808 bass patches are long-decay versions (several seconds) with a pitch glide and
heavy saturation. Use Method A with a long decay, or this resonator with
`decay` up to 5 s plus a slow pitch envelope. They play as tuned bass notes, so map MIDI
note to `base_f`.

### 4.3 Limitations

- Changing frequency while ringing slightly changes amplitude in some resonator forms. The
  complex one-pole above does not, which is one reason to prefer it.
- A pure two-pole has no click of its own; any attack has to come from the exciter.
- A linear resonator cannot reproduce the 808's nonlinear behavior at very high accent
  levels. Add a soft clipper inside the feedback loop for a closer match, at the cost of
  making tuning level-dependent.

### 4.4 Cost

~10 operations per sample. Viable on every target. In fixed point, prefer the coupled form
or SVF over a direct-form biquad (a 50 Hz pole at 48 kHz sits very close to z = 1).

---

## 5. Method C — FM / phase modulation

Issue #3. A carrier sine is phase-modulated by one or more modulators. With a decaying
modulation index, the spectrum starts bright and collapses toward the carrier, the same
"bright attack → pure body" evolution that real drums have. Classic for FM toms, bells,
metallic percussion, and the "DX kick".

### 5.1 Two-operator kick / tom

```python
class FMDrum:
    def __init__(self, fs, f_c=55.0, ratio=1.0, index=6.0):
        self.fs = fs
        self.pc = self.pm = 0.0
        self.f_c, self.ratio, self.index0 = f_c, ratio, index
        self.pitch = PitchEnv(f_start=4*f_c, f_end=f_c, tau=0.015, fs=fs)
        self.amp   = ExpDecay(t60=0.6, fs=fs)
        self.ienv  = ExpDecay(t60=0.05, fs=fs)    # modulation-index envelope
        self.fb = 0.0; self.prev = 0.0

    def trigger(self, velocity):
        self.pc = self.pm = 0.0
        self.pitch.trigger(); self.amp.trigger(velocity)
        self.ienv.trigger(velocity)               # harder = brighter: physically plausible

    def tick(self):
        f = self.pitch.tick()
        self.pm = (self.pm + f * self.ratio / self.fs) % 1.0
        mod = sin(TAU * self.pm + self.fb * self.prev)  # optional modulator self-feedback
        self.prev = mod
        I = self.index0 * self.ienv.tick()
        self.pc = (self.pc + f / self.fs) % 1.0
        return sin(TAU * self.pc + I * mod) * self.amp.tick()
```

### 5.2 Useful ratios

| Ratio C:M | Result |
|-----------|--------|
| 1:1, 1:2 | harmonic, kick/bass body with "skin" at high index |
| 1:1.41, 1:1.59 | inharmonic, membrane/tom-like (1.59 ≈ mode (1,1)) |
| 1:2.14, 1:3.5 | metallic, conga slap, cowbell, rim |
| feedback > 1 | noise-like, used for snare/click layers |

Several modulators in parallel at membrane ratios (1.59, 2.14, 2.30) approximate a membrane
more convincingly than a single high-index pair.

### 5.3 Limitations

- Sidebands from a high index plus high carrier frequency, and especially operator
  feedback, **alias**. For kicks (low carrier) this is rarely a problem; for metallic hits
  above ~1 kHz use 2× oversampling or limit the index.
- Not intuitive. Exposing "brightness" (index), "inharmonicity" (ratio preset) and
  "brightness decay" (index env) is better than raw operator parameters.
- Mode decays are not independent: every sideband shares the carrier's amplitude
  envelope, unlike real membranes where high modes die first. The index envelope partly
  imitates this.

### 5.4 Cost

~20–40 operations per sample per 2-op voice. Viable everywhere. FM is ideal for FPGA and
fixed-point (phase accumulators + one sine table, no division).

---

## 6. Method D — Modal synthesis

Issue #4. Model the instrument as a **bank of independent damped resonators**, one per
vibrational mode, each with its own frequency, decay and gain, driven by an exciter.
This is the most flexible and scalable approach for acoustic-style percussion. It covers
congas, timpani, taiko and darbuka well, and also does kicks.

### 6.1 Structure

```
Exciter (impulse / mallet pulse / noise burst / sample)
   │
   ├─► Resonator(f1, T1, g1) ─┐
   ├─► Resonator(f2, T2, g2) ─┤
   ├─► ...                    ├─► Σ ─► (body filter) ─► Drive ─► out
   └─► Resonator(fN, TN, gN) ─┘
```

### 6.2 Pseudo code

```python
class ModalDrum:
    def __init__(self, fs, f0, ratios, t60s, gains, max_modes=32):
        self.fs = fs
        self.modes = [Resonator(f0*r, t, fs) for r, t in zip(ratios, t60s)]
        self.base_gains = gains
        self.gains = list(gains)
        self.exciter = MalletExciter(fs)
        self.tm = ExpDecay(t60=0.1, fs=fs)            # tension-modulation energy proxy
        self.f0, self.ratios, self.t60s = f0, ratios, t60s

    def trigger(self, velocity, position=0.3, hardness=0.5):
        # position: 0 = centre, 1 = rim
        self.exciter.trigger(velocity, contact_ms=lerp(6.0, 0.5, hardness))
        self.gains = [g * strike_weight(i, position) for i, g in enumerate(self.base_gains)]
        self.tm.trigger(velocity)

    def tick(self):
        x = self.exciter.tick()
        glide = 1.0 + 0.08 * self.tm.tick() ** 2         # pitch rises with energy
        out = 0.0
        for i, m in enumerate(self.modes):
            if glide_changed_enough():                   # update every ~16-64 samples
                m.set(self.f0 * self.ratios[i] * glide, self.t60s[i], self.fs)
            out += self.gains[i] * m.tick(x)
        return out
```

Helpers:

```python
def strike_weight(i, position):
    # for membranes: |J_m(k_mn * position)| using a precomputed table per mode
    return abs(BESSEL_TABLE[i](position))

class MalletExciter:
    # half-sine force pulse; shorter contact = brighter (more high-mode energy)
    def trigger(self, velocity, contact_ms):
        self.len = max(1, int(contact_ms * 1e-3 * fs)); self.n = 0; self.a = velocity
    def tick(self):
        if self.n >= self.len: return 0.0
        y = self.a * sin(pi * self.n / self.len); self.n += 1
        return y
```

### 6.3 Choosing mode data

- **Analytical**: Bessel zero ratios (§1.2) for ideal membranes; adjusted ratios for
  kettled drums (timpani ≈ harmonic). Decays: high modes decay faster. A good default is
  `T60_i = T60_0 · (f_0 / f_i)^p` with `p` between 0.5 and 1.5 ("damping tilt").
- **Measured**: estimate from recordings (Method E). This gives the most realistic results.
- **Designed**: free ratios become a "tone color" parameter: blend from membrane ratios
  toward harmonic (timpani) or metallic (bar/plate) ratios.

### 6.4 Features for expressivity

- **Strike position** → per-mode gain (Bessel weights). Rolling position per hit
  reproduces the natural variation of hand drums.
- **Mallet hardness / hand** → exciter contact time and spectrum.
- **Muting / damping** (hand pressed on head, muted conga, damped kick) → multiply all
  T60 by a factor, more strongly on high modes. Can also be applied *during* the note
  (choke).
- **Pitch glide** (tension modulation) → shift all mode frequencies by a factor tied to the
  energy envelope.
- **Re-striking a ringing drum** → do *not* reset resonator state. Add the new
  excitation, as in a real drum. This is the main advantage over sample playback.
- **Two-headed drums** → duplicate the lowest 2–4 modes with a small detune (0.5–3%) to
  get beating/coupling.

### 6.5 Limitations

- Linear model: no mode coupling or energy transfer between modes (cymbal-like
  "shimmer build-up" is impossible; for drums this matters little).
- Cost grows linearly with the number of modes. Kicks need 2–8 modes, congas 10–20,
  timpani/taiko 20–40 for a convincing result.
- Quality depends on mode data. Hand-tuned tables take effort.
- Noise-like components (snare wires, hand slap air, cascara/shell) are not modal and need
  a separate noise layer.

### 6.6 Cost and optimisations

~7–8 operations per mode per sample → 32 modes ≈ 250 ops/sample ≈ 12 MFLOP/s per voice at
48 kHz. Optimisations:

- Vectorise across modes (SIMD: 4–16 modes per instruction). Data is structure-of-arrays.
- **Cull** modes whose amplitude falls below −90 dB, and skip modes above Nyquist.
- Update frequencies (glide) every 16–64 samples, not every sample.
- Run high modes at full rate and the lowest modes at reduced rate only if desperate; it is
  usually not worth the complexity.

---

## 7. Method E — Spectral / analysis-resynthesis modal

Also issue #4. Derive the modal parameters (frequency, decay, amplitude, phase) from a
recording, then resynthesize with the Method D resonator bank. This yields realistic
instruments without sample memory and keeps modal expressivity (re-strike, damping,
position, pitch shift without time stretch).

### 7.1 Analysis pipeline (non-real-time)

```python
def analyse_hit(x, fs, max_modes=40):
    onset = detect_onset(x)
    tail = x[onset + int(0.005*fs):]               # skip the non-modal contact transient
    # Option 1: STFT peak tracking
    S = stft(tail, win=hann(4096), hop=256)
    peaks = track_peaks(S, max_peaks=max_modes)   # partial tracks over time
    modes = []
    for track in peaks:
        f = median(track.freq)
        # fit log-magnitude vs time with a line → decay rate
        slope, intercept = linfit(track.time, 20*log10(track.mag))
        t60 = -60.0 / slope
        modes.append((f, t60, 10**(intercept/20)))
    # Option 2 (higher resolution for close modes): ESPRIT / matrix pencil
    #   on a band-limited, decimated segment for each frequency region
    transient = x[onset:onset + int(0.01*fs)] - resynth(modes, 0.01, fs)  # residual
    return modes, transient
```

- **STFT peak tracking** is simple and robust; frequency resolution limits it for closely
  spaced modes (two-headed drums, beating).
- **High-resolution methods** (ESPRIT, matrix pencil, Prony / LPC on sub-bands) separate
  close modes and estimate decays directly, but are sensitive to noise and model order.
- The **residual** (recording − modal resynthesis, first few ms) is the contact transient
  and noise. Store it as a short sample (Method G, commuted) or model it with filtered
  noise.

### 7.2 Runtime

Identical to Method D. Store per-instrument tables of `(ratio, t60, gain)` plus an
optional short residual. Store several tables per instrument (center/edge/rim, soft/hard)
and **interpolate** between them by position/velocity.

### 7.3 Sinusoidal + noise (SMS) as an alternative

Spectral Modeling Synthesis represents the sound as time-varying sinusoids plus a filtered
noise envelope. It is more general (handles pitch glides in the data) but needs per-frame
parameter streams. That is heavier on memory and less "playable" than a modal table. For
drums, modal tables are preferred. SMS is useful as an analysis step.

> **Fully-synth note:** the same analysis runs on **offline simulation renders** (§12.5)
> instead of recordings, so mode tables need no recorded audio. The residual transient
> can be kept as an offline-rendered sample, or modelled with a real-time attack module
> (§12.3).

### 7.4 Limitations

- Requires good, dry recordings (room reverb looks like extra slow modes).
- Pitch glide in the recording smears peaks. Analyse the post-glide region, then model the
  glide parametrically.
- Analysis is non-real-time (desktop, or a background thread on the Pi as in §12.6); the
  output tables run anywhere Method D does.

---

## 8. Method F — Physical modeling

Issue #5. Simulate the vibrating system itself. This gives the most natural expressive
behavior (position, damping, re-strike, nonlinear pitch glide, coupling) at the highest
cost and development effort.

### 8.1 Karplus–Strong drum variant (cheapest)

The original Karplus–Strong paper includes a "drum" variant: a delay-line loop with an
averaging filter where the sign of each output sample is randomly flipped with probability
`b`. `b = 0.5` gives a noisy, drum-like decay. Pitch is only loosely defined.

```python
def ks_drum_tick(dl, b=0.5, decay=0.996):
    y = 0.5 * (dl.read(N) + dl.read(N + 1)) * decay
    if random() < b: y = -y
    dl.write(y)
    return y
# init: fill delay line with noise (or a filtered burst) at trigger
```

Cheap (5–10 ops/sample + N words of memory), fine for snare/tom-like noise drums and
lo-fi percussion. It cannot reproduce membrane modes, so it is unsuitable for timpani or
convincing congas.

### 8.2 Digital waveguide mesh (2D)

A grid of scattering junctions connected by unit delays propagates waves across a 2D
surface. For a rectilinear mesh, each junction does:

```python
# per junction J with 4 neighbours, lossless:
p_J = 0.5 * (in_N + in_E + in_S + in_W)          # 2/N * sum, N = 4
out_dir = p_J - in_dir                           # for each direction
# boundary: reflect with -1 (clamped) times a loss factor
```

- Pros: physically intuitive. Strike position, boundary shape and damping fall out
  naturally.
- Cons: **dispersion** (wave speed depends on direction and frequency) detunes high modes.
  Triangular/interpolated meshes reduce it at higher cost. Cost is ∝ number of junctions:
  a 40×40 mesh ≈ 1,600 junctions × ~10 ops × 48 kHz ≈ 0.8 GFLOP/s per voice. Mode
  frequencies are hard to control exactly; tuning a specific pitch requires scaling the grid
  or sample rate.

### 8.3 Finite-difference (FDTD) membrane

Discretise the damped wave equation with a frequency-dependent loss term:

`u_tt = c² ∇²u − 2σ₀ u_t + 2σ₁ ∇²u_t`

Explicit scheme on a grid with spacing `h`, time step `k = 1/fs`, Courant number
`λ = c·k/h ≤ 1/√2`:

```python
# u, u1, u2 = current, previous, before-previous grids (N x N)
for each interior point (i, j):
    lap  = u1[i+1,j] + u1[i-1,j] + u1[i,j+1] + u1[i,j-1] - 4*u1[i,j]
    lap2 = u2[i+1,j] + u2[i-1,j] + u2[i,j+1] + u2[i,j-1] - 4*u2[i,j]
    u[i,j] = ( 2*u1[i,j] - (1 - s0*k)*u2[i,j]
               + lam**2 * lap
               + (2*s1*k/h**2) * (lap - lap2) ) / (1 + s0*k)
# boundary: u = 0 on the rim (mask for circular shape)
# excitation: add force from mallet model at strike point
# output: read u at a pickup point (or sum a weighted region) + highpass
rotate(u, u1, u2)
```

- Pros: most accurate. Supports **nonlinear membranes** (Berger / von Kármán models →
  real tension-modulation glide and mode coupling), **air coupling** (kettle, shell,
  second head), and arbitrary shapes. This is the research state of the art for timpani and
  large drums.
- Cons: very expensive (a 64×64 grid at 48 kHz ≈ 1.5–3 GFLOP/s per voice, more with air
  models), stability constraints, numerical dispersion, and hard to tune to an exact pitch.
  Realistic for desktop with SIMD/multithreading or GPU. Not viable on MCUs.

### 8.4 Nonlinear mallet / hand contact

A Hertzian contact model replaces the fixed exciter pulse and makes brightness respond
physically to velocity and hardness:

```python
# mallet mass M, position xm, velocity vm; membrane displacement at strike point us
compression = max(0.0, xm - us)
F = K * compression ** alpha          # alpha ≈ 1.5 (hard) to 2.5–3 (felt)
vm -= (F / M) / fs
xm += vm / fs
# feed F into the membrane model (modal: as resonator input; FDTD: at strike point)
```

Works with modal models too (feedback from the modal displacement at the strike point).
This needs care with stability (implicit or small-step integration).

### 8.5 Banded waveguides

A banded waveguide is one delay loop per mode, each with a bandpass filter. It is between
modal and waveguide in cost and better at sustained/bowed excitation. For struck drums it
offers little over modal synthesis.

### 8.6 Tension-modulation glide (cheap approximation)

Usable in Methods A, D and F without solving a nonlinear PDE:

```python
E = energy_follower.tick(out**2)          # smoothed squared output (or modal energy sum)
glide = 1.0 + k_tm * E                    # k_tm per instrument; taiko/tom > timpani > conga
f_i = f_i0 * glide
```

### 8.7 Limitations summary

- High development effort and tuning difficulty. Parameters are physical (tension, density,
  damping), not musical (pitch, decay). Provide a mapping layer.
- CPU scales with surface area (FDTD/mesh) rather than with the number of audible modes.
- Most of the perceptual benefit for drums can be had with modal synthesis plus a good
  exciter, nonlinear glide approximation and coupled-mode detuning.

---

## 9. Method G — Hybrid approaches

Combine methods so each layer does what it is best at.

> Under the project constraints (§12), the samples in 9.1–9.3 must come from **offline
> simulation** (§12.5), not recordings. Real-time synthesized attack modules remain the
> alternative.

### 9.1 Transient sample + synthesized body *(transient from offline simulation, §12.5)*

The most common commercial approach for electronic kicks.

```python
out = sample_player(click_sample, velocity)        # 5-30 ms beater/click/noise
    + analog_kick_body(...)                        # Method A or B
# align: body phase reset at sample onset; crossfade body in over 1-3 ms
```

Small memory (a few KB per transient), fully tunable body, realistic attack.

### 9.2 Exciter → resonator (sample-excited modal / waveguide) *(simulated or real-time exciter)*

Use a short recorded or synthesized excitation (hand slap, stick, felt mallet, even a
kick's click) as the input to a modal bank (Method D/E). The exciter supplies
realistic contact texture; the resonator supplies tunable, re-strikable body.

### 9.3 Commuted synthesis *(body IR from offline simulation, §12.5)*

For linear systems the body/shell response commutes with the membrane: convolve the
excitation with the body impulse response **offline** and store the result as the
excitation table. At runtime you only run the membrane/modal part. This captures complex
shell/kettle resonances at zero runtime cost.

### 9.4 Modal body + noise layer

Modal for the tonal part plus filtered-noise bursts for non-modal components: snare wires,
hand "slap" air, darbuka "ka" snaps, beater rattle.

### 9.5 Layered kick ("sub + body + click")

Production-standard kick: three layers with independent envelopes and crossover filters:

| Layer | Method | Range |
|-------|--------|-------|
| Sub | sine, slow pitch env, long decay (Method A/B) | 30–80 Hz |
| Body/punch | sine/FM/modal, fast pitch env, short decay | 80–400 Hz |
| Click | noise burst / sample / FM high index | 1–10 kHz |

### 9.6 Wavetable / single-cycle morph

A wavetable oscillator whose table position is swept by an envelope, used as the body
oscillator in Method A. It provides evolving harmonics cheaply. Good on MCUs with flash
but little CPU.

---

## 10. Instrument recipes

Parameters are starting points for 48 kHz.

### 10.1 TR-808-style kick (Method B, or A with tiny sweep)

- Resonator 45–60 Hz, T60 0.3–3 s (Decay).
- Excitation: 1 ms pulse; onset bend +10–20% decaying in ~20 ms.
- Tone: 1-pole LP 400 Hz–5 kHz on output, mixed with a little of the excitation.
- Soft clip, mild, more with Accent.

### 10.2 TR-909-style kick (Method A)

- Triangle→sine shaped osc, end pitch 50–65 Hz, start ≈ 3–5× end, τ 5–15 ms.
- Amp decay 0.2–0.8 s.
- Attack: 1 ms pulse + HP noise (≈ 3–8 kHz) burst, 5–15 ms.
- Output drive moderate.

### 10.3 Modern techno / hardstyle kicks

- Method A with cosine-phase start, double pitch envelope, heavy drive (oversampled),
  post-drive EQ. Hardstyle: distorted body with a sustained tuned tail (play as notes).

### 10.4 Acoustic kick

- Modal (D): 4–8 modes. Lowest pair detuned (two heads), ratios ≈ 1, 1.02, 1.6, 2.2, 2.9…
  T60 0.2–0.5 s with strong damping tilt.
- Hertz mallet (α ≈ 2.5 felt, 1.5 plastic beater) or 1–3 ms half-sine pulse + 2–5 kHz
  click sample.
- Tension-modulation glide 3–8%.

### 10.5 Conga / tumbadora (Method D/E)

- f0: quinto ~350–450 Hz, conga ~250–330 Hz, tumba ~180–250 Hz.
- 12–20 membrane modes, ratios slightly compressed from ideal Bessel values.
  Measured data (Method E) is strongly preferred.
- Strokes:
  - **Open** — strike position ~0.8 (near edge), medium contact (1–2 ms), full T60
    (0.3–0.5 s for low modes).
  - **Muted** — same with T60 × 0.2.
  - **Slap** — position 0.85–0.95, very short contact (≤ 0.5 ms), high modes emphasised,
    T60 × 0.3, plus a band-passed noise "crack" at 2–5 kHz.
  - **Bass (heel/palm)** — position ~0, long contact (5–8 ms) → mostly (0,1) and low body
    resonance (~100–150 Hz shell mode).
- Random ±10% position per hit.

### 10.6 Timpani (Method D/E, or F at desktop)

- Near-harmonic `(m,1)` series: ratios to (1,1) ≈ 1.00, 1.50, 1.98, 2.44, 2.94 (tune
  these toward exact 1:1.5:2:2.5:3 for a "clean" instrument).
- (0,1) mode at ≈ 0.6–0.8 × (1,1) with **very short** T60 (≈ 0.1–0.3 s); most other modes
  T60 1–5 s.
- Strike position ~0.2–0.3 of radius from the rim (standard playing spot); felt mallet
  contact 2–5 ms (softer = longer).
- Pedal glissando: modulate all frequencies continuously. Modal handles this natively.
- Rolls: frequent re-strikes without resetting state (modal makes this sound right).

### 10.7 Taiko (Method D + F-style extras)

- Low f0 50–120 Hz, thick hide → strong damping tilt (`p` ≈ 1.2–1.5), 15–30 modes.
- Two heads: duplicate low 3–4 modes with 1–3% detune and different decays → beating,
  "bloom".
- Large tension-modulation glide at ff (5–12%), slower recovery than kick (τ 60–150 ms).
- Exciter: heavy bachi stick → 1–2 ms contact with a hard click; edge hits (*kara*)
  → separate wood click (modal wood with 3–5 high modes or a sample).
- Optional long, low-passed noise tail or short room IR for size.

### 10.8 Darbuka (Method D + Helmholtz)

- Membrane f0 ~ 250–400 Hz (thin, tight head), 10–20 modes, fast-decaying high modes.
- Helmholtz body resonator ~ 80–150 Hz (from neck geometry), excited mainly by center
  strokes.
- Strokes:
  - **Doum** — center (position ~0), 2–4 ms contact → Helmholtz + (0,n) modes,
    T60 0.3–0.6 s.
  - **Tek** — rim (position ~0.9–1.0), ≤ 0.5 ms contact, high modes + rim/shell click
    (metal/ceramic body modes 1–4 kHz), short T60.
  - **Ka** — like tek with the other hand, slightly softer/duller.
  - **Slap/pop**, **snap** — tek variants with an added band-passed noise snap.
- Couple membrane to Helmholtz: route ~10–30% of the modal (0,1) output into the Helmholtz
  resonator rather than summing them independently. This gives the characteristic doum
  "whoomp".

---

## 11. Architecture viability matrix

Targets considered:

- **8-bit / Cortex-M0** — no FPU, ~16–48 MHz (e.g. AVR, RP2040 core without FPU).
- **Cortex-M4F/M7** — single-precision FPU, 80–480 MHz (e.g. STM32F4/H7, Daisy Seed).
- **ESP32 / RISC-V MCU** — 160–240 MHz, limited FPU throughput.
- **Desktop / plugin** — x86-64/ARM64 with SIMD, multi-core (VST3/AU/CLAP).
- **Browser** — WebAudio AudioWorklet in JS or WebAssembly (SIMD available in WASM).
- **FPGA** — fixed-point, massively parallel, per-sample pipelines.

Cost per voice at 48 kHz; ✔ = comfortable, ◐ = possible with restrictions, ✘ = not viable.

| Method | Ops/sample (approx.) | Memory | 8-bit / M0 | M4F/M7 | ESP32 | Desktop | Browser | FPGA |
|--------|---------------------|--------|-----------|--------|-------|---------|---------|------|
| A Subtractive / analog | 15–40 | tiny (sine table) | ✔ (fixed-point) | ✔ (many voices) | ✔ | ✔ | ✔ | ✔ |
| B Pinged resonator | ~10 | tiny | ✔ (coupled-form, Q31 preferred) | ✔ | ✔ | ✔ | ✔ | ✔ |
| C FM / PM | 20–60 | tiny | ✔ | ✔ | ✔ | ✔ | ✔ | ✔ (ideal) |
| D Modal (8 modes) | ~70 | small | ◐ | ✔ | ✔ | ✔ | ✔ | ✔ |
| D Modal (32 modes) | ~250 | small | ✘ | ✔ (few voices; M7 ≈ 8–16) | ◐ | ✔ | ✔ (WASM SIMD) | ✔ |
| E Analysis | offline | — | runtime = D | runtime = D | runtime = D | ✔ (tooling) | ◐ | runtime = D |
| F Karplus–Strong drum | 5–10 | N samples | ✔ | ✔ | ✔ | ✔ | ✔ | ✔ |
| F Waveguide mesh 2D | ~10 × junctions | grid | ✘ | ✘ (tiny meshes only) | ✘ | ✔ | ◐ | ◐ (BRAM-limited) |
| F FDTD membrane | ~10–20 × grid points | grid × 3 | ✘ | ✘ | ✘ | ◐–✔ (SIMD/threads/GPU) | ✘ | ◐ |
| G Sample + synth | sample + A/B | KB–MB | ◐ (flash) | ✔ | ✔ | ✔ | ✔ | ◐ (external RAM) |
| Oversampled drive (2–4×) | +30–100 | small | ✘ | ✔ | ◐ | ✔ | ✔ | ✔ |

Portability notes:

- **Fixed point**: use phase accumulators (uint32), Q15/Q31 tables, coupled-form or SVF
  resonators. Avoid direct-form biquads with poles near DC. Use `r = 1 − ε` with ε ≥ 2⁻²⁰.
  Exponential envelopes as multiply-by-constant in Q31.
- **Float on desktop**: flush denormals (FTZ/DAZ) or add a tiny DC offset; long modal tails
  decaying toward zero otherwise cause CPU spikes.
- **Browser**: AudioWorklet with WASM (Rust/C++ → wasm32 + SIMD128). Pure JS is viable
  for A/B/C and small modal banks. Process 128-sample blocks.
- **FPGA**: modal banks map naturally to a time-multiplexed resonator pipeline: one
  complex-multiply unit at 100+ MHz can serve 1,000+ modes at 48 kHz.
- **Control rate**: compute envelopes/glide at block or sub-block rate (16–64 samples) on
  constrained targets. Keep pitch envelopes at audio rate for the first ~20 ms of a kick
  where the sweep is fast, or the sweep will step audibly.
- **Determinism**: same seed + same parameters → bit-identical output on a single
  architecture. Cross-architecture equality is not expected with float (fused multiply-add,
  library `sin`). Test with tolerances.

---

## 12. Target platform & engine design

### 12.1 Platform: Raspberry Pi 4 or better

| | Raspberry Pi 4 | Raspberry Pi 5 |
|---|---|---|
| CPU | 4× Cortex-A72 @ 1.5–1.8 GHz | 4× Cortex-A76 @ 2.4 GHz |
| SIMD | NEON, 4× float32 | NEON, 4× float32 (≈ 2–3× A72 throughput) |
| Audio I/O | USB audio interface or I²S DAC HAT | same |

**Design for the Pi 4. A Pi 5 then simply has headroom.**

CPU budget estimate per voice at 48 kHz, worst-case patch:

| Module | Ops/sample |
|--------|-----------:|
| Attack module (noise burst + filter, or FM burst, or mallet) | ~50 |
| Body: modal bank, 48 modes × ~8 ops | ~400 |
| Envelopes, glide, control-rate updates (amortised) | ~30 |
| Drive with 4× oversampling (polyphase up/down + shaper) | ~150 |
| Tone filter / EQ | ~30 |
| **Total** | **~660** |

That is ≈ 32 MFLOP/s per voice and ≈ 510 MFLOP/s for 16 voices. A single A72 core does
roughly 1.5 GFLOP/s in scalar code and several times that with NEON. **All 16 voices
should fit on one core** at an estimated 30–50% load, leaving other cores for UI, MIDI and
control. These are paper estimates. Benchmark early (step 1 in §12.6).

Consequences for method choice:

| Method | Status at 16 voices on Pi 4 |
|--------|-----------------------------|
| A Subtractive, B pinged resonator, C FM | ✔ trivial |
| D Modal, up to ~64 modes/voice | ✔ |
| E Analysis tooling | ✔ runs on the Pi, outside the audio thread; runtime = D |
| F Karplus–Strong drum, Hertz mallet, glide approximation | ✔ |
| F Waveguide mesh / FDTD membrane, real time | ✘ for 16 voices. A 24×24 FDTD grid is already ~0.4 GFLOP/s per voice |
| F Waveguide mesh / FDTD membrane, **rendered in place** | ✔ 2D membranes up to ~64×64 + lumped air, rendered on spare cores; playback ~10–20 ops/sample (§12.5–12.6) |
| G Hybrids with samples | ✔ when the samples are simulation renders made on the Pi; ✘ recordings |

### 12.2 Real-time setup on the Pi

- 64-bit OS (AArch64), float32 DSP throughout. No fixed-point port needed.
- Audio via ALSA directly or JACK/PipeWire; block size 64–128 frames at 48 kHz
  (1.3–2.7 ms buffer).
- Real-time hygiene: `SCHED_FIFO` audio thread, CPU governor `performance`, optionally
  `isolcpus` to pin the audio thread to a dedicated core, PREEMPT_RT kernel if xruns appear.
- Core plan: core 0 = audio thread; cores 1–3 = element renderer and analysis (§12.6) at
  normal priority, plus UI/MIDI/control. Rendering never blocks or allocates in the audio
  thread.
- No allocation, locks or I/O in the audio thread. Parameter changes go through lock-free
  queues. Voices are preallocated (16 + a few for release/steal tails).
- Enable flush-to-zero (FZ bit in AArch64 `FPCR`) to avoid denormal slowdowns in long
  modal tails.
- NEON: lay out the modal bank as structure-of-arrays and process **4 modes per
  instruction**. Compilers auto-vectorise this well (`-O3 -mcpu=cortex-a72`). Voice-level
  parallelism (4 voices per lane) is an alternative but complicates per-voice module
  choices.
- If one core is ever insufficient, split voices across two worker threads per block;
  this costs one block of latency or careful synchronisation, so keep it as a fallback.

### 12.3 Modular voice architecture

Each voice is a fixed graph of **slots**. Each slot holds one module chosen per patch:

```
                ┌──────────── direct mix (attack_level) ─────────────┐
trigger ─► ATTACK module ─┤                                         ├─► Σ ─► SHAPER ─► VCA ─► out
                          └─► excite (excite_level) ─► BODY module ─┘
                                                          ▲
   MOD sources (envelopes, pitch env, glide, velocity, random) ──┘ (modulate any parameter)
```

- **ATTACK** (transient, 0–30 ms): heard directly, and/or used as the body's excitation.
  The two gains let the same module act as a click layer (909-style), an exciter
  (modal/808-style), or both.
- **BODY**: the tonal, decaying part. It either self-generates (oscillator, FM) or rings
  from the excitation (resonator, modal, KS).
- **SHAPER**: drive (oversampled), tone filter, EQ, applied to the voice sum.
- **MOD**: shared envelopes and pitch envelopes, plus velocity and per-hit random offsets.

Module catalogue:

| Slot | Module | Method | Notes |
|------|--------|--------|-------|
| ATTACK | Impulse / half-sine pulse | §6.2 | width sets brightness |
| ATTACK | Filtered noise burst | §2.4, §3 | 909 click, slap crack, darbuka snap |
| ATTACK | FM burst (high index, fast decay) | §5 | metallic/stick clicks |
| ATTACK | Hertz mallet / hand | §8.4 | needs body displacement feedback (modal only) |
| ATTACK | Mini modal (3–6 high modes) | §6 | wood/rim/shell clicks (taiko *kara*, darbuka tek) |
| ATTACK | Simulated transient (rendered buffer) | §12.5 | FDTD render of the first 30–100 ms, rendered on the Pi |
| BODY | Analog oscillator + pitch env | §3 | 909, modern kicks, 808 bass |
| BODY | Pinged resonator | §4 | 808 kick/toms |
| BODY | FM 2-op (+feedback) | §5 | toms, electronic congas |
| BODY | Modal bank (≤ 64 modes) | §6, §7 | acoustic kick, conga, timpani, taiko, darbuka |
| BODY | Simulated hit + modal tail (`SimHandoff`) | §12.5 | sample for the onset, state-matched modal bank afterwards |
| BODY | Simulated full hit (sample) | §12.5 | simplest; loses re-strike/choke/glide control |
| BODY | Karplus–Strong drum | §8.1 | noisy/lo-fi drums |
| BODY add-on | Helmholtz resonator | §10.8 | darbuka, bass strokes |
| SHAPER | Drive (tanh/asym, 2–4× OS), SVF tone, EQ | §2.5, §2.7 | per voice |

Interface sketch:

```python
class Module:
    def prepare(self, fs, max_block): ...        # allocate here, never in process()
    def trigger(self, hit): ...                  # hit = velocity, position, hardness, random seed
    def process(self, inp, out, n): ...          # block processing, n ≤ max_block
    def set_param(self, pid, value): ...         # called between blocks from lock-free queue
    def is_silent(self) -> bool: ...             # for voice release and mode culling

class Voice:
    attack: Module; body: Module; shaper: Module
    attack_level: float; excite_level: float
    def process(self, out, n):
        self.attack.process(None, a_buf, n)
        exc = a_buf * self.excite_level
        self.body.process(exc, b_buf, n)
        mix = b_buf + a_buf * self.attack_level
        self.shaper.process(mix, out, n)
```

Notes:

- **Hertz mallet** needs per-sample feedback from body displacement. Implement it as a
  combined `MalletModal` body module rather than breaking the block interface.
- **Re-trigger**: `trigger()` on a ringing voice adds excitation without resetting the
  body state (modal/resonator bodies). Oscillator bodies may reset phase. This is a
  per-module option.
- **Voice allocation**: 16 voices. Same-note re-strike reuses its voice (drum behavior).
  Stealing picks the quietest voice, with a 2–5 ms fade.
- **Patch = module choices + parameters**. Instrument recipes in §10 become presets.
- The ATTACK/BODY slots generalise to a list of up to 10 **elements** per voice (§12.6).

### 12.4 Method choices per instrument

| Instrument | ATTACK | BODY | Extras |
|------------|--------|------|--------|
| 808 kick | half-sine pulse (excite only) | pinged resonator | onset bend, soft clip |
| 909 kick | pulse + HP noise burst (direct) | analog osc + pitch env | drive |
| Modern kick | noise/FM burst (direct) | analog osc, 2 pitch envs | heavy OS drive |
| Acoustic kick | Hertz mallet or pulse + noise click | modal 4–8 modes, detuned pair | glide 3–8% |
| Conga | pulse (contact time by stroke) + noise crack for slap | modal 12–20 | position random, mute = damping |
| Timpani | felt pulse / Hertz mallet | modal 20–40 near-harmonic | pedal glide, rolls without reset |
| Taiko | hard pulse + mini-modal wood (kara) | modal 15–30, detuned head pairs | strong glide, slow recovery |
| Darbuka | pulse; tek: pulse + mini-modal shell + noise snap | modal 10–20 + Helmholtz | doum/tek/ka presets |

For acoustic instruments (conga, timpani, taiko, darbuka, acoustic kick), any modal
ATTACK + BODY pair above can be swapped for `SimHandoff` once the in-place renderer exists
(§12.5). Electronic kicks gain little from it.

### 12.5 Simulation rendered to samples (non-real-time)

Run the expensive physical models (§8.2–8.4: FDTD membrane with nonlinear tension,
air/kettle/shell coupling, second head, Hertz mallet) **outside the audio thread**, render
the results to audio, and play them back. Rendering happens on the Pi itself (§12.6); no
desktop is required. This gets the realism of physical modeling, which is impossible in
real time for 16 voices, while playback costs almost nothing.

#### What to render

The trade-off is how much of each hit is baked:

| Option | What is rendered | Memory | Runtime expressivity |
|--------|------------------|--------|----------------------|
| **1. Full hit** | whole sound, 0.3–5 s | high | low: no re-strike interaction, choke only as fade, glide only by resampling |
| **2. Attack only + real-time body** | first 5–30 ms (contact transient) | tiny | high: body is a real-time module (§9.1 / §9.2) |
| **3. Onset render + modal tail handoff** (recommended) | first 50–150 ms, plus the modal state at the handoff point | small | high: tail is a real-time modal bank matched to the simulation |

**Option 3** puts the simulation where it matters most perceptually: the nonlinear
attack, pitch glide, mode coupling and beating, which all happen early. After ~100 ms a
drum is close to linear, which is exactly what a modal bank models well.

#### Option 3: state-matched handoff

Offline, after rendering a hit, run Method E analysis (§7) on the render around the
handoff time `t_h`. For each mode `k` estimate frequency `f_k`, T60 `T_k`, amplitude `A_k`
and phase `φ_k` at `t_h`. Store them with the onset sample.

At runtime the complex one-pole resonator (§2.6) holds exactly amplitude and phase in its
state, so the tail can start mid-flight with no excitation and no glitch:

```python
class SimHandoff(Module):
    def trigger(self, hit):
        entry = bank.lookup(hit.velocity, hit.position, hit.pitch, rr=hit.seed)
        self.sample = entry.onset             # 50-150 ms render
        self.pos = 0
        self.rate = hit.pitch_ratio           # small transposition by resampling
        self.t_h = len(entry.onset) - XFADE
        self.pending_modes = entry.modes      # (f, T60, A, phi) at t_h
        self.tail_started = False

    def tick(self):
        y = 0.0
        if self.pos < len(self.sample):
            y += interp(self.sample, self.pos) * fade_out(self.pos, self.t_h, XFADE)
        if not self.tail_started and self.pos >= self.t_h:
            for k, (f, t60, A, phi) in enumerate(self.pending_modes):
                self.modes[k].set(f * self.rate, t60, fs)
                self.modes[k].re = self.modes[k].re + A * cos(phi)   # add: keeps ringing tail
                self.modes[k].im = self.modes[k].im + A * sin(phi)   # of earlier hits
            self.tail_started = True
        tail = sum(m.tick(0.0) for m in self.modes)                   # output = imag part
        y += tail * fade_in(self.pos, self.t_h, XFADE)
        self.pos += self.rate
        return y
```

- A 5–10 ms crossfade (`XFADE`) hides the residual that the modes don't explain (noise,
  unfinished glide). Phases are computed at the crossfade start so sample and modes are
  coherent through the fade.
- **Re-strike**: the new hit's onset plays, and its mode states are *added* to the
  already-ringing bank. Linear superposition, so the nonlinear interaction between hits is
  lost, but the tail behaves correctly (no voice reset, no doubled tails).
- **Choke / mute**: damp the modal tail as in §6.4; fade the onset sample if it is still
  playing.
- **Pitch**: transpose by resampling the onset (keep within about ±2 semitones to avoid
  audible timbre/time changes) and scale the mode frequencies by the same ratio. Timpani
  pedal glides then work on the tail.

#### Render grid and memory

> The grid below is the brute-force approach and is **not used**. §12.6 replaces it with
> ≤ 10 elements rendered in place on the Pi. It is kept here for comparison.

Dimensions: velocity × strike position × (pitch) × round-robin variants. Round robins are
**genuine** variations: render with jittered strike point, mallet mass/stiffness and tiny
grid perturbations, not copies.

Example: 8 velocities × 5 positions × 4 variants = 160 renders per pitch. Timpani over two
octaves rendered every 2 semitones = 13 pitches. 16-bit mono at 48 kHz = 96 KB/s.

| Option | Length | Timpani bank (2,080 renders) |
|--------|--------|------------------------------|
| 2. Attack only | 30 ms | ≈ 6 MB |
| 3. Onset + handoff | 120 ms | ≈ 24 MB (+ mode tables, < 1 MB) |
| 1. Full hit | 4 s | ≈ 800 MB |

Options 2 and 3 fit in RAM on any Pi 4 for a whole drum kit. Option 1 is feasible on 4–8 GB
models but limits how many instruments can be loaded, so avoid it except for one-shot
special sounds.

Continuous parameters (velocity, position) fall between grid points. Crossfade the two
nearest renders. Renders of the same pitch from the same deterministic start are
phase-coherent, so crossfades don't comb-filter badly. Interpolate mode amplitudes/phases
for the tail.

#### Runtime cost

Sample playback with cubic interpolation is ~10–20 ops/sample, plus the modal tail
(≤ 64 modes). This is cheaper than a full real-time modal voice, since the onset needs no
attack module.

#### Renderer

The renderer is part of the engine and runs on the Pi (§12.6 has the details):

```
preset (physical params, JSON) ─► renderer (FDTD / mesh, NEON, spare cores)
                               ─► mode analysis (Method E)
                               ─► rendered buffers + mode tables, cached on disk
```

- Presets are the source of truth; renders are a cache keyed by a hash of physical
  parameters, seeds and renderer version, so results are **reproducible** and the
  repository stores presets, not audio.
- 2D membranes with lumped air/kettle coupling are feasible on the Pi. A full 3D air-box
  model (Bilbao & Webb) is not; use a lumped kettle/shell model instead.
- The renderer also produces mode tables for the plain modal body (no recordings needed) and
  body IRs for commuted synthesis (§9.3).

#### Limitations

- Physical parameters can't change *during* a hit; changing tension or mallet means a
  re-render, which takes seconds in the background (§12.6).
- Nonlinear interaction between overlapping hits during the onset window is lost.
- Large transpositions alter timbre and timing; render a new pitch zone rather than stretch.

### 12.6 Element-based voices (≤ 10 elements, combined per hit)

Instead of storing many variants (velocity × position × round robin), each instrument is
described by **at most 10 elements**. Every hit is a weighted, per-hit-parameterised mix of
those elements. Variation comes from *how* the elements are combined, not from extra
audio.

#### Why it works

In the linear regime a drum is a sum of modes, and the strike position only changes each
mode's amplitude (§1.2). If elements are **groups of modes plus the non-modal parts**, then
position changes are exactly representable as element gains. Velocity is mostly nonlinear
(brightness, glide), so it maps to element *parameters* (exciter blend, pitch envelope
depth, filter cutoff) rather than gains.

#### Element definition

An element is one source plus a small, fixed processing chain:

```
source ─► per-element envelope ─► SVF (cutoff/Q) ─► gain ─► (direct mix | excite other elements)
   ▲ pitch / rate      ▲ decay scale       ▲ cutoff        ▲ gain       ▲ onset offset (0–3 ms)
   └──────────── all set per hit from (velocity, position, stroke, random) ──────────────┘
```

| Source type | Typical use | Ops/sample |
|-------------|-------------|-----------:|
| Modal group (2–12 modes, real time) | membrane low/mid/high modes, shell, head-B pair | 20–100 |
| Oscillator + pitch env (§3) | electronic kick body, sub | ~20 |
| FM pair (§5) | metallic clicks, electronic toms | ~30 |
| Noise burst + filter | slap crack, snap, rattle, air | ~25 |
| Rendered buffer (simulated on the Pi, §12.6) | contact transients; optionally any element frozen to audio | ~25 |
| Helmholtz / single resonator | darbuka body, bass strokes | ~10 |

Rule: **sample elements only for short, non-tonal transients**. Tonal parts are real-time
modal/osc elements, so one element set covers the whole pitch range and keeps re-strike,
choke and glide control. Pitched instruments with a wide range (timpani) may need 2–3 pitch
zones of transient elements.

#### Per-hit parameter mapping

Each element parameter is a function of the hit:

```python
# hit = (velocity v, position p, stroke s, random seed)
class ParamMap:
    table: float[NV][NP]     # e.g. 8 velocities x 5 positions: analytical, hand-set, or fitted on the Pi
    spread: float            # std dev of per-hit random variation (fitted from variants)
    def eval(self, hit, rng):
        return bilinear(self.table, hit.v, hit.p) + self.spread * rng.gauss()

class Element:
    source; env; svf
    maps: dict[str, ParamMap]   # gain, pitch, decay_scale, cutoff, onset_offset, excite_gain
    def trigger(self, hit, rng):
        prm = {k: m.eval(hit, rng) for k, m in self.maps.items()}
        self.gain = prm['gain']
        self.source.trigger(hit, pitch=prm['pitch'], decay_scale=prm['decay_scale'],
                            delay=prm['onset_offset'])
        self.svf.set_cutoff(prm['cutoff'])

class ElementVoice(Module):           # replaces fixed ATTACK/BODY slots
    elements: list[Element]           # len <= 10
    def trigger(self, hit):
        rng = Rng(hit.seed)
        for e in self.elements: e.trigger(hit, rng)
    def process(self, out, n):
        out[:] = 0
        for e in self.elements:       # exciter elements first (routing order fixed at load)
            e.process(n)
            out += e.direct_out
            for target, g in e.routes: target.excite(e.out * g)
        self.shaper.process(out, out, n)
```

- **Round robins without samples**: per-hit random offsets on gain, pitch (± a few cents),
  decay, cutoff and onset offset (± 0.2–1 ms, which changes how elements phase-interact).
  The size of the variation is the `spread` measured from simulated variants.
- **Strokes** (open/slap/mute/bass, doum/tek/ka) are extra table dimensions or separate
  table sets over the *same* elements.
- Mapping tables are tiny: 10 elements × ~6 params × 40 grid points ≈ 2,400 floats per
  instrument.

#### Rendering elements in place (on the Pi)

Only ≤ 10 elements per instrument exist, and most are short, so the Pi can render them
itself in the background on cores 1–3 (§12.2). No desktop tool and no asset build step.

Each element has a mode:

- **live**: synthesized per sample in the audio thread (modal group, oscillator, FM, noise).
  Keeps re-strike, choke and glide control.
- **rendered**: simulated once (FDTD membrane + mallet, or any live element "frozen" with
  expensive settings such as 200 modes or 8× oversampled drive) into a buffer, then played
  back. Cheapest at runtime and allows models too heavy for real time.

```python
class ElementRenderer:                 # runs on worker threads, never in the audio thread
    def request(self, instrument, element, params):
        key = hash(params, element.seed, RENDERER_VERSION)
        if cache.has(key):
            return publish(element, cache.load(key))
        job_queue.push(Job(key, element, params))   # newest request wins (edits in flight)

    def worker(self):
        while job := job_queue.pop():
            buf = simulate(job.element, job.params)  # FDTD / frozen live chain, float32
            buf = trim_and_fade(buf, threshold_db=-90)
            cache.store(job.key, buf)                # SD/SSD, survives reboots
            publish(job.element, buf)

def publish(element, buf):
    element.pending_buffer.store(buf)   # atomic pointer swap; audio thread picks it up
                                        # at the next hit; old buffer freed by a worker
```

- While a render is pending, the element keeps playing its previous buffer, or a live
  approximation (e.g. its modal group). Editing is never silent.
- Renders are cached, so boot and patch load read buffers from disk instead of simulating.

Render-time estimate (Pi 4, to be benchmarked): a 64×64 FDTD membrane is ~60k ops per
sample ≈ 3 GFLOP per second of audio. At an assumed 2–4 GFLOP/s per A72 core with NEON,
that is roughly 1 s of compute per second of audio per core.

| Job | Audio rendered | Time on 3 cores (est.) |
|-----|----------------|------------------------|
| 10 transient elements × 100 ms | 1 s | ≈ 0.3–0.5 s |
| 10 elements × 2 s (everything rendered) | 20 s | ≈ 5–10 s |
| Reduced fitting grid, 3 × 3 hits × 0.3 s | 2.7 s | ≈ 1 s (+ optimisation) |

Memory, float32: worst case 10 elements × 2 s ≈ 3.8 MB per instrument. A 16-instrument kit
stays under ~60 MB, and typical (mostly transient) sets are well under 1 MB.

#### Mapping tables without a big render grid

Because elements are rendered in place, the parameter maps should mostly come from rules
rather than a large fit:

- **Position** → mode-group gains from Bessel weights (§1.2), computed directly.
- **Velocity** → exciter contact time / mallet stiffness, glide depth, cutoff: from the
  physical model's own parameters (render 2–3 velocity variants of transient elements and
  crossfade between them).
- **Random spread** → physically motivated jitter (strike point, contact time, a few cents).

An optional **on-device fit** refines the tables against a small reference grid
(e.g. 3 velocities × 3 positions of full-model renders) in a few seconds. The procedure
is the same as below.

#### Fitting elements to simulation (optional, on the Pi)

Using the in-place renderer, with a small grid:

1. Render a reduced grid (e.g. 3 velocities × 3 positions × strokes) of the full physical
   model as reference. These renders are temporary.
2. Choose the ≤ 10 element definitions. Start from physics (mode groups from the modal
   analysis, contact transients, noise components), refine by listening and fit error.
3. For each grid point, fit element parameters to the reference:
   - gains: linear least squares, given the other parameters;
   - pitch, decay scale, cutoff, onset offset: nonlinear optimisation (Gauss–Newton, or
     gradient descent with differentiable DSP versions of the elements);
   - loss: multi-resolution STFT magnitude loss plus a waveform term over the first
     ~20 ms, where phase matters for the attack.
4. Smooth parameters across the grid; store tables. The spread across variants of the same
   grid point becomes `spread`.
5. Extract sample elements (transients) as the residual: reference minus fitted
   real-time elements, over the first 20–100 ms, averaged or clustered to at most 2–3
   transient elements.
6. Validate: hold out grid points and variants, compare fit error and listen.

Elements can also be set **by hand** without fitting (electronic kicks, quick prototypes).
Fitting is what makes 10 elements match a detailed simulation.

#### Example element sets

| # | Taiko | Conga | 909-style kick |
|---|-------|-------|----------------|
| 1 | stick contact, hard (sample) | hand contact, soft palm (sample) | pulse click |
| 2 | stick contact, soft (sample) | hand contact, slap fingers (sample) | HP noise burst |
| 3 | low modes, head A (modal 2–3, glide) | low modes (modal 3) | osc body + pitch env |
| 4 | low modes, head B, detuned (modal 2–3) | mid modes (modal 6) | sub sine |
| 5 | mid modes (modal 8) | high modes (modal 8) | — |
| 6 | high modes (modal 10) | shell resonance (modal 2) | — |
| 7 | shell/body (modal 3) | slap crack (noise BP 2–5 kHz) | — |
| 8 | *kara* rim/wood (modal 4, or sample) | bass-stroke air (single resonator) | — |
| 9 | hide noise / rattle (noise) | — | — |
| 10 | air/room tail (low-passed noise) | — | — |

Position → weights of elements 3–6 (Bessel-like); velocity → blend of 1 vs 2, glide depth,
high-mode cutoff; mute → decay scale on modal elements.

#### Budget

- **Memory**: a few transient buffers of ≤ 100 ms per instrument (or per pitch zone)
  ≈ 20–100 KB float32, plus mapping tables. Fully rendered element sets: see above
  (≤ 3.8 MB per instrument).
- **CPU**: cap total modes per voice at 64 (§12.1). Worst case ≈ 10 elements with filters
  plus 64 modes plus OS drive ≈ 900–1,000 ops/sample per voice ≈ 0.75 GFLOP/s for 16 voices.
  That is one Pi 4 core with NEON, or two to be safe. Typical patches (4–8 elements) are well
  below this. Confirm in the step-1 benchmark.

#### Limitations

- Linear mixing cannot reproduce interactions between elements (e.g. mode coupling at ff)
  except as far as per-element parameter maps imitate them.
- Fit quality depends on the element choice. Some instruments may need all 10.
- Fitting (optional) needs an optimiser, loss and validation in the engine; keep it small
  enough to run on the Pi in seconds, or rely on rule-based maps.
- Very different strokes can pull the element set in different directions. If 10 shared
  elements fit badly, allow per-stroke element sets that share the modal elements.

### 12.7 Assumptions

- No recorded audio. Mode tables come from analytical values, hand tuning, or simulation
  renders made on the Pi (§12.5–12.6). Recordings may still be useful as a listening
  reference.
- Everything runs on the Pi: synthesis, rendering, analysis and optional fitting.
- Sample rate 48 kHz. Banks are rendered at 48 kHz; other rates need resampled banks or
  playback-rate compensation, and coefficients are recomputed at `prepare()`.
- Implementation language: **Rust** (§12.9). The renderer lives in the same codebase.

### 12.8 Roadmap

1. **Engine skeleton + benchmark**: ALSA/JACK host, voice allocator, module interface, a
   modal bank of 48 modes × 16 voices with OS drive on a Pi 4. Confirms the §12.1 budget
   before committing further.
2. **Building blocks** (§2) with unit tests: frequency accuracy, T60, stability at
   extreme parameters, no denormal slowdowns.
3. **#2 Subtractive**: analog-oscillator body, pinged-resonator body, pulse and noise-burst
   attacks. 808/909/modern kick presets.
4. **#3 FM**: FM body and FM-burst attack.
5. **#4 Modal**: modal bank body (NEON), strike position, damping/choke, glide,
   detuned head pairs, Helmholtz add-on, mini-modal attack. Conga/timpani/taiko/darbuka
   presets. Mode analysis tool (E).
6. **#5 Physical modeling, real time**: Hertz `MalletModal` body, Karplus–Strong drum body.
7. **Element voice** (§12.6): `ElementVoice` with ≤ 10 elements, parameter maps, per-hit
   random spread. Hand-set element patches first (909 kick, conga).
8. **#5 Physical modeling, rendered in place**: background renderer with job queue, cache
   and atomic buffer swap; FDTD membrane (nonlinear tension, mallet, lumped air) on cores
   1–3; "freeze" for live elements. Benchmark render times on a Pi 4. Start with one
   instrument (taiko or timpani, where simulation helps most).
9. **Optional on-device fitting** of mapping tables against a small reference grid.
   `SimHandoff` (§12.5) only if elements fall short.
10. **Exploratory track** (§13, §14), in parallel from step 5 on: one experiment at a
    time, in the order of §13.3 and §14.10.

### 12.9 Implementation in Rust

Rust is the chosen language: memory safety without a garbage collector, predictable
performance, good AArch64/NEON support, and one codebase for the real-time engine,
background renderer and tooling.

Workspace layout (proposal):

| Crate | Contents | Notes |
|-------|----------|-------|
| `kd-dsp` | building blocks (§2): envelopes, oscillators, noise, SVF, resonator, modal bank, shapers, oversampling | `#![no_std]` + `libm`, no allocation; unit tests and benchmarks |
| `kd-engine` | elements, `ElementVoice`, parameter maps, voice allocator, kit bus, preset model | allocation only in `prepare()` / load |
| `kd-render` | FDTD/mesh simulation, mode analysis (Method E), fitting, render cache, job queue | runs on worker threads |
| `kd-app` | Pi host: audio and MIDI I/O, thread setup, control/UI interface | binary |
| `kd-lab` | CLI for offline experiments (§13): render patches to WAV, A/B sets, plots | desktop or Pi |

Crates to evaluate:

| Need | Candidates |
|------|-----------|
| Audio I/O | `cpal` (ALSA, JACK backends), or `alsa` directly for tighter control |
| MIDI | `midir` |
| Lock-free queues (control → audio) | `rtrb` |
| Freeing buffers outside the audio thread | `basedrop` (deferred reclamation), `arc-swap` for buffer publish |
| Enforcing no allocation in audio thread | `assert_no_alloc` (debug builds) |
| SIMD | `std::arch::aarch64` NEON intrinsics; `wide` or `pulp` for portable SIMD; check auto-vectorisation first |
| Linear algebra (eigen for graph drums, fitting) | `nalgebra` (or `faer` for larger problems) |
| Optimisation (fitting) | `argmin` |
| Worker threads | `rayon` or plain `std::thread` + channels |
| Presets / manifests | `serde` + `serde_json` (or `ron`) |
| Thread priority | `thread-priority` (SCHED_FIFO), `core_affinity` |
| Benchmarks | `criterion`; plus on-device load measurement in the audio callback |

Real-time rules in Rust:

- The audio callback takes `&mut` engine state. No `Mutex`, no `Vec::push` (pre-sized
  storage only), no `Box::new`, no logging that allocates. Enforce with `assert_no_alloc` in
  debug builds.
- Flush-to-zero: set the FZ bit in AArch64 `FPCR` at audio-thread start (a short
  `core::arch::asm!` block), and verify it with a denormal-speed test.
- Modal banks as structure-of-arrays (`[f32; N]` per field, `N` a multiple of 4); check
  that the compiler emits NEON before writing intrinsics.
- Build natively on the Pi or cross-compile for `aarch64-unknown-linux-gnu` (`cross`).
  Release profile: `lto = "fat"`, `codegen-units = 1`, `-C target-cpu=cortex-a72`.
- CI: build and test on x86-64 and aarch64; run DSP golden-render tests with tolerances
  (§11, determinism).

## 13. Exploratory approaches

Everything in this section is **untested**. Some ideas break physics on purpose, some may
sound bad, and some may turn out to exist already under another name. They are here
because the engine (Pi, ≤ 10 elements, in-place rendering, sequencer access) makes them
cheap to try, and because a few of them may give the instrument its own identity.

Each idea has: the hypothesis, a sketch, why it might fail, and the cheapest test.

### 13.1 Experiment protocol

- Prototype in ≤ 1–2 days on top of the element engine. No new architecture for an
  experiment.
- Compare against the best conventional patch from §12 in a blind A/B (same level, same
  pattern). Keep an idea if it is preferred, **or** if it does something no conventional
  patch can, even if it is "wrong".
- Log results in this document (keep, drop, or revisit), including the failures.

### 13.2 Ideas

#### A. Graph drums: any shape as a modal instrument

**Hypothesis**: modal data does not need a circular membrane. Any graph of masses and
springs has modes, given by the eigenvectors of its Laplacian. A user-drawn shape, a grid
with holes, a tree, a ring or a random network becomes a playable drum with physically
consistent strike-position and pickup behavior.

```python
# nodes: N ≤ ~200; edges with stiffness w_ij; boundary nodes clamped (Dirichlet)
L = laplacian(nodes, edges)            # L_ii = Σ w_ij, L_ij = -w_ij
L = remove_rows_cols(L, clamped)       # fixed rim
lam, V = symmetric_eigen(L)            # Jacobi/QR; 64 nodes: milliseconds on the Pi
freqs = f0 * sqrt(lam / lam[0])
def mode_gains(strike_node, pickup_node):
    return V[strike_node, :] * V[pickup_node, :]   # standard modal coupling
# → feed (freqs, gains, T60 tilt) into modal-group elements
```

- Strike position becomes "which node", and it can move continuously by interpolating
  between nodes. Pickup position is a second, unusual control (where the "microphone"
  sits on the drum).
- Morphing the graph (edge weights) morphs the drum continuously between shapes.
- **Isospectral drums** (Gordon–Webb–Wolpert, the answer to Kac's "Can one hear the shape of
  a drum?"): two different shapes with identical mode frequencies but different mode
  shapes. Use the pair as two "strokes" with the same pitch content but different
  responses. Can listeners hear the difference? Coarse discretisations are only
  approximately isospectral, which is part of the experiment.
- **Might fail**: most random graphs sound like generic inharmonic clank. **Test**: ring,
  star, grid-with-hole and isospectral pair vs the circular membrane preset.

#### B. Learned per-hit model with memory (beyond linear superposition)

**Hypothesis**: the main weakness of the element approach is that overlapping hits just
add (§12.5–12.6). The Pi can simulate **pairs** of hits in place (hit, then a second hit
Δt later) and learn how the second hit differs from a fresh one: higher glide when the
head is still moving, damped high modes, phase-dependent cancellations.

```python
# tiny MLP evaluated once per hit (control rate), replaces/augments ParamMap tables
inputs  = [velocity, position, stroke_onehot..., rnd...,
           time_since_last_hit, energy_of_ringing_modes, last_velocity, last_position]
outputs = per-element [gain, pitch, decay_scale, cutoff, onset_offset]   # ≤ 60 values
# 2 hidden layers × 32: ~3-4k multiply-adds per hit — negligible
# training: on the Pi, background, from in-place renders of single and double hits
```

- Rolls, flams and buzz strokes become state-dependent without real-time physics.
- **Might fail**: too few training renders for a stable fit; artefacts at unseen inputs.
  **Test**: flams and rolls on taiko/timpani vs plain superposition vs a full simulation
  render of the same sequence.

#### C. Cheap nonlinear mode coupling ("bloom")

**Hypothesis**: the gong-like build-up of high partials after a hard hit (energy flowing
from low to high modes) can be faked with one quadratic coupling term between elements.
Large drums at ff (taiko, ōdaiko) have a hint of this.

```python
low_out = low_modes.process(exc)
drive = k_couple * tanh(low_out * low_out * g)      # quadratic → sum/difference frequencies
high_modes.excite(drive)                            # high group rings up with a delay
```

- Element routing already allows "excite other element", so this is one extra routing type
  (`excite_quadratic`).
- **Might fail**: sounds like distortion rather than bloom; can run away (keep `tanh` and
  a small `k_couple`). **Test**: taiko ff with and without, compared with an FDTD render
  using nonlinear tension.

#### D. Sympathetic kit: drums that hear each other

**Hypothesis**: real kits are never isolated. The kick makes the snare wires buzz and the
toms ring. A shared **kit bus** gives this with very little CPU.

```python
kit_low = lowpass(sum(voice.output for voice in voices), 300)    # one per block
for inst in instruments:
    inst.sympathetic.excite(kit_low * inst.sympathy)  # 4-8 modes per instrument, always-on
    wire_env = envelope_follower(bandpass(kit_low, inst.wire_band))
    inst.buzz.set_gain(wire_env * inst.buzz_amount)   # noise element gated by kit energy
```

- Each instrument gets one extra "listening" element outside the per-voice budget (one
  instance per instrument, not per voice).
- Tuning the drums to each other then matters, as on a real kit. That is a musical feature,
  not a bug.
- **Might fail**: mud; constant low-level ringing. **Test**: groove with and without, at
  sympathy levels of −40/−30/−20 dB.

#### E. Tempo-aware and anticipatory hits

**Hypothesis**: a drum machine knows the future, an acoustic drummer doesn't. Use it.

- **Fit-to-groove decay**: with sequencer lookahead, scale decay so the tail ends just
  before the next hit on the same voice (amount 0–100%). Long, boomy kicks on sparse
  patterns and tight kicks on busy ones, from one patch.
- **Glide-to-groove**: time the pitch drop to land on a subdivision (e.g. the pitch reaches
  `f_end` exactly on the next 16th).
- **Pre-hit swell (acausal)**: render a reversed, filtered version of the hit's resonance
  and start it *before* the beat, so it peaks exactly on the beat. This is impossible on a
  real drum and trivial with lookahead. Works only for sequenced hits; live input falls
  back to no swell.
- **Might fail**: swell smears the groove; fit-to-groove sounds like gating.
  **Test**: four-on-the-floor and broken beats, with each feature on and off.

#### F. "Wrong" physics on purpose

Physical parameters pushed past reality. Each is a one-line change in the modal or FDTD
code.

| Variant | Change | Expected character |
|---------|--------|--------------------|
| Reverse damping tilt | `T60_i` grows with frequency (`p < 0` in §6.3) | high modes outlive the boom; glassy, gong-like tail on a drum attack |
| Upward glide | tension *drops* with energy (negative `k_tm`) | pitch rises as the drum decays; uncanny, "inhaling" drum |
| Anisotropic head | different wave speed along x and y (FDTD), or split each `(m≥1)` mode pair by ε (modal) | built-in chorus/beating without a second head |
| Negative-stiffness mallet | Hertz force with inverted sign for the first ms | inverted, softer initial transient; possibly useless |
| Harmonic membrane | mode ratios forced to integers, membrane gains kept | pitched like a string, struck like a drum |
| Frozen-time mode | stop decay of one mode group while others decay (infinite T60 with a choke) | drone emerging from a hit |

**Test**: render all on the Pi in one batch and listen. Keep those that are musically
useful, even if odd.

#### G. Drums that change while being played

**Hypothesis**: real hand drums drift. Heads warm up and loosen, and players change pitch
by pressing on the head. Model the *instrument's* state, not just the hit's.

- **Slow state**: per-instrument tension that drifts with accumulated playing energy (time
  constant: minutes) and relaxes when idle. Direction and amount are parameters, and
  "reset" is a button.
- **Pressure bend** (tabla bayan / talking-drum style): a continuous controller (aftertouch,
  pressure pad) changes modal frequencies and damping of a ringing voice in real time.
- **Moving damping point** (rendered, FDTD): a "finger" sliding across the head during the
  hit. Render a few trajectories in place and use them as transient elements.
- **Every drum is unique**: per-instance random head non-uniformity (fixed seed per
  instrument instance) slightly detunes and splits modes. Two "identical" congas then
  sound like two real congas.
- **Might fail**: drift is annoying in a mix. **Test**: long jam session; whether it feels
  alive or out of tune.

#### H. Spectral consonance with the music

**Hypothesis**: drum partials can be nudged toward the current key without making the drum
sound tuned (after Sethares' work on tuning and timbre).

```python
for i, r in enumerate(mode_ratios):
    target = nearest_consonant_ratio(f0 * r, key, scale)   # from MIDI/sequencer
    r_new = lerp(r, target / f0, consonance_amount)        # 0 = physical, 1 = fully snapped
```

- Kick `f_end` follows the root note; tom/conga partials blend with the harmony.
- **Might fail**: snapped membranes sound like bells. **Test**: track in a key with
  amounts of 0, 0.3 and 1.

#### I. Inverse design: describe or perform the sound you want

**Hypothesis**: instead of turning knobs, give a target and let the on-device fitter
(§12.6) solve for element parameters.

- **Sketch target**: draw a pitch curve and an amplitude curve on the UI; fit
  oscillator/modal elements to them.
- **Descriptor target**: sliders for perceptual descriptors (boom, punch, click, length,
  tonality). These map to spectral and temporal features, and the fitter searches element
  space.
- **Vocal target**: beatbox a kick into a microphone. The audio is used **only as an
  analysis target**, never played back, so it stays within the no-recordings rule.
- **Interactive evolution**: four candidate mutations rendered in the background; the user
  picks one; repeat. Needs no target at all, only taste.
- **Might fail**: descriptor space ambiguous; fitter gets stuck. **Test**: can a user
  reach a given reference patch faster than with knobs?

#### J. Psychoacoustic playback awareness

**Hypothesis**: a kick that sounds right on a club system disappears on small speakers. A
"playback size" control could re-balance elements: on small systems the sub element
crossfades into harmonics of the same fundamental (missing-fundamental effect), keeping the
perceived pitch and weight.

- Implement as a per-patch macro over element gains and drive, not as a master effect, so
  it stays phase-coherent with the attack.
- **Might fail**: sounds thin and buzzy. **Test**: listen on phone, laptop and monitors.

#### K. Loose-skin drums: rich bass body, low radiated level

**Observation** (standard drum acoustics; to be confirmed against Fletcher & Rossing): a head
tuned very low has a low fundamental, moves a lot for a given strike, and so its tension rises
strongly with displacement (§8.6). The result is a large pitch glide, extra overtones from the
nonlinearity and a "flabby", dense low-mid body. It is also quiet, for three separable reasons:

1. **Radiation efficiency falls with frequency.** A source much smaller than the wavelength
   radiates power roughly in proportion to f² (monopole) or f⁴ (dipole). Lowering the tuning
   by an octave costs several dB of output for the same motion.
2. **A single open head is a dipole.** Front and back radiation cancel at low frequencies
   (acoustic short circuit). A shell, a second head or a port is what makes bass loud
   (§10.7, §10.8); a loose head on a shallow shell gives a lot of motion and little sound.
3. **Hearing.** At low levels the ear is far less sensitive to bass (equal-loudness
   contours), so the same body sounds thinner when quiet.

**Engine consequence**: separate *how richly the head moves* from *how much of it radiates*.
Give each element or mode group a **radiation weight** (a frequency tilt, about f² to f⁴
below a corner frequency set by head radius), and let a shell/port module (Helmholtz element)
move that corner. Then "loose, rich, quiet" and "tight, loud, thin" are two settings of the
same model, and a ported shell becomes the way to restore bass level.

**Test**: the `loose` reference in `kdeval` (FDTD, f01 = 62 Hz, strong tension modulation)
already covers the *motion*. A level-aware metric, which `prepare()` currently normalises
away, is needed for the *radiated level*: compare radiated RMS in dB against a fixed strike
force. Might fail: the radiation tilt may be better handled as a global EQ than per mode group.

### 13.3 Suggested order

Ranked by (expected payoff × uniqueness) / effort:

1. **A. Graph drums**: reuses the modal engine; adds a new instrument family and the
   isospectral experiment.
2. **E. Tempo-aware hits**: tiny effort, immediately audible, unique to a sequenced drum
   machine.
3. **F. Wrong physics batch**: an afternoon of renders; good chance of new characters.
4. **D. Sympathetic kit**: cheap, adds realism no sample kit has.
5. **C. Bloom coupling**: small change, targets a known limitation.
6. **B. Learned per-hit model with memory**: higher effort, potentially the biggest
   improvement for rolls and flams.
7. **G, H, I, J, K**: after the core engine is stable.

## 14. Niche synthesis methods

Methods rarely used for drums. Each is assessed as a possible **element source** (§12.6):
attack, body or both, cost on the Pi, and whether it runs live or rendered in place. Like
§13, all of this is untested here; §14.10 suggests which to try first.

### 14.1 Wavelet synthesis

**Idea**: build the sound directly in the wavelet domain. Wavelets have fine time
resolution at high frequencies and fine frequency resolution at low frequencies, which
matches a drum hit: a sharp high click and a long low boom. A drum hit is naturally
"sparse" in a wavelet basis.

**Scale-envelope noise** (dyadic DWT): fill each scale (octave band) with noise
coefficients under its own envelope, then run the inverse transform.

```python
# J levels (octaves), scale j covers ≈ fs/2^(j+1) .. fs/2^j
for j in 1..J:
    for k in range(len_j):                     # len_j = N / 2^j coefficients
        t = k * 2**j / fs
        c[j][k] = noise() * onset_env(t, delay_j) * exp(-t / tau_j)
y = inverse_dwt(c, wavelet='db4')              # O(N); streaming via cascaded synthesis filter banks
```

- Per-octave onset delay and decay give direct control of the "shape" of the noise: high
  bands start first and die fast, low bands start slightly later and ring. This is a
  natural drum envelope in one transform.
- Velocity → tilt of coefficient energy across scales (brightness), plus small per-scale
  delays (a "smear" control).
- **Limitations**: dyadic scales give octave frequency resolution only, so tonal bodies are
  poor. Use it for attack and noise elements, with a modal or oscillator body. The plain DWT
  is shift-variant: editing coefficients causes aliasing and "ringing" artifacts. Use the
  undecimated (stationary) DWT or the **dual-tree complex wavelet transform**, or wavelet
  packets for finer frequency splits.
- **Cost**: streaming inverse DWT ≈ 2 × filter length ops/sample (≈ 20–40 with db4–db8).
  Live or rendered.

**Wavelet-domain resynthesis** of in-place simulation renders: transform a render, keep
the largest coefficients (often < 5% for a drum), and perturb them per hit (jitter, scale
tilt). Rendered, not live.

### 14.2 Atomic decomposition (matching pursuit with damped-sinusoid atoms)

**Idea**: represent a hit as a list of time-frequency atoms. With a dictionary of
**damped sinusoids that start at time τ**, every atom is exactly a resonator triggered at
τ. The modal engine can play them as-is: "modes that start at different times".

```python
# analysis (worker thread, on simulation renders)
r = x; atoms = []
for i in range(max_atoms):                     # 50–300 atoms for a drum hit
    g, coef = best_atom(r, dictionary)          # maximise |<r, g>| over (τ, f, α, φ)
    atoms.append((g.tau, g.freq, g.damping, coef))
    r -= coef * g
# runtime: schedule atom i as a resonator started at tau_i with its amplitude/phase
```

- Captures what plain modal tables miss: late-blooming partials, the attack built from
  short atoms, glides as chains of atoms.
- Per-hit variation by jittering τ, scaling short vs long atoms by velocity.
- **Limitations**: analysis is expensive (do it in place on worker threads, limit the
  dictionary). The runtime needs a scheduler and a cap on simultaneously active atoms;
  short atoms finish quickly, so 64 active at once is usually enough.
- **Fit**: a new element source type, "atom list". Strong candidate.

### 14.3 Cycle-by-cycle synthesis

**Observation**: a kick is short in cycles. A 50 Hz kick of 0.5 s has only ~25 cycles.
Instead of an oscillator with envelopes, describe the body as a **list of individual
cycles**, each with its own period, amplitude and waveform.

```python
cycles = [(period_samples, shape_id, amp, morph), ...]   # ≈ 10–40 entries
for (P, shape, amp, morph) in cycles:
    for n in range(P):
        ph = n / P
        y = amp * lerp(table[shape](ph), table[shape + 1](ph), morph)   # shapes start/end at 0
        out(y)
```

- **Decomposing a render**: segment a simulated kick at upward zero crossings and you get
  its cycle list exactly. Then:
  - time-stretch by repeating or dropping cycles (no pitch change, no artifacts);
  - re-pitch by scaling the periods;
  - per-cycle editing ("draw" the 3rd cycle harder);
  - morph between two kicks cycle by cycle.
- Shapes can be anything per cycle: one hard, clipped first cycle, then pure sines.
- **Limitations**: only makes sense for the tonal, periodic-ish body. Inharmonic or noisy
  parts need other elements. Strictly speaking it is close to wavetable synthesis with
  per-cycle stepping, but the editing model is new for drums.
- **Cost**: ~10 ops/sample. Live.

### 14.4 Microsound: pulsar and FOF grains

**Pulsar synthesis** (Roads): a train of short "pulsarets" (one or a few cycles of a
waveform, windowed), repeated at a rate f(t). The pulse rate sets the pitch; the pulsaret
sets a **fixed formant**.

```python
rate_env = PitchEnv(f_start=180, f_end=45, tau=0.03)   # pulse rate = kick pitch
pulsaret = lambda n: sin(TAU * F_formant * n / fs) * window(n, D)   # duration D
next_pulse = 0
for n in samples:
    if n >= next_pulse:
        start_grain(pulsaret, amp=amp_env(n)); next_pulse += fs / rate_env.tick()
    out(sum_active_grains())
```

- Gives kicks whose pitch glides while a body resonance (formant) stays fixed, like a real
  shell or a talking-drum effect. The duty cycle (D vs period) is a "hollow ↔ full" control.
- **FOF grains** (Rodet's CHANT): each grain is a damped sinusoid with a smooth attack.
  These are resonators with shaped onsets, so a drum attack can be built from a few FOF
  grains with different attack times. FOFs triggered by a pulse train give formant-shaped
  buzzes and rolls.
- **Cost**: a few active grains, ~20–50 ops/sample. Live.

### 14.5 Nonlinear oscillators: the Duffing kick

**Idea**: a single nonlinear oscillator whose pitch depends on amplitude. A hardening
Duffing oscillator

`x'' + 2ζω₀ x' + ω₀² x + β x³ = F(t)`

oscillates faster at large amplitude (approximately `ω ≈ ω₀ · sqrt(1 + ¾ β A² / ω₀²)`).
Hit it, the amplitude decays, and **the pitch falls by itself**. This is the same mechanism
as tension modulation in a real membrane, so the kick pitch envelope comes out of the
physics, with no envelope at all.

```python
# semi-implicit (symplectic) Euler at fs (or 2x oversampled); ω0·dt ≪ 1 for kicks
def tick(F):
    a = F - 2*zeta*w0*v - w0*w0*x - beta*x*x*x
    v += a * dt
    x += v * dt
    return x
# trigger: v += velocity * k   → harder hit = higher start pitch, automatically
```

- Velocity naturally changes both start pitch and brightness (the cubic term adds odd
  harmonics at high amplitude).
- Variants: softening spring (β < 0: pitch *rises* as it decays, cf. §13.2 F),
  amplitude-dependent damping, two coupled Duffing oscillators (two heads, energy
  exchange, beating).
- Chaotic oscillators (Chua, forced Duffing in its chaotic regime) as noisy/metallic attack
  sources.
- **Limitations**: the glide shape is set by physics (β, ζ), less freely designable than an
  envelope; numerical stability at very large amplitude (clamp, oversample). Tuning: the
  final pitch is ω₀, the start pitch depends on velocity × β.
- **Cost**: ~10 ops/sample. Live. Very cheap, and one of the most promising here.

### 14.6 Chebyshev waveshaping: self-darkening bodies

`T_n(cos θ) = cos(nθ)`, so a waveshaper `y = Σ h_n T_n(x)` driven by a full-scale sine
produces exactly harmonics with amplitudes `h_n`. At lower input amplitude `a`, the
higher-order terms shrink faster (roughly like `a^n`).

- A decaying sine through such a shaper **darkens as it decays**: bright at the hit, pure
  at the tail, with no filter envelope. The harmonic recipe at full scale is designed
  directly with `h_n`.
- **Cost**: polynomial evaluation (Horner), ~2 ops per order. Aliasing when the order
  times the pitch exceeds Nyquist; kick bodies are low, so this is rarely a problem.

### 14.7 Scanned synthesis

**Idea** (Verplank, Mathews, Shaw): a mass-spring object (ring or string of 64–256 masses)
evolves slowly, at control rate. Its shape is **scanned** as a wavetable at audio rate, at
any pitch.

```python
# dynamics at ~1–2 kHz control rate
for i in masses:
    f = k_c*(x[i-1] - 2*x[i] + x[i+1]) - k_0*x[i] - d*v[i]
    v[i] += f * dt_ctrl; x[i] += v[i] * dt_ctrl
# audio: wavetable = x[], read with phase accumulator at pitch f(t), interpolate between updates
# hit: add a hammer-shaped displacement/velocity at a position
```

- Pitch (scan rate) is independent of the timbre dynamics: a kick glide via the scan rate,
  while the hit visibly "wobbles" the waveform and settles.
- Any graph can be scanned, so this connects to graph drums (§13.2 A). The scan path is a
  creative parameter.
- **Cost**: tiny (dynamics at control rate). Live.

### 14.8 Noise and very short delays

Noise or clicks fed through many short delays (0.05–20 ms):

| Technique | Sketch | Use |
|-----------|--------|-----|
| **Comb resonators** | `y = x + g·LP(y[n−D])`, one per pitch, band-limited loop | grainy pitched bodies; parallel combs at membrane ratios as a modal alternative |
| **Short FDN** | 8–16 delays of 0.3–5 ms (coprime lengths), Hadamard mixing, per-line damping `g_i = 10^(−3 D_i/(T60·fs))` | dense inharmonic shells: wood, ceramic (darbuka), taiko body; a random "graph drum" made of delays |
| **Dispersion (allpass chain)** | M first-order allpasses `H(z) = (a + z⁻¹)/(1 + a·z⁻¹)`; group delay at DC is `(1−a)/(1+a)` samples per section, so `a < 0` delays lows more | a click becomes a **downward chirp**: a kick pitch drop without an oscillator ("dispersion kick"); noise becomes zaps and whooshes |
| **Velvet noise** | one ±1 impulse at a random position per segment of `Td` samples | very cheap noise; density = "grain" (hiss ↔ crackle); decaying velvet noise as a synthetic body IR for commuted synthesis |
| **Multi-tap body** | random taps 0.1–10 ms with decaying gains | small-box coloration and size control |
| **Modulated comb on noise** | feed-forward comb whose delay follows the body's pitch | noise that tracks the kick glide; snare-wire buzz gated by low-mode motion |

```python
# FDN body, N = 8 or 16
s = [d.read() for d in delays]
m = fast_hadamard(s) / sqrt(N)
for i in range(N):
    delays[i].write(lp[i].tick(m[i] * g[i]) + b[i] * x)
out = sum(c[i] * s[i] for i in range(N))

# dispersion kick: M ≈ 50–150 sections, a ≈ -0.8 .. -0.95
y = click
for sec in allpasses: y = sec.tick(y)
```

- **Cost**: comb ~4 ops, FDN(16) ~150 ops, dispersion chain ~3 ops per section
  (150–450 for 50–150 sections; render in place if needed). All fit the Pi.
- **Limitations**: FDN tuning is indirect (delay lengths set mode density, not exact
  pitches); dispersion chirps follow the allpass group-delay curve, which constrains the
  glide shape (vary `a` along the chain to design it).

### 14.9 Other niche options (brief)

- **LPC / all-pole resynthesis**: time-varying all-pole filter (order 12–24) excited by
  noise or pulses, with coefficients from simulation renders. Interpolating reflection
  coefficients gives stable morphs between drums.
- **Spectral (IFFT) painting**: draw a spectrogram and synthesise by inverse FFT with
  overlap-add. Useful for inverse design (§13.2 I) and rendered attack elements.
- **Walsh/sequency synthesis**: square-wave (Walsh function) basis instead of sines; a
  gritty, digital character; trivially cheap.
- **Closed-form chirp partials**: additive synthesis where each partial is an analytic
  exponential chirp. Exact glides at low cost; per-partial control of glide depth.

### 14.10 Assessment and order to try

| Method | Role | Live/rendered | Pi cost | Novelty for drums | Try |
|--------|------|---------------|---------|-------------------|-----|
| Duffing kick (14.5) | body | live | very low | high | 1 |
| Dispersion kick (14.8) | attack + body | live or rendered | low–medium | high | 2 |
| Cycle-by-cycle (14.3) | body | live | very low | high | 3 |
| Atomic / matching pursuit (14.2) | both | analysis rendered, playback live | medium | medium–high | 4 |
| Wavelet scale-envelope noise (14.1) | attack, noise | live or rendered | low | medium | 5 |
| Short FDN shell (14.8) | body add-on | live | medium | medium | 6 |
| Scanned synthesis (14.7) | body | live | very low | medium | 7 |
| Pulsar / FOF (14.4) | body, rolls | live | low | medium | 8 |
| Chebyshev self-darkening (14.6) | body shaping | live | very low | low | anytime |

Each becomes a new element source type in `kd-engine` (#9) once an experiment passes the
§13.1 protocol.

## 15. References

- N. H. Fletcher, T. D. Rossing — *The Physics of Musical Instruments*, 2nd ed., Springer,
  1998 (membranes, timpani, drums: ch. 18).
- T. D. Rossing — *Science of Percussion Instruments*, World Scientific, 2000.
- K. Karplus, A. Strong — "Digital Synthesis of Plucked-String and Drum Timbres",
  *Computer Music Journal* 7(2), 1983.
- J. Chowning — "The Synthesis of Complex Audio Spectra by Means of Frequency
  Modulation", *JAES* 21(7), 1973.
- S. Van Duyne, J. O. Smith — "Physical Modeling with the 2-D Digital Waveguide Mesh",
  ICMC 1993.
- J. O. Smith — *Physical Audio Signal Processing* (online book, CCRMA) — waveguides,
  commuted synthesis, modal synthesis.
- S. Bilbao — *Numerical Sound Synthesis*, Wiley, 2009 (FDTD membranes, nonlinear plates,
  stability).
- S. Bilbao, C. Webb — "Physical Modeling of Timpani Drums in 3D on GPGPUs", *JAES*
  61(10), 2013.
- J.-M. Adrien — "The Missing Link: Modal Synthesis", in *Representations of Musical
  Signals*, MIT Press, 1991.
- X. Serra, J. O. Smith — "Spectral Modeling Synthesis", *Computer Music Journal* 14(4),
  1990.
- R. Roy, T. Kailath — "ESPRIT — Estimation of Signal Parameters via Rotational Invariance
  Techniques", *IEEE Trans. ASSP* 37(7), 1989.
- A. Chaigne, V. Doutaut — "Numerical Simulations of Xylophones" (Hertz contact model for
  mallets), *JASA* 101(1), 1997.
- K. J. Werner, J. S. Abel, J. O. Smith — "A Physically-Informed, Circuit-Bendable,
  Digital Model of the Roland TR-808 Bass Drum Circuit", DAFx 2014.
- V. Zavalishin — *The Art of VA Filter Design* (TPT/ZDF state-variable filter), 2012/2018.
- J. Parker, V. Zavalishin, E. Le Bivic — "Reducing the Aliasing of Nonlinear Waveshaping
  Using Continuous-Time Convolution" (ADAA), DAFx 2016.
- Roland TR-808 and TR-909 service notes (circuit descriptions of the bass drum voices).
- M. Kac — "Can One Hear the Shape of a Drum?", *American Mathematical Monthly* 73(4), 1966.
- C. Gordon, D. Webb, S. Wolpert — "One Cannot Hear the Shape of a Drum", *Bulletin of the
  AMS* 27(1), 1992.
- W. A. Sethares — *Tuning, Timbre, Spectrum, Scale*, 2nd ed., Springer, 2005.
- J. Engel, L. Hantrakul, C. Gu, A. Roberts — "DDSP: Differentiable Digital Signal
  Processing", ICLR 2020.
- F. R. K. Chung — *Spectral Graph Theory*, AMS, 1997.
- S. Mallat, Z. Zhang — "Matching Pursuits with Time-Frequency Dictionaries", *IEEE Trans.
  Signal Processing* 41(12), 1993.
- M. Goodwin, M. Vetterli — "Matching Pursuit and Atomic Signal Models Based on Recursive
  Filter Banks", *IEEE Trans. Signal Processing* 47(7), 1999.
- I. W. Selesnick, R. G. Baraniuk, N. G. Kingsbury — "The Dual-Tree Complex Wavelet
  Transform", *IEEE Signal Processing Magazine* 22(6), 2005.
- C. Roads — *Microsound*, MIT Press, 2001 (pulsar synthesis, granular methods).
- X. Rodet — "Time-Domain Formant-Wave-Function Synthesis", *Computer Music Journal* 8(3),
  1984.
- I. Kovacic, M. J. Brennan (eds.) — *The Duffing Equation*, Wiley, 2011.
- M. Le Brun — "Digital Waveshaping Synthesis", *JAES* 27(4), 1979.
- B. Verplank, M. Mathews, R. Shaw — "Scanned Synthesis", ICMC 2000.
- J.-M. Jot, A. Chaigne — "Digital Delay Networks for Designing Artificial Reverberators",
  AES 90th Convention, 1991.
- V. Välimäki, J. S. Abel, J. O. Smith — "Spectral Delay Filters", *JAES* 57(7/8), 2009.
- M. Karjalainen, H. Järveläinen — "Reverberation Modeling Using Velvet Noise", AES 30th
  International Conference, 2007.

## 16. Beaters and hit resonances (implemented)

The strike is modelled once and applies to every element (`crates/kd-dsp/src/beater.rs`,
Python reference `experiments/kdeval/synth/beater.py`).

- **Contact force.** A Hertzian pulse `sin(pi (k+0.5)/L)^1.5`, normalised to unit area, so every
  beater delivers the same impulse and only the spectrum differs. Contact length at hardness 0.5,
  velocity 1: felt 4 ms, wood stick 0.9 ms (plus bounces at 9 and 17 ms, weights 0.3 and 0.12),
  plastic 0.6 ms, metal ball 0.12 ms. Hardness scales it by `4^(0.5-h)`, velocity by `v^-0.2`
  (gentle hits last longer). The brush is band-limited noise (HP 1.5 kHz, LP 7 kHz) with a
  6 ms swell and a decay that lengthens as hardness drops.
- **Hit resonances (`reson`).** Eight damped two-pole resonators (f0, seven ratios, eight T60s,
  eight gains) driven by the contact force: shell, cavity, rim, sympathetic strings, plates. A
  felt beater excites fewer high modes than a metal ball because a long pulse is a low-pass.
- **Tick.** The same pulse is mixed into the output (`tick` level) as the audible contact transient.
- **Tone filter.** A two-pole low-pass over the whole voice (felt 1.8 kHz, brush 5 kHz, wood 9 kHz,
  plastic 12 kHz, metal ball 22 kHz; cutoff scales with hardness and velocity), so soft beaters dull
  every method, not only the resonators.

Checks: Rust matches Python to about 5e-11 for the deterministic beaters and 5e-10 for the resonator
bank (`crates/kd-dsp/tests/parity.rs`); engine tests assert that harder beaters, harder hardness
and higher velocity give brighter hits; the brush is checked statistically.

### 16.1 Master reverb

A mono feedback-delay-network reverb (`crates/kd-dsp/src/reverb.rs`) sits on the summed voices, before the
master gain and limiter: pre-delay, four Schroeder all-pass diffusers, eight prime-length delay lines mixed by an
orthonormal Hadamard matrix, one-pole damping in the loop. Types: room (0.8 s), **hall (4 s, the lab default,
mix 0.04 = slight)** and plate (2 s). The wet signal is normalised so a mix value sounds equally loud at any decay
time. Measured RT60 matches the setting within 8 % with damping off (`crates/kd-dsp/tests/reverb.rs`); damping
shortens the high-frequency tail. The tail keeps ringing after the voices end, and WAV/AIFF exports run long enough
to include it.

### 16.2 FM drum method (`fm`)

Two operators (`crates/kd-dsp/src/methods.rs`, Python reference `experiments/kdeval/synth/fm.py`): a carrier with
the same exponential pitch drop as `osc` (`f_end`, `ratio`, `tau_ms`, `t60`) and a sine modulator at
`mod_ratio` × the carrier frequency. The modulation index starts at `index` and decays with time constant
`index_ms`; `fb` feeds the modulator's previous output back into its own phase (0 = pure sine, 1 = noisy). With
`index = 0` the method is exactly the `osc` kick (a Python test checks this).

- 1 : 1 ratio, index 1–3, slow index decay: bass-guitar plucks (DX-style bass).
- Irrational ratios (1.41, 2.41, 2.76, 3.17) and high index: clanks, metal toms, gongs. This is the "FM-altered"
  minimal-techno palette (Christian Vogel style).
- High feedback (≈ 1) and index (≈ 12) on a high carrier: noise-like hats.

Cost: two `sin` per sample, about the same as `osc` plus one oscillator. Rust matches Python to 5e-10.

### 16.3 Master compressor

A gentle feed-forward limiting compressor sits after the master gain and before the `tanh` safety stage:
threshold −3 dBFS, 6 dB soft knee, 8 : 1, attack 0.5 ms, release 150 ms. A single hit below the knee passes
bit-for-bit unchanged. Stacked voices (chords, sequences, Aphex mode) are pulled down smoothly instead of being
squashed by `tanh` alone.

### 16.4 Element shaper

Each element has an optional waveshaper on its source, before the element gain (`crates/kd-dsp/src/shaper.rs`),
`amount` 0..1:

| kind | what it does |
|------|--------------|
| `fold` | wavefolder; pre-gain 1..8, identity while \|y\| ≤ 1 |
| `crush` | bit reduction, 16 → 2 bits |
| `decimate` | sample-and-hold, 1..32 samples (sample-rate reduction) |
| `asym` | biased `tanh`, normalised so the peak level is kept (even harmonics) |

`off` (or amount 0 for `fold`) leaves the source bit-identical.

### 16.5 4-operator FM (`fm4`)

Four sine operators on one pitch sweep (`f_end`, `ratio`, `tau_ms` as in `fm`), operator 1 at the sweep, 2..4 at
`r2..r4` times it, each with its own decay `d2..d4` and level `i2..i4` (modulation index when it modulates,
level `i/12` when it is a carrier); feedback `fb` on operator 4. `algo` picks one of eight routings:

| algo | routing |
|------|---------|
| 0 | 4 → 3 → 2 → 1 |
| 1 | (3 + 4) → 2 → 1 |
| 2 | 4 → 3 → 1, 2 → 1 |
| 3 | 2, 3, 4 → 1 |
| 4 | 2 → 1, 4 → 3 (two pairs) |
| 5 | 4 → 1, 2, 3 |
| 6 | 4 → 3, plus 1 and 2 |
| 7 | additive (all carriers) |

Python reference `experiments/kdeval/synth/fm.py` (`FM4`), parity in `spec/golden.json` for every algorithm.
Cross-element modulation (one element's output into another's phase) is not done: it would tie elements
together and break the "elements are independent and summed" rule the engine relies on.

### 16.6 Voices: choke groups, stealing, ducking

* **Choke group** (per sound, 0 = none, 1..8): a new hit fades every sounding voice of the same group by 60 dB
  over 5 ms (open / closed hat).
* **Voice stealing** when all 16 are busy: a fading (choked) voice first, then `oldest` or `quietest`
  (lowest envelope follower).
* **Ducking** (0..1): the reverb's wet signal is pulled down by an envelope follower on the dry mid signal
  (fast attack, slower release), so long tails leave the next kick's attack clean.

### 16.7 Stereo

Per-element `pan` −1..1 with a balance law (centre = full level on both sides), so a centred patch renders
exactly the mono signal on both channels. The FDN reverb returns mid (the old mono output) plus a side signal
from an orthogonal combination of its lines, so a mono reverb's sound is unchanged in the mid channel. The
compressor is stereo-linked (one gain from the louder side).

### 16.8 Denormals and CPU on the Pi

Decaying envelopes and filter states fall into denormal range long before they are inaudible, which cost
~4× CPU on x86 (and is worse on ARM without flush-to-zero). The DSP flushes them itself (`util::decay`,
`util::flush`, a 1e-20 floor; clicks stop at 1e-7; the dispersion all-pass chain is skipped once its
envelope is zero) instead of relying on FTZ/DAZ flags, so it behaves the same in WASM and on the Pi.

`kd-host` (std) reads the lab's saved patch files: `kd-render patch.json out.wav [semitones…]` renders a
note or chord, `kd-bench` runs 16 voices × 10 elements, stereo, hall reverb, per method:

| case (this x86 dev box, 48 kHz) | real-time factor |
|------|------|
| osc ×10 | 3.7 |
| fm ×10 | 2.5 |
| fm4 ×10 | 1.4 |
| modal ×10 | 1.6 |
| reson ×10 | 16.5 |

The worst case (160 `fm4` or `modal` elements at once) is the limit to check on a Pi 4: run
`cargo run --release -p kd-host --bin kd-bench` there. Real kits rarely use all 10 elements per voice.

## 17. Atonal clang (implemented: `metal`)

Question: which cheap sources give a *metallic, atonal* hit (hat, cowbell, clank) rather than a pitched
one? `experiments/clang/study.py` draws random parameters for seven recipes and scores each render
(1 s at 48 kHz) with objective figures; `--wav DIR` writes the renders for listening.

| figure | meaning |
|--------|---------|
| peaks | spectral peaks within 30 dB of the maximum (density of partials) |
| inharm | mean distance of the peaks from an integer harmonic series of the strongest one |
| dom | share of the 150 Hz – 16 kHz energy in the strongest 60 Hz band (1 = one partial = a pitch) |
| ring | 1.5–9 kHz energy late / early (does the metal keep ringing) |
| clang | min(1, peaks/12) · min(1, 2·inharm) · (1 − min(1, 3·dom)) · √ring |

Averages over 24 random draws per recipe:

| recipe | clang | peaks | inharm | dom | ring |
|--------|------:|------:|-------:|----:|-----:|
| 808 square cluster, band-passed | **0.16** | 254 | 0.24 | 0.12 | 0.29 |
| FDN shell (short, noisy) | 0.02 | 42 | 0.24 | 0.31 | 0.03 |
| noise-excited resonators | 0.02 | 9 | 0.22 | 0.39 | 0.32 |
| inharmonic 2-op FM (the `fm` method) | 0.01 | 15 | 0.24 | 0.43 | 0.13 |
| ring modulation | 0.00 | 4 | 0.18 | 0.48 | 0.31 |
| free-bar / plate ratios (`modal`) | 0.00 | 7 | 0.20 | 0.69 | 0.34 |
| stiff-string partials | 0.00 | 12 | 0.22 | 0.79 | 0.12 |

Findings:

* Only the square-wave cluster is *dense* (hundreds of peaks) and has no dominant line. Additive, modal,
  ring-mod and FM recipes give a handful of partials, one of which the ear takes as the pitch: they
  sound like bells and bars, not like noise-metal. That is useful, but it is what `modal`, `reson`
  and `fm` already cover.
* The FDN shell is second (many peaks) but rings little; it needs the longer delay lines of
  section 14.8 to be worth a method of its own. Left for later.
* The score is crude (it rewards density over taste); the ranking, not the absolute values, is the result.

### `metal` method

Six squares at the TR-808 ratios (205.3 … 800 Hz, normalised to the first), warped by
`ratio ** (1 + warp)`, summed, passed through two one-pole high-pass and two one-pole low-pass sections
(`lo`, `hi`), under one exponential decay (`t60`). `f_end` scales the whole cluster and the usual pitch
drop (`ratio`, `tau_ms`) applies. Parameters: `f_end, ratio, tau_ms, t60, warp, lo, hi, click, click_ms,
drive`. Reference: `experiments/kdeval/synth/metal.py`; Rust `Metal` in `crates/kd-dsp/src/methods.rs`,
checked against `spec/golden.json`. Presets: group "Metal cluster". The squares are naive (aliased);
the band-pass hides most of it, and the aliasing is part of the sound of the original circuit.

## 18. Industrial press, 50 t (presets)

A stamping press hit is several overlapping events, each covered by a source:

| physical event | model | why |
|----------------|-------|-----|
| ram and bed pressing the foundation | `osc` at 20-24 Hz with a slow drop (2-3 s T60) and asymmetric shaping, plus `duffing` at 30-38 Hz (zeta 0.012, high nonlinearity, fold shaper) | the "depth": most of the energy sits below 40 Hz (measured: 67 % of the energy under 40 Hz, 23 % at 40-120 Hz) and rings for seconds; the stiffening spring bends the pitch |
| steel frame and bed ringing | `reson` at 45-62 Hz with free-plate or free-beam ratios, 0.25-3.2 s decays | thick steel is inharmonic and long at the bottom |
| frame groan and sheet-metal mass | `hat` at 140-220 Hz, span 3 octaves, chaos 0.9-1.0, damp 0.8-0.9, bloom 0.7-1.0, width | a dense low cloud of plate modes that swells and darkens: the "industrial" body |
| die / tooling clank | `metal` at 70-210 Hz, warp 0.5-0.7 | dense atonal metal |
| hydraulics | long high-passed noise (`osc` click, 450-700 ms), `hat` with `bloom` 1 | valve hiss |
| the building | hall reverb 4.5-6 s, mix 0.25-0.3, and a hard "metal ball" beater with layer 0.9 | concrete space, plus the beater's 2-9 kHz ring (section 20) |

Presets (group "Industrial press"): **50 t stamp** (full chain with a second, smaller rebound 190 ms later),
**50 t blanking** (crack, then frame rebound), **hydraulic descent** (400 ms of pump drone and hiss, then a
slow contact), **forge hammer** (bright steel strike, ringing anvil). A bigger press: scale the `osc`,
`duffing` and `reson` `f0` down and the decays up. The tools: `experiments/tools/audition.py "Press"` renders
presets with `kd-render` and prints peak, time to -40 dB and the energy per band.

## 19. Dense plate source: `hat`

The `metal` cluster (section 17) is dense but static: all six squares decay together and nothing darkens.
A real hat or cymbal is a thin plate: hundreds of modes whose density grows with frequency, whose high modes
die first, and which are excited by a contact that is not a click. `hat` models exactly that
(`experiments/kdeval/synth/hat.py`, Rust `Hat`):

* 32 two-pole resonators on a log-spaced lattice of `span` octaves above `f_lo`, each moved by a deterministic
  jitter (`chaos`, integer LCG: identical in Python and Rust);
* T60 per mode = `t60 * (f_lo / f) ^ damp` (high modes die first: the sound darkens like a real plate);
* level per mode skewed by `edge` (0 = a hit on the bell: low modes; 1 = the edge: high modes);
* `bloom`: each mode swells in over up to 30 ms, higher ones later (the crash shimmer);
* `snap`: a 2 ms boost of the contact; `click`: high-passed noise (7 kHz) for the stick's air;
* the resonators are driven by the **beater's contact force** (a unit impulse without a beater): a plastic
  or metal-ball beater makes a bright hat, a felt beater a dull gong. A wood stick is too soft for a
  closed hat (its pulse is a low-pass; 98 % of the energy falls under 3 kHz), so the hat presets use
  hard plastic.

With `f_lo` 150-300 Hz, a wide `span` and a long `t60` the same source is sheet metal, garbage-can lids,
tanks, glass (high, short, `edge` 0.9). Presets: group "Hats and cymbals" (closed, pedal, half-open, open, ride,
crash, splash, soft-mallet gong, 808 + plate).

## 20. Beater influence

The beater used to touch the sound only through the contact force (resonator elements), a quiet tick and
a tone filter, so on most methods it was almost inaudible. Three additions:

* **Beater ring (`BodyRing`)**: four resonators per beater, driven by the contact force and scaled by `layer`
  (`RING_GAIN` 2). Metal ball: 2.4 / 3.9 / 6.7 / 9.4 kHz, 0.2-0.4 s; wood stick: 0.6 / 1.5 / 2.9 / 4.7 kHz, 20-70 ms;
  plastic: 1.8-7.4 kHz, 20-50 ms; felt: 90-700 Hz thud. Hardness raises the ring frequencies by `2^(h-0.5)`,
  velocity lengthens and strengthens it. A voice stays alive while the ring is audible (the cut used to
  depend on the block size; a test checks block-size independence).
* **Drive coupling**: each element's output drive is scaled by `2^(c (1.5 (hardness-0.5) + (velocity-0.8)))`
  with `c = min(1, 2 layer)`: a hard, fast strike overdrives the source more, a soft one less.
* **Hat source** driven by the contact force (above).

## 21. Weaknesses of the current methods and what to do about them

`experiments/clang/audit.py` draws random parameters inside each method's range, renders through the Rust engine
and measures peaks (richness), inharmonicity, dominance of one partial, `evolve` (spectral centroid early /
late: real objects darken, > 1.3), `beat` (3-40 Hz amplitude modulation in the late 1-8 kHz band: beating of
close modes), the share of draws still ringing at 400 ms, and noisiness (flatness at 200-500 ms). 16 draws each:

| method | peaks | inharm | dom | evolve | beat | rings | noisy | clang |
|--------|------:|-------:|----:|-------:|-----:|------:|------:|------:|
| osc | 1 | 0.02 | 0.81 | 0.24 | 0.41 | 0.44 | 0.44 | 0.00 |
| duffing | 1 | 0.02 | 0.72 | 1.26 | 0.91 | 0.31 | 0.45 | 0.00 |
| dispersion | 4 | 0.05 | 0.72 | 0.59 | - | 0.00 | 0.40 | 0.00 |
| cycle | 5 | 0.15 | 0.75 | 0.55 | 0.60 | 0.31 | 0.52 | 0.00 |
| modal | 3 | 0.15 | 0.83 | 0.41 | 0.14 | 0.75 | 0.29 | 0.00 |
| reson | 4 | 0.19 | 0.78 | 0.73 | 0.03 | 0.88 | 0.22 | 0.00 |
| fm | 56 | 0.15 | 0.58 | 2.27 | 0.51 | 0.25 | 0.33 | 0.00 |
| fm4 | 63 | 0.18 | 0.48 | 2.33 | 0.11 | 0.25 | 0.19 | 0.02 |
| metal | 322 | 0.24 | 0.14 | 0.89 | 0.07 | 0.19 | 0.37 | 0.03 |
| hat | 34 | 0.23 | 0.28 | 1.56 | 0.05 | 0.25 | 0.14 | 0.04 |
| rattle | 159 | 0.25 | 0.34 | 0.68 | 2.50 | 0.44 | 0.21 | 0.09 |

Weaknesses (from the table and from listening to what the presets do), with the improvement each suggests:

1. **Too few partials in the physical-modelling methods.** `modal` (6 modes) and `reson` (8) have 3-4 peaks and one
   dominant partial: bar/bell-like, never plate-like or "wooden-box". *Improve*: a mode-cloud option (the `hat` lattice
   with per-mode level from a physical law), or raising `N_MODES` with a smooth parametrisation (spacing law + decay
   law) instead of 22 free numbers.
2. **No beating.** `reson` (0.03), `hat` (0.05), `metal` (0.07): real plates and bells have near-degenerate mode pairs
   (a crack, an asymmetry) that beat at 1-15 Hz, which is a large part of "realistic". *Improve*: doublets: each mode
   becomes two resonators detuned by `d` Hz (`doublet` parameter), with independent decay. Cost doubles, realism gain is large.
3. **Brightness does not evolve everywhere.** `metal` (0.89) and `osc` do not darken. *Improve*: frequency-dependent decay
   in `metal` (per-oscillator band-pass sweeping down, or a decaying low-pass cutoff); an exponential `tone_decay` on `osc`.
4. **Every hit is identical.** Same parameters give the same samples, the "machine-gun" effect. *Improve*: per-hit
   humanisation seeded by the voice (mode frequencies +-0.1-0.5 %, level +-1 dB, `chaos`), a `variation` knob on the plate
   and cluster sources; `seq` could also add a round-robin of two or three variants.
5. **No noise-like sustained texture** except the click burst: friction, hiss, rustle, wind, scraping cannot be made.
   *Improve*: a stochastic source: noise through a modal bank or an STFT-shaped spectrum with an envelope follower of
   its own, "granular" textures from the `rattle` stream with much higher rates, and a bowed/friction excitation
   (stick-slip) for squeals and groans.
6. **Excitation is only an impulse or a contact pulse.** Real hits have sustained contact, bounces, scrapes and
   re-strikes (the flam of a stick on a ride). *Improve*: contact models (Hertz with a restitution bounce) as a general
   excitation shared by all resonant sources; `rattle` is the first step (random re-strikes), the next is a coupled
   stick-plate system.
7. **No nonlinearity in the resonators.** Real cymbals shift pitch with amplitude (tension modulation) and spread
   energy upward over time (wave turbulence, the crash "bloom"); `hat` fakes the swell with a per-mode ramp. *Improve*:
   a weak amplitude-dependent frequency shift per mode (cubic-ish), or a nonlinear coupling between neighbouring modes
   (a small waveshaper between mode groups).
8. **FM sources are the only dense ones but are all-or-nothing**: `fm`/`fm4` have 56-63 peaks but also the highest
   dominance of the carrier and an unnatural clean/dirty switch with the index. *Improve*: inharmonic ratio presets drawn
   from physical lattices (plate, bar, bell) and index envelopes tied to the amplitude envelope (brightness follows level).
9. **Dry mono-ish sources.** All resonant sources are mono sums; a plate sounds different at the two ears.
   *Improve*: a per-mode pan or phase spread (a free decorrelation: modes alternate between channels), as in `width`
   but per mode.
10. **The beater's spectrum is fixed by the table.** Section 20's ring has constants per kind; *Improve*: let the user
    edit the four ring modes (a miniature `reson` for the beater) and add a bounce/flam amount.

**Doublets (item 2), implemented afterwards:** `reson` and `hat` take a last parameter `doublet` (0 = unchanged, bit-identical).
Above 0, every mode gets a partner at 80 % level, detuned by up to 0.6 % x `doublet` (integer LCG, same in Python and Rust):
the pair beats at 1-50 Hz depending on frequency. Measured with `audit.py` (draws at `doublet` 0.5): `beat` 0.03 -> 0.25
(`reson`), 0.05 -> 0.19 (`hat`). Cost: the resonator count doubles when it is on. `modal` (additive sines) and `metal`
(squares) do not have it yet. The press, hat and foley presets use 0.35-0.6.

Implemented from this list in the first round: the dense plate source (1), per-mode swell and decay law (3, 7 partly), the
random re-strike stream (5, 6 partly), and the stronger beater (10 partly). Next in line by value: doublets (2),
per-hit humanisation (4), per-mode stereo (9).
