# Plan: delegating to Copilot agents, and a browser lab for experiments

Status: proposal. Nothing here has been assigned or built yet, apart from the partial
`experiments/` scaffold described in §C.

Contents: [A. Delegating to Copilot](#a-delegating-to-copilot-cost-first) ·
[B. Browser lab](#b-browser-lab-spreadsheet--tracker-interface) ·
[C. Current state](#c-current-state) · [D. Decisions needed](#d-decisions-needed)

---

## A. Delegating to Copilot (cost first)

> **Decision (latest): Copilot delegation is shelved.** All work is done directly by Claude
> Code in this repository. This part is kept for reference in case it is revisited; ignore
> its waves and budget for now.

### A.1 Budget: $19 per month, hard cap

Stated constraint: Copilot plan at **$19 per month, never beyond**.

Since 1 June 2026 GitHub meters Copilot by **AI Credits consumed per token** (input, output
and cached), not per session ([announcement](https://github.blog/news-insights/enterprise-news/github-copilot-is-moving-to-usage-based-billing/)).
Sources I found describe a $19 plan with $19 in monthly credits (listed for Copilot
Business; I could not confirm the individual Pro price). The older "one premium request per
session" rule is therefore likely **obsolete**, and I could not find how the coding agent is
metered under credits. Consequences:

- The budget is **about $19 of tokens per month**. A session's cost grows with how much it
  reads and writes, so *small, tightly scoped sessions are cheaper*, the opposite of the old
  per-session rule.
- Agent runs also use GitHub Actions minutes. This repo is public, and standard-runner
  minutes are free for public repos, but confirm in billing that agent runs are not charged.
- **Only you can set the cap.** In GitHub billing settings: set the spending budget for
  Copilot / AI Credits to **$0 beyond the included amount** (stop usage when exhausted), and
  enable usage alerts. I cannot change billing from here.
- Copilot's first attempt on issue #1 failed to start. Run the pilot (A.4) and **measure the
  real credit cost per session** before planning further. Every number of sessions below is
  derived from that measurement, not guessed.

### A.2 Cost rules

1. **Spec once, no steering.** Every issue contains the files to touch, the exact commands
   that must pass, and links to the doc sections. Steering comments re-run the model and
   spend credits; a failed run is re-specified once, not chatted through.
2. **The CI gate is the reviewer.** Acceptance = `cargo test`, `pytest`, and the objective
   `kdeval` gate (no listening). Human review only reads the diff after green CI.
3. **Pure, local, testable work only** (criteria in A.3). Anything ambiguous costs more in
   rework than it saves.
4. **Setup steps cached.** `.github/workflows/copilot-setup-steps.yml` (the job must be named
   `copilot-setup-steps`, Ubuntu x64 only) installs Rust toolchain and Python deps.
5. **Minimal firewall allowlist** (crates.io and its static host, PyPI). Nothing else.
6. **One instruction file.** `.github/copilot-instructions.md` (falls back to `AGENTS.md`):
   crate layout, real-time rules (no allocation in the audio thread), how to run tests, the
   rule "never skip or weaken a test", and "do not edit workflows other than the named one".
7. **Right-size each session.** Tokens scale with context read and code written. Name the
   exact files and sections to read, forbid exploring the whole repo, and keep each task to
   one crate or one module (about 150–400 changed lines plus tests). Too big wastes credits
   on a failed run; too small wastes the fixed overhead of reading the repo instructions.
### A.3 What suits Copilot and what does not

A task suits Copilot when it is specified by a doc section, verifiable by automated tests or
the objective gate, touches a few files, needs no hardware, and needs no judgement about how
it sounds. Everything else stays with Claude Code in this repo's session or with you.

| Issue / task | Who | Why |
|--------------|-----|-----|
| #6 Cargo workspace, CI (fmt, clippy, test, aarch64 build check) | **Copilot** | Mechanical, fully checkable |
| #6 Pi audio host (ALSA, SCHED_FIFO, core pinning) | You (on the Pi) | Needs hardware; can't be tested in CI |
| #7 Benchmark **harness** (criterion) | **Copilot** | Code only |
| #7 Benchmark **run** on Pi 4 | You | Hardware |
| #8 `kd-dsp` blocks + unit tests | **Copilot**, 2 sessions | Pure functions, ideal for tests |
| #9 element voice, parameter maps, allocator | **Copilot** (after #8), I review | Spec'd in §12.3/12.6; medium risk |
| #2 subtractive, #3 FM elements | **Copilot** | Port of `kdeval` synths with parity tests |
| #4 modal bank (Bessel tables, strike weights, damping) | **Copilot**; NEON tuning later by me | Spec'd; tests against analytic modes |
| #17 Duffing, #18 dispersion, #19 cycle, #20–#25 | **Copilot**, one session each | Isolated; pass/fail by `kdeval` gate |
| #5 plain FDTD membrane in Rust | **Copilot** | Tests: CFL stability, energy decay, mode frequencies vs Bessel |
| #5 Hertz mallet, nonlinear tension | Claude Code | Stability tuning needs iteration |
| #10 renderer: job queue, cache, atomic buffer swap | Claude Code | Concurrency/lock-free; subtle bugs |
| #12 on-device fitting | Claude Code | Design-heavy |
| #13 `kd-lab` CLI | **Copilot** | Straightforward |
| #11 preset schema (serde + JSON Schema → TS types) | **Copilot** | Mechanical, shared with the web app |
| #11 preset *tuning* | Automated (`kdeval` fit) | No listening needed |
| `kdeval` finishing: tests, gate CLI, baselines, workflow | **Copilot** from my spec | Tests and glue |
| Architecture, numerics, anything "does it sound right" | Claude Code / you | Judgement |
| Repo settings, secrets, branch protection, billing | You | Not delegable |

### A.4 Budget-driven waves

Rules (all numbers in $ of the monthly $19):

1. **Pilot**: one session on `kd-dsp` part 1 (envelopes, pitch envelope, oscillator, noise,
   SVF; #8a). Record its credit cost `c` from the billing page.
2. **Affordable sessions per month** `n = floor(0.75 × 19 / c)`. The remaining 25 % is the
   safety buffer (retries, steering, estimation error).
3. **Stop rules**: stop if any single session costs more than 15 % of the month (`> $2.85`);
   stop if the pilot PR needs steering or fails CI twice; stop for the month at 80 % used.
4. **Unused credits do not carry over** (assumed; verify), so plan to use most of each month
   and stop early only on a stop rule.

Priority order for spending (highest value per credit first; stop when the monthly `n` runs out):

| # | Session | Why this order |
|---|---------|----------------|
| 1 | Pilot: `kd-dsp` part 1 (#8a) | Measures cost; unblocks everything |
| 2 | `kdeval` finishing: tests, gate CLI, baselines, workflow | Makes every later PR self-verifying |
| 3 | `kd-dsp` part 2: resonator, modal bank, shapers, oversampling (#8b) | Core of all instruments |
| 4 | Cargo workspace and CI (#6a) | Tiny, can ride with #1 or #3 if the pilot shows margin |
| 5 | #2 subtractive and #3 FM elements | Electronic kicks first |
| 6 | #9 element voice | Needs #3 and #5 done |
| 7 | #4 modal element | Acoustic instruments |
| 8 | #17 Duffing, #18 dispersion, #19 cycle (one each) | Cheapest experiments, highest novelty |
| 9 | Preset schema (#11a), `kd-lab` (#13), bench harness (#7a) | Support work |
| 10 | #20–#25 experiments; web app pieces (B.8) | Only as credits allow; later months |

Spread across **several months** if `n` is small. Work that is cheaper than a Copilot session
(small edits, reviews, anything needing back-and-forth) stays with Claude Code in this repo
or with you, at no Copilot cost.

### A.5 Guardrails

- **Issue template "Copilot task"**: Goal · Files allowed · Files forbidden · Commands that
  must pass · Doc sections · Out of scope · "Do not add dependencies except: …".
- **Branch protection** (you set this): require the `ci` and `experiments-gate` checks on
  `main`; Copilot works on its own branches and opens PRs, never pushes to `main`.
- **Workflows on Copilot PRs** may need a human to approve the run before they start. Check
  how this behaves in the repo and budget a click per PR.
- **No secrets** in setup steps. Third-party reference data comes only from the manifest
  (see `docs/experiments.md` once written).

---

## B. Browser lab: spreadsheet / tracker interface

A static web app for designing and testing kick/percussion patches with dense, keyboard-first
tables instead of knobs. Hosted free on GitHub Pages; no backend; state lives in the browser
and in exported JSON.

### B.1 Goals and non-goals

Goals: see every parameter, connection and mapping at once; edit with spreadsheet and tracker
muscle memory; run the same objective metrics as CI; load references and see error visually.
Non-goals (v1): mobile UI, accounts/cloud sync, plugin hosting, a general DAW.

### B.2 Stack

| Layer | Choice | Reason |
|-------|--------|--------|
| App | TypeScript + Vite, minimal UI framework (Preact) | Small bundle, fast builds |
| Grid | Custom **canvas** grid with virtual scrolling | Density and speed; DOM tables get slow beyond ~10k cells |
| Audio | `AudioWorklet`; DSP in TS first, then Rust→WASM (`kd-dsp`, wasm32 + SIMD) | JS port lets experiments start now; WASM later gives parity with the Pi engine |
| Metrics | JS port of `kdeval` metrics, verified against Python **golden vectors** | Same objective scores in browser and CI |
| Heavy jobs (fitting, sweeps) | Web Workers | Keep UI and audio responsive |
| Persistence | IndexedDB + JSON import/export + URL hash for small patches | No backend |
| Tests | Vitest (logic), Playwright headless Chromium (UI, screenshots) | Runs free in Actions |
| Hosting | GitHub Pages via `actions/deploy-pages`, from `main` only | Static; check Pages usage limits |

Constraint worth knowing: **GitHub Pages cannot set custom HTTP headers**, so
`SharedArrayBuffer` (needs COOP/COEP) is unavailable unless a service-worker workaround is
used. Design the audio path on `postMessage` parameter updates and a single-threaded worklet;
that is sufficient for 16 voices at control-rate parameter changes.

### B.3 Data model (one source of truth)

A **project** is a set of typed sheets. Every cell holds a raw input (number, text or
formula) and a computed value.

```
Project
 ├─ Instrument[]            name, voices, stroke list
 │   ├─ Elements sheet      ≤ 10 rows
 │   ├─ Modes sheet         ≤ 64 rows (modal groups)
 │   ├─ Matrix sheet        routing: element × element/out
 │   ├─ Maps sheet          velocity/position/stroke → parameter tables
 │   └─ Functions sheet     named envelopes and curves
 ├─ Pattern[]               tracker patterns, song order
 ├─ Reference[]             clips (synthetic or CC0), metadata
 └─ Runs[]                  results table of experiments and sweeps
```

The preset JSON schema is generated from the Rust `serde` types (JSON Schema → TypeScript
types), so the web app and the Pi engine read the same files.

### B.4 Views (wireframes)

**Elements** — one row per element, dense columns, `▸` = has a mapping function:

```
 #  type     src      gain   pitch   decay   cutoff   onset   →excite   mute
 1  attack   pulse    0.0    —       0.4ms   —        0.0     3,4       ·
 2  attack   noise    -12    —       6ms     =B2*3    0.0     —         ·
 3  body     modal    0.0    52▸     0.85▸   —        0.0     —         ·
 4  body     osc      -6     =C3/2   0.5     —        0.4     —         ·
 5  body     duffing  -18    ...
```

**Modes** — spreadsheet semantics, fill-down, formulas allowed:

```
 mode  group  ratio                 t60      gain    pos-weight
 1     A      1.000                 =$B$1    1.0     =bessel(0,1,pos)
 2     A      =bessel_zero(1,1)/2.4048   =D2*0.7  0.8   =bessel(1,1,pos)
 3     B      2.136                 =D3*0.5  0.5     ...
```

**Matrix** — modulation-matrix style, gains in dB, `·` empty:

```
            el1   el2   el3   el4   out
 el1 pulse   ·     ·    -6     ·    -∞
 el2 noise   ·     ·     ·     ·    -12
 el3 modal   ·     ·     ·    -20    0
```

**Tracker** — patterns of 16–64 rows, one track per instrument, keyboard note entry:

```
 row | KICK              | CONGA             | TIMP
     | note vel pos str  | note vel pos str  | note vel pos str
 00  | C-2  7F  --  op   | ---  --  --  --   | ---
 04  | C-2  60  --  op   | G-3  50  c0  sl   | ---
 08  | ---  --  --  --   | G-3  70  e0  mu   | C-3  7F  20  --
```
Lookahead-based features (§13.2 E: fit-to-groove decay, anticipatory swell) read the next row.

**Results** — the experiment table, sortable and filterable like any sheet:

```
 run  method   ref      mrstft  logmel  env   f0c   t60   cent  atk   heldout  AUC
 12   duffing  tom      0.81    4.2     3.1   35    0.12  0.18  2     78.4     0.61
 13   osc      tom      0.95    5.0     4.4   120   0.31  0.30  3     64.0     0.78
```

**Side panel (always visible):** waveform, spectrogram, and overlays of reference vs
candidate for envelope, pitch track and centroid, plus a **residual spectrogram**
(candidate − reference). These give objective visual feedback; listening stays optional.

### B.5 Formula and function language

Spreadsheet-style, small and safe (no `eval`; parsed to an AST and compiled to closures):

- References: `B3`, `Elements!C4`, ranges `C2:C9`, named cells `f_end`.
- Hit variables: `vel`, `pos`, `stroke`, `rnd(seed)`.
- Functions: `bessel(m,n,r)`, `bessel_zero(m,n)`, `db(x)`, `lerp`, `clamp`, `tilt(i,n,p)` (damping tilt), `env("name", t)`, `semitone(x)`, `hz(note)`.
- Evaluation: a dependency graph with cycle detection and topological recalculation. Formulas
  run **per hit at control rate**, producing a flat parameter vector sent to the worklet; they
  never run per sample. Per-sample shapes come only from built-in envelope types.

### B.6 Interaction

Keyboard first: arrows/Tab to move, `F2`/Enter to edit, `Ctrl+D` fill down, `Ctrl+R` fill
right, `Ctrl+Z/Y` undo/redo (command log), `Space` play/stop, `Ctrl+Enter` audition the
selected row, `Ctrl+Shift+F` fit selected parameters to the reference. Copy and paste as
TSV, so ranges round-trip with Excel and Google Sheets. Column header drag to resize,
freeze panes, multi-select edit, per-column units and range validation with inline
red/amber cell states.

### B.7 Experiment integration

- **Reference**: pick a synthetic reference or a verified CC0 clip.
- **Run**: render the selected instrument for a hit grid, compute all metrics, add a row to
  Results.
- **Fit**: SNES in a Web Worker over the selected cells' ranges (same algorithm as `kdeval`).
- **Compare**: pin two runs; the side panel overlays them.
- **Export**: results as CSV; patches as JSON; share link for small patches.

### B.8 Milestones

| M | Deliverable | Who | Copilot sessions |
|---|-------------|-----|-----------------:|
| M0 | Vite + TS scaffold, Pages deploy workflow, CI (Vitest + Playwright) | Copilot (spec from me) | 1 |
| M1 | Canvas grid engine: selection, edit, virtual scroll, undo, TSV copy/paste | **Claude Code** (core UX decisions) | 0 |
| M2 | Formula engine + dependency graph + tests | Copilot | 1 |
| M3 | Elements/Modes/Matrix sheets bound to a JS audio engine (osc, duffing, modal) | Claude Code + Copilot | 1–2 |
| M4 | Tracker view + transport + lookahead | Copilot | 1 |
| M5 | Metrics port with golden-vector tests, Results sheet, side-panel overlays | Copilot | 2 |
| M6 | Fit/sweep workers; load references; WASM engine swap | Claude Code | 0–1 |

### B.9 Risks

- Formula-engine scope creep: freeze the function list in B.5 for v1.
- Canvas grids reimplement a lot (IME, accessibility, selection). Mitigation: keep an ARIA
  live region with the active cell, and keep the model separate from rendering so a DOM
  fallback is possible.
- Worklet/main-thread parameter latency without shared memory: acceptable at hit rate.
- JS and Rust DSP drifting apart: parity tests against `kdeval` golden renders.

---

## C. Current state

*Historical: the state when this plan was first written. For the current state see E.1 and E.3.*

Uncommitted-before-this-plan, now committed on `claude/admiring-pascal-2fvxhk` as work in
progress (not merged to `main`):

- `experiments/kdeval/`: audio loading/normalisation, objective metrics (multi-resolution
  STFT, log-mel, envelope, lowest-partial pitch track, T60, centroid, attack), five candidate
  synths (`osc`, `duffing`, `dispersion`, `cycle`, `modal`), four synthetic references
  (808, 909, FDTD tom, FDTD conga).
- Verified so far: metrics module runs; pitch tracker is accurate on sines (45–440 Hz) and
  follows the 909 glide; FDTD references have Bessel-like mode ratios (1 : 1.59 : 2.13).

Known open items:

- FDTD nonlinear tension has **no audible/measurable effect yet**: peak mean-square
  displacement is ~1e-4 (tom) and ~2e-6 (conga) while `E_REF = 1.0`. Set `E_REF` near the
  peak so `kappa` is meaningful, then confirm a measurable glide.
- Still to write: fitter (SNES), adversarial audit, reference manifest and fetch/verify,
  runner and gate CLI, tests, `docs/experiments.md`, the Actions workflow. Several of these
  are early Copilot tasks (A.4, rows 2 and 9).
- Real CC0 references are **not** wired in. The sandbox could not reach Wikimedia Commons or
  Freesound, so no URLs or hashes could be verified. Candidate sources found by search (to be
  re-verified by a maintainer): FreePats "World and Rare Percussion" (stated CC0) and some
  CC0 kits on the SFZ Instruments drum list. No CC0 taiko source was found.

## D. Decisions needed

1. **Confirm the plan and its included credits** on your billing page (the sources I found
   attach $19 to Copilot Business, with $19 of monthly credits). Then set the spending budget
   to **$0 beyond the included amount** and turn on usage alerts. Only you can do this.
2. **Pilot first** (A.4): approve one session on `kd-dsp` part 1. I will write the issue and
   the instruction file first (no Copilot cost) and read the measured cost back from you.
3. **App name and scope**: keep "kick-designer lab" and the v1 scope in B.1?
4. **JS-first engine** for the web app (recommended) versus waiting for the Rust/WASM core.
5. **Merge to `main`**: this plan and the WIP `experiments/` are only on my branch.

## E. Lab features and overall complexity

### E.1 What the lab has now

| Area | Features | Size / cost |
|------|----------|-------------|
| Synthesis | 8 methods: osc, Duffing, dispersion, cycle, modal, resonator bank, FM (2-op + feedback), **FM4 (4-op, 8 algorithms)**; ≤ 10 elements per voice; attack 0–5 ms; **per-element shaper (fold / crush / decimate / asym) and pan** | Rust `no_std`, Python parity ≤ 5e-10 |
| Strike | 5 beaters (felt, metal ball, plastic, wood stick, brush), hardness / tick / tone | per voice |
| Master | **Stereo** FDN reverb (room / hall / plate) with **ducking**, gentle limiting compressor (stereo-linked), tanh safety, clip meter | one instance |
| Voices | 16, **choke groups (1–8)**, **stealing: oldest / quietest** | per engine |
| Playing | Chromatic keys (Z/X octave; Shift = ghost note at 75 % velocity, slightly varied), mod knob keys C V B N M , . / (two together = halfway), chords, pitch scaling, Aphex mode (reroll / adopt), **kit mode (a sound per key; store last note / a preset / a preset group; edit a slot)**, **Web MIDI in + clock sync** | main thread |
| Sequencer | **Rhythm capture** (play on keys / MIDI, press Capture: tempo detection or kept BPM, bar line from accents, 16th quantising, rolls → ratchets, optional feel → nudge, repeated bars share a pattern); 4 patterns A–D + chain, 16 steps: note, velocity, **probability, ratchet, nudge (micro-timing), parameter locks**; BPM, swing, copy pattern, seamless chain loop WAV | main thread + worklet |
| Variation | Mod knob + random mod table (save / load), beater wheel | main thread |
| Presets | 280 in 25 groups, incl. 110 "Inspired" (Lantern minimal, Nettle raw, Basalt industrial, Mangrove breaks, Dynamo machines) browsable in the patch browser (search, group and character filters, favourites, random), incl. 10 bass guitar, 10 deep drums, 10 minimal / FM-altered, 8 multi-method stacks, 30 tine electric pianos, 3 drawbar organs, 13 tine percussion | `make_presets.py` |
| Export | WAV / AIFF 24-bit 48 kHz **stereo**, note or chord, chain loop; patch JSON v2 (read by `kd-host`) | main thread |
| Research | **Results sheet**: every preset rendered dry, peak / RMS / attack / centroid / T60 / pitch start–end, sortable, CSV | main thread |
| Pi target | **`kd-host`: `kd-render` (patch file → WAV), `kd-bench` (16-voice CPU profile)** | std |

Tests: cargo (parity, engine: stereo / choke / steal / duck / shaper / compressor, kd-host), pytest (32), WASM golden +
presets (Node), four Playwright suites (smoke, features, sequencer/Aphex/pitch, lab: p-locks / kit / patterns /
ratchet / save-load / results / MIDI mock).

### E.2 Suggested next features (complexity S < 1 day, M 1–3 days, L ≥ 1 week)

| # | Feature | Why | Complexity | Pi 4 cost |
|---|---------|-----|-----------|-----------|
| 1 | Per-step parameter locks (Elektron-style): any param per step | Makes the sequencer expressive without Aphex randomness | M | none (patch per trigger already) |
| 2 | Per-note editing in Aphex mode: pin / edit / save a note's variation | Turn happy accidents into a kit | M | none |
| 3 | Kit mode: map presets to keys (one drum per key) and save as a kit | Direct drum-machine use | S–M | none |
| 4 | Pattern chain (A/B/C/D, 64 steps), step probability, ratchets / rolls | Live-performance basics | M | none |
| 5 | Shaper per element (wavefolder, bitcrush, sample-rate reduce, asym drive) | Harder minimal / industrial sounds | M | low |
| 6 | 3- or 4-operator FM with algorithms; FM from one element into another (cross-mod matrix) | Wider Magpie / DX palette | L | medium (×2 per op) |
| 7 | Choke groups, voice stealing policy, per-step micro-timing | Realistic hats / tight grooves | S | none |
| 8 | MIDI in (Web MIDI) and MIDI clock sync | Play from hardware, sync to a DAW | S–M | none |
| 9 | Stereo: per-element pan, stereo reverb | Width | M | 2× reverb |
| 10 | Multiband / sidechain from the kick to the reverb (ducking) | Clean low end with long tails | S | low |
| 11 | Pi target: same patch format over OSC/MIDI, 16-voice CPU profile with FM + reverb | The real hardware goal | L | measure |
| 12 | Results sheet: metrics (centroid, T60, pitch glide) per preset in the browser | Research side of the lab | M | none |

Recommended order: 3 → 1 → 7 → 8 → 5 → 2 → 4, then 6 and 11. Items 1–4 and 7–8 are UI and scheduling only (the
engine already keeps a patch per voice). Items 5, 6 and 9 need Rust DSP, Python references and parity tests like
every method so far.

### E.3 Status of E.2 (implemented)

All twelve are in, with these limits:

| # | Done | Not done / limits |
|---|------|-------------------|
| 1 | P-locks on any value (gain, times, pan, shape amount, parameters, beater, choke); edit a step's locks with the normal panels | Method and shape kind cannot be locked (structure) |
| 2 | "Store last note" freezes the note's Aphex variation (and pitch) into a kit slot, which can then be edited | |
| 3 | Kit per key, saved with the patch or alone (`kit.json`); auto-kit from a preset group | |
| 4 | Patterns A–D, chain string (e.g. `AABC`), probability, ratchet 1–4 | 16 steps per pattern (64 via chain). Caps Lock resets the capture: the next hit is step 1 of pattern A (no bar-line search) and pauses no longer split the phrase. Rhythm capture also keeps Shift (ghost) hits as a hidden `ghost` flag on the step: they play with the ghost variation again but show nothing in the grid; `kd-host` ignores the flag for now (it has no port of the variation) |
| 5 | fold / crush / decimate / asym per element | |
| 6 | `fm4` with 8 algorithms + feedback | No cross-element modulation (see synthesis §16.5) |
| 7 | Choke groups, steal policy, nudge ±½ step | |
| 8 | Web MIDI notes and clock / start / stop | No MIDI out, no CC mapping |
| 9 | Per-element pan, stereo reverb; per-element **width** (Haas delay up to 15 ms on the side away from the pan, only above 200 Hz, so lows stay mono) | A widened element is not mono-compatible: the mono mixdown (`Engine::process`) gets a comb filter; width 0 (default) is bit-identical to before. Costs a one-pole filter and a 15 ms delay line per widened element |
| 10 | Reverb ducking from the dry signal | Not multiband |
| 11 | `kd-host`: `kd-render`, `kd-bench`, **`kd-play` live host** (ALSA audio out, MIDI in, OSC over UDP, console; plays the patch and its kit) | Pi numbers still to measure; the host plays the lab's sequencer (patterns, chain, swing, ratchets, nudge, probability, p-locks; sample-accurate) |
| 12 | Results sheet in the lab | Simplified JS metrics, not the full kdeval set |

Lab code layout (web/src): `state.ts` (all lab state, edit context, change hub) · `engine.ts` (types, WASM
packing, offline renderer) · pure models `notes.ts`, `seq.ts`, `kit.ts`, `mods.ts`, `metrics.ts`, `patchfile.ts` (saved file schema), `fields.ts` (per-element value fields), `util.ts` · audio
`player.ts`, `transport.ts`, `midi.ts` · `panels/*` (DOM per panel) · `main.ts` (wiring only).

Adding a per-element value (e.g. a filter cutoff): one entry in `web/src/fields.ts` (key, WASM slot, range,
getter / setter, drag rule) gives packing, p-locks and the element-table column; on the Rust side add the
field to `kd_engine::Element`, read its slot in `kd-wasm` (raise `STRIDE` in both places; the lab refuses to
start if they disagree) and, if saved files should carry it, to `kd-host`'s `ElementJson`.

P-locks are relative to the sound the step's note plays (its kit slot, else the patch): opening a step copies that sound
(`ref`) with the locks on, and `syncLocks()` diffs the edited copy against `ref`, so changing the base while a step
is open adds no locks. A lock plays exactly: in Aphex mode it overrides the note's variation, before pitch
transpose.

P-locks: the panels edit a copy of the base sound; `syncLocks()` (state.ts) stores its differences on the
step. `changed()`, `setEdit()` and every reader of step locks (transport, exports, save, lock buttons) call
it, so an edit is kept even on a path that forgets `changed()` (that path only misses the preview update).

### E.4 Running on the Pi (`kd-play`)

```sh
sudo apt install libasound2-dev            # once, for building
cargo build --release -p kd-host --features live
target/release/kd-play --list              # audio outputs and MIDI inputs
target/release/kd-play kit.json --buffer 256 --osc 9000
```

`kit.json` is a file saved from the lab (Save JSON): the patch, its bus settings and the kit. Each note plays
what it plays in the lab with Aphex mode off: its kit slot if there is one, otherwise the patch transposed by
pitch scaling. Input: MIDI (note 60 = the patch, CC 7 = master), OSC (`/kd/note <note> [vel]`, `/kd/master <v>`,
`/kd/reload` after saving the file again) and console lines (`n 0 0.9`, `m 0.5`, `r`, `q`).

**Sequencer:** the saved file also holds the lab's sequencer. `p` (console), `/kd/play` · `/kd/stop` · `/kd/bpm <v>` (OSC)
or MIDI Start / Stop play the chain from the first bar, looping (tempo changes apply from the next bar). A control
thread schedules each bar one bar ahead as absolute output frames; the audio callback splits its blocks at the
event frames, so timing does not depend on thread wake-ups or the buffer size. `kd-render file.json out.wav --loop`
renders the same loop offline, and `npm run test:parity` (in `web/`) checks it against the lab's Loop WAV: they
are identical for a deterministic pattern (probability 1). The audio callback
owns the engine and only pops prepared sounds from a lock-free ring; normalisation gains are computed on the
control side (cached per note, kit keys and -12..24 at start).

As a service: run it from a systemd unit with `StandardInput=null` (it keeps playing from MIDI / OSC when
stdin closes) and `Nice=-10` or an rtprio limit for the audio thread.

### E.5 Morph steps (Aphex mode): built

**Status.** Built in the lab (`Step.morph`, `seq.ts::stepNote`, `notes.ts::morphSound`; type `M` in the note cell;
Aphex mode only) and in the plugin through the bake. Differences from the plan below: the glide interpolates the
two *resolved* notes (after Aphex variation and transposition), so pitch glides musically; `f` counts steps
between the previous and next sounding note step (off steps in between take time but stay silent); locks on a
morph step apply on top of the glide; the bake emits one pattern copy per distinct way a pattern plays in the
chain (bundles hold up to 16 patterns, chain letters A-P), because a morph's target can differ per bar. The
`kd-play` / patch-file path (`seq.rs`) does not know morph steps yet (it plays them as their stored note).
Tests: `web/test/morph.mjs` (model, bake), `lab.mjs` (the cell) and the baked-vs-lab parity with a morph chain.

**Chord steps.** Type `0,2,4` (commas, spaces or semicolons; up to 8 notes, each -36..36) in a step's note cell:
the first number is the step's note, the rest are `Step.chord`. Without a ratchet the notes play together (each at
`vel / sqrt(n)`); with a ratchet the hits strum through the chord instead (hit j plays note j mod n, so ratchet 3 on
`0,2,4` is 0, 2, 4 across the step; softer after the first as for any roll). A single number in the cell makes it a
plain note again; Shift-click puts the last played chord on a step. Locks and ghost apply to every note; a morph step
ignores a chord. The bake adds one sound per further note (`chord: [sound index]` per step, the Rust `Step.extra`),
so the plugin and `kd-render --baked` play exactly the lab's loop (parity test). `seq.rs` (patch-file path) ignores
chords. Tests: `web/test/chord.mjs`, `lab.mjs` (the cell), `kd-host` `chords_play_together_or_strum_with_a_ratchet`.


In Aphex mode every note number already maps to its own deterministic variation of the patch (all parameters
of all elements, Aphex depth). A **morph step** turns a run of steps into a glide from one such variation to
another instead of a jump.

- **Marking.** A step's note cell accepts `M` instead of a number. A morph step has no note of its own: the
  nearest note step before it is the start (A) and the nearest note step after it (wrapping through the chain)
  is the target (B). `5 M M M 9` therefore glides from note 5's values to note 9's over three steps; every step
  between plays, and the last `M` is one step short of B (B itself plays on its own step). One or many `M`
  in a row; an `M` with no note before or after it plays as a normal step of the nearest note.
- **Interpolation.** For the step at fraction `f = (k + 1) / (n + 1)` of a run of `n` morph steps, every numeric
  field (params, gain, delay, duration, attack, pan, shape amount, beater and the pitch scale of the note) is
  `A + f (B - A)`. Parameters on a log scale (frequencies, times) interpolate in the log domain so a sweep is
  musically even; discrete fields (method, shape kind, enabled, beater kind) switch at `f = 0.5`. Method
  mismatches between A and B are therefore allowed but only the shared numeric fields glide.
- **Where it lives.** `notes.ts` already derives a note's variation (`aphexVary`) and `fields.ts` lists every
  numeric field with its range and scale, so a pure `morph(a, b, f)` over the field registry is the only new
  model code. `Step.note` becomes `number | 'M'` (saved as `"M"`), the grid cell parses it (typing `m`
  works, as does Shift-click on the step button), and `transport.fire` resolves a morph step to a sound before
  playing. P-locks on a morph step apply on top of the morphed values. Outside Aphex mode the `M` marker is
  disabled (no per-note variation to morph between); the cell shows a hint.
- **Capture and export.** Rhythm capture never produces `M`. Loop WAV and Results use the same resolver, so
  exports match playback.
- **Host.** `kd-host` gets the same resolver: `SoundJson` for the two notes, field-wise interpolation using
  the field table already shared by the p-lock keys in `seq.rs::apply_locks`, and an `"M"` step note in
  `StepJson`. The lab-vs-host parity test gets a morph pattern.
- **Tests.** Unit: interpolation endpoints (`f` = 0 and 1 equal A and B), log-scale midpoint, discrete switch
  at 0.5, runs wrapping the chain, `M` without neighbours. Browser: type `M` into the grid, play, and check
  that the rendered steps' spectral centroid moves monotonically between A and B. Parity: lab loop equals
  `kd-render --loop`.
- **Cost.** M (1-3 days): no engine change (it only prepares one sound per step, as p-locks already do).
  Open question: whether the morph should also run *within* a long step (a per-voice parameter ramp in the
  engine) for smoother glides; that would be an engine feature (L) and is not part of this item.

## F. Kick Lab as a plugin (VST3 / CLAP)

Goal: the lab inside a DAW, one codebase, **at most the UI differs** (and the plan is that it does not even
differ: the plugin's editor is the same web UI in a web view). The Raspberry Pi is a limiting-factor target for
CPU budgets, not a deployment platform for now.

### F.1 One codebase: who owns what

| Layer | Code | Browser lab | Plugin |
|-------|------|-------------|--------|
| UI and all *note logic* (kit, Aphex, ghost notes, mod knob, pitch scaling, p-locks, capture, patterns) | `web/src` (TypeScript) | runs in the page | the same page, in the plugin's web view |
| Packed patch layout | `kd-engine::layout` (Rust; the lab's `pack()` writes it) | WASM module | native |
| Sound engine | `kd-dsp`, `kd-engine` (Rust) | compiled to WASM (`kd-wasm`) | compiled natively (`kd-host`) |
| Realtime player, sequencer timing | `kd-host::player`, `kd-host::baked` | JS scheduler (`transport.ts`) for the browser | DAW transport drives `kd-host` (sample-accurate) |
| Host adapter | - | - | `plugin/` (nih-plug: parameters, MIDI, transport, state) |

### F.2 The sync mechanism: the *bake*

The lab derives every sound a player might need from its state in TypeScript. Porting all of that to Rust would
mean two copies that drift apart, so it is not ported: the lab **bakes** its state into a bundle
(`web/src/bake.ts`, format in `crates/kd-host/src/baked.rs`) and the native side only plays it.

* The bundle holds the packed sounds (deduplicated), the sequence (patterns, chain, swing, probability, ratchet,
  nudge, each step pointing at a sound) and note tables (`notes`: MIDI note to sound, `ghost`: the same while
  the sustain pedal is down). Kit slots, Aphex variation, the mod knob, pitch scaling, locks and ghost flags are
  already resolved inside it.
* The page sends a fresh bundle to the host after every change (debounced 200 ms) through `hostbridge.ts`
  (`window.kdHost.post(json)`, injected by the plugin's web view; in a browser nothing is sent). The plugin
  parses it on a non-audio thread (computing normalisation gains at the host's sample rate), then swaps it in.
  The same bundle is the plugin's saved state, so a project reopens with its sound, and the lab's **Bake**
  button saves it as a file for `kd-render --baked` or the plugin's file fallback.
* Playing from MIDI needs no round trip to the page: notes -12..24 and every kit key are in the bundle.
* Consequences: new lab features (a new Aphex rule, a new lock) reach the plugin without touching Rust, as long
  as they resolve to packed sounds. Features that change what the *engine* can do (a new method, a new element
  field) are added once, to `kd-dsp` / `kd-engine` / `layout.rs` and the lab's `fields.ts`, and both front ends
  get them.
* Tests: `kd-host` unit tests (bundle parsing, window consistency, block-size independence at awkward tempi and
  block edges) and `web/test/parity.mjs`, which exports the lab's Loop WAV and plays the bake the way a host
  would; they match exactly (0.00 % difference).

### F.3 What is built

* `kd-engine::layout`: the packed layout, shared by `kd-wasm` and the native side.
* `kd-host::baked` / `kd-host::player` and `kd-render --baked`.
* `plugin/`: a nih-plug instrument (VST3 + CLAP): stereo output, MIDI in (note 60 = the patch, sustain pedal =
  Shift), host-transport sequencer, an output-trim parameter, the bundle as persisted state, and
  `$KICK_LAB_BUNDLE` / `~/.kick-lab/bundle.json` as a stopgap until the editor exists. `cargo xtask bundle
  --release` (in `plugin/`) lays out the `.vst3` and `.clap` bundles.
* Lab side: `bake.ts`, `hostbridge.ts`, the **Bake** button.
* **The editor** (`plugin/src/editor.rs`): the lab's own UI (`npm run build:plugin` -> `web/dist-plugin`, embedded
  with `include_dir`) in a web view (`nih_plug_webview`: WKWebView on macOS), served from a `kd://` custom
  protocol. In the plugin the page's audio is the native engine: `HostPlayer` replaces the worklet player,
  every edit re-bakes (debounced) and sends the bundle plus the lab state (kept in the project, so the editor
  reopens as left), keys audition through `play`, and the host transport drives the playhead. Messages are
  listed at the top of `editor.rs`. `web/test/plugin.mjs` runs the page against a mocked host.

### F.3b Files and controllers

* **Drag to the DAW.** The WAV / AIFF / Loop WAV buttons render as before; a chip (`⠿ name`) next to them can then
  be dragged out. Browser: HTML5 `DownloadURL` drag (works onto the desktop / Finder in Chrome; DAW drop targets
  vary by browser). Plugin: a web view cannot start a file drag, so the page sends the file (`export`), the
  plugin writes it to `$TMPDIR/kick-lab-exports/` and the chip's mouse-down asks for a native drag (`drag`,
  `plugin/src/drag.rs`: an `NSDraggingSession` from the current mouse event; macOS only, other systems show
  the saved path). Logic in `web/src/handoff.ts`.
* **MIDI controllers (CC map).** `web/src/midimap.ts` maps CC numbers to the mod knob, beater wheel, master,
  velocity, BPM, swing and reverb time / mix (defaults CC1, CC2, CC7), with learn; the map is saved in the
  patch file and in `localStorage`. Browser: Web MIDI CCs; plugin: every CC except the pedal is forwarded from
  the audio thread (bounded channel, never blocks) to the editor as `midi` events, so one map works in both.
  Moves re-bake the plugin's sounds (debounced), so they are not sample-accurate automation; real DAW
  automation of the knobs (host parameters) is still open.

### F.4 What is not built yet

1. Host parameters for the mod knob and beater wheel (so a DAW can automate them), each re-baking on change (MIDI CCs already reach them, F.3b).
2. A real-host test (Reaper / Logic / Live / Bitwig) and `clap-validator` / Steinberg `validator` runs.
3. Developer ID signing and notarization (F.7).

**Installing on a Mac:** pushes to `main` publish the rolling release `plugin-latest` with `Kick-Lab-macOS.dmg`
(workflow `plugin.yml`): open it, run `Install.command` (copies the VST3 and CLAP to `~/Library/Audio/Plug-Ins`
and clears the quarantine flag), or drag the plugin onto the folder alias in the window.

### F.5 Realtime rules in the plugin

No allocation or locking in `process`: the player pre-allocates its trigger list, bundles are built off-thread
and handed over through a `try_lock` slot, the replaced bundle is parked and dropped off-thread, and the
sequencer is stateless (step probability is a hash of the bar and step) so loop jumps and any block size give
the same result. Sustain pedal state and note offsets within the block are honoured.

**CLAP:** later (Ableton Live loads VST3, not CLAP). The code is kept behind the `clap` feature (`cargo xtask bundle --clap`); the DMG, CI and install steps are VST3 only.

### F.6 Licence (applied)

`plugin/` is **GPL-3.0-or-later** (`plugin/LICENSE`, explanation in `plugin/NOTICE.md`): the VST3 bindings that
nih-plug uses (`vst3-sys`) are GPLv3, so a distributed plugin binary, with the engine crates linked into it,
must be offered under the GPL with its source (this repository at the release's commit). The same source files
elsewhere (research crates, browser lab, `kd-play`) keep the repository's MIT licence. Since VST3 is the target, the GPL applies. Moving the VST3 wrapper to the permissively licensed `vst3` crate would remove it for VST3 too.
On authorship: whether machine-written code can be copyrighted differs by country and is unsettled; that
does not remove the GPL obligation that comes from the third-party bindings. This is not legal advice.

### F.7 macOS (target: macOS 27)

* **Architectures:** `cargo xtask bundle --release --universal` builds arm64 and x86_64 and joins them with
  `lipo`; the CI `plugin` job does this on `macos-latest`. Deployment target 12.0 (`MACOSX_DEPLOYMENT_TARGET`),
  so it runs on current and newer systems, including macOS 27, provided the host DAW loads it.
* **Signing:** Apple silicon refuses unsigned code, so every bundle is at least ad-hoc signed. To distribute
  (downloaded files carry the quarantine flag) it needs a Developer ID signature (`KD_SIGN_ID="Developer ID
  Application: ..."`, hardened runtime, timestamp) and notarization (`xcrun notarytool submit ... --wait`, then
  `xcrun stapler staple`). Those need the owner's Apple Developer account; they are not done and the secrets are
  not in the repository.
* **Install locations:** `~/Library/Audio/Plug-Ins/VST3/Kick Lab.vst3` and `.../CLAP/Kick Lab.clap`.
* **Not verified:** nothing here has run on macOS (the build container is Linux). The bundle layout, plist and
  signing follow the standard VST3 / CLAP macOS layout, and the CI job exists to catch build failures, but
  loading in a DAW on macOS 27 has to be tested on a Mac. A web view (WKWebView) inside a plugin window is
  supported by current macOS and the common DAWs, but is exactly the part that needs that real-host testing.

## G. Road to completion (remaining work, ordered)

Status of everything listed as open in E.3, E.5, F.4, F.7 and `docs/synthesis.md` §14, §21. "Me" = can be built and
verified in this repository; "You" = needs the owner's Mac, Apple account, Pi or ears. One branch per item.

### G.1 Sound quality (from the method audit, synthesis §21)
| # | Item | Size | Done when | Status |
|---|------|------|-----------|--------|
| 1 | **Doublets**: each mode gets a detuned partner (`doublet` 0..1, last parameter of `reson` and `hat`; 0 = unchanged) | M | `beat` in `experiments/clang/audit.py` clearly above the 0.03-0.05 of the single modes; parity vs Python | built (beat 0.03 -> 0.25 `reson`, 0.05 -> 0.19 `hat`; `modal`, `metal` still single) |
| 2 | Per-hit variation: seeded `variation` (frequency +-0.1-0.5 %, level +-1 dB) on plate / cluster / resonator sources | M | same patch, two hits differ; same seed identical | open |
| 3 | Per-mode stereo: modes alternate channels | M | stereo correlation of a plate hit < 0.9 and mono mix unchanged in level | open |
| 4 | Sustained noise source: noise through a resonant bank, friction (stick-slip) excitation | M | new method with parity; presets for rustle, scrape, squeal | open |
| 5 | Brightness decay for `metal` and `osc` (`evolve` > 1.3) | S | audit `evolve` | open |

### G.2 More sound methods (synthesis §14.10, §13.2A): each runs the §13.1 experiment first, and is dropped, not forced, if it fails
Chebyshev self-darkening (S) -> short FDN shell (M) -> pulsar / FOF (M) -> scanned synthesis (M) -> wavelet scale-envelope
noise (M) -> atomic / matching pursuit (L, analysis offline) -> graph drums (L, design note first).

### G.3 Lab and engine
1. P-locks for method and shaper kind, as "switch at this step" (M).
2. Morph inside a long step: per-voice parameter ramp in the engine (L).
3. Multiband ducking (S-M); MIDI out (S).
4. Cross-element FM with a fixed order (modulators render first) and a test that every existing patch stays bit-identical (L).
5. `kd-host`: port the ghost-hit variation (S).

### G.4 Plugin (needs You for the host checks)
1. Mod knob and beater wheel as DAW parameters that re-bake on change (M; I build, You test in Live).
2. Steinberg validator and `clap-validator` in CI (S-M); fix what they report.
3. Developer ID signing and notarization workflow (S; You add the Apple secrets).
4. CLAP in the DMG and CI (S-M); You test in a CLAP host.
5. Other DAWs (Reaper / Logic / Bitwig): You.

### G.5 Research side
CC0 reference recordings wired in (You approve sources or send files); check the FDTD tension bug; write `docs/experiments.md`;
measure `kd-bench` / `kd-play` on a Pi 4 (You).

Order: G.1 first, G.4 in parallel (it mostly waits on You), then G.2, then G.3 (cross-element FM last, after G.2
settles which methods stay), G.5 as filler.
