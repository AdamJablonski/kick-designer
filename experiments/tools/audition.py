"""Render presets with kd-render and print what they do: peak, time to -40 dB, energy per band.

Usage (repo root, after `cargo build --release -p kd-host --bin kd-render`):
  python experiments/tools/audition.py "Press" ["Metal" ...] [--wav DIR] [--seconds 4]
Every preset whose name contains one of the words is rendered.
"""
import json, pathlib, subprocess, sys, tempfile, wave
import numpy as np

root = pathlib.Path(__file__).resolve().parents[2]
BANDS = [("<40", 0, 40), ("40-120", 40, 120), ("120-500", 120, 500), ("0.5-2k", 500, 2000), ("2-6k", 2000, 6000), (">6k", 6000, 24000)]


def render(preset, out, seconds):
    f = pathlib.Path(tempfile.mkdtemp()) / "p.json"
    f.write_text(json.dumps(preset))
    subprocess.run([str(root / "target/release/kd-render"), str(f), str(out), "--seconds", str(seconds), "--velocity", "1"],
                   check=True, capture_output=True)
    with wave.open(str(out)) as w:
        raw = np.frombuffer(w.readframes(w.getnframes()), np.uint8).reshape(-1, 3)
        x = (raw[:, 0].astype(np.int32) | raw[:, 1].astype(np.int32) << 8 | raw[:, 2].astype(np.int32) << 16)
        x = np.where(x >= 1 << 23, x - (1 << 24), x) / float(1 << 23)
        return x.reshape(-1, w.getnchannels()).mean(axis=1), w.getframerate()


def main():
    args = sys.argv[1:]
    wavdir = None
    seconds = 4
    if "--wav" in args:
        i = args.index("--wav"); wavdir = pathlib.Path(args[i + 1]); del args[i:i + 2]; wavdir.mkdir(parents=True, exist_ok=True)
    if "--seconds" in args:
        i = args.index("--seconds"); seconds = float(args[i + 1]); del args[i:i + 2]
    presets = json.loads((root / "web/public/presets.json").read_text())["presets"]
    print(f"{'preset':34s} peak  t-40dB  " + " ".join(f"{b[0]:>7s}" for b in BANDS))
    for p in presets:
        if not any(a.lower() in p["name"].lower() for a in args):
            continue
        out = (wavdir or pathlib.Path(tempfile.mkdtemp())) / (p["name"].replace(" ", "_").replace("·", "-").replace("/", "-") + ".wav")
        x, sr = render(p, out, seconds)
        peak = float(np.abs(x).max())
        env = np.abs(x)
        k = np.convolve(env, np.ones(480) / 480, "same")
        above = np.nonzero(k > peak * 0.01)[0]
        t40 = (above[-1] / sr) if len(above) else 0.0
        S = np.abs(np.fft.rfft(x)) ** 2
        fr = np.fft.rfftfreq(len(x), 1 / sr)
        tot = S.sum() + 1e-30
        print(f"{p['name']:34s} {peak:4.2f} {t40:6.2f}s  " + " ".join(f"{S[(fr >= a) & (fr < b)].sum() / tot * 100:6.1f}%" for _, a, b in BANDS))


main()
