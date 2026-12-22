#!/usr/bin/env python3
"""Build the MPC plugin: compile crates/kd-mpc for each CPU, then run the MPC Plugin SDK's build
with a zig wrapper that links the matching Rust library.

    python3 mpc/build.py            # build/<Manufacturer> - VST - <Name>/ for every standalone MPC
"""
import os
import platform
import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
SDK_URL = "https://github.com/inmusic-software/mpc-plugin-builder-sdk"
SDK_REV = "0e1866d2bb7d7527b4a1bde532aa754516bd0544"
SDK = Path(os.environ.get("MPC_SDK", HERE / ".sdk"))
RUST = {"arm": "armv7-unknown-linux-gnueabihf", "aarch64": "aarch64-unknown-linux-gnu", "native": None}

WRAPPER = """#!/bin/sh
# zig, plus the Rust library for the target being linked
# On a Mac, name the target even for "this computer": zig then links its own copy of the system
# library, where its native detection fails to link against newer macOS SDKs.
if [ "$1" = "c++" ] && [ -n "{default}" ]; then
  case " $* " in *" -target "*) ;; *) shift; set -- c++ -target {default} "$@";; esac
fi
link=0; lib="{native}"; prev=""; unwind="{unwind}"
for a in "$@"; do
  [ "$a" = "-shared" ] || [ "$a" = "-dynamiclib" ] && link=1
  if [ "$prev" = "-target" ]; then
    case "$a" in aarch64-linux*) lib="{aarch64}"; unwind=-lunwind;; arm-linux*) lib="{arm}"; unwind=-lunwind;; esac
  fi
  prev="$a"
done
if [ $link = 1 ]; then exec {zig} "$@" "$lib" $unwind; fi
exec {zig} "$@"
"""


def run(*cmd, **kw):
    print("+", " ".join(str(c) for c in cmd), flush=True)
    subprocess.run([str(c) for c in cmd], check=True, **kw)


def zig_command():
    if os.environ.get("ZIG_BIN"):
        return os.environ["ZIG_BIN"]
    if shutil.which("zig"):
        return shutil.which("zig")
    env = HERE / ".zig"
    py = env / "bin" / "python"
    if not py.exists():
        run(sys.executable, "-m", "venv", env)
        run(py, "-m", "pip", "install", "-q", "ziglang==0.13.0")
    return f"{py} -m ziglang"


def skin():
    """The screens (mpc/skins/), laid out from the plugin's own parameter table."""
    out = HERE / "build"
    out.mkdir(exist_ok=True)
    data = out / "skin_data.json"
    with data.open("w", encoding="utf-8") as f:
        run("cargo", "run", "-q", "--release", "-p", "kd-mpc", "--example", "skin_data", cwd=ROOT, stdout=f)
    python = sys.executable
    if subprocess.run([python, "-c", "import PIL"], capture_output=True).returncode != 0:
        env = HERE / ".venv"
        python = env / "bin" / "python"
        if not python.exists():
            run(sys.executable, "-m", "venv", env)
            run(python, "-m", "pip", "install", "-q", "pillow==11.3.0")
    run(python, HERE / "gen_skin.py", data)


def main():
    if not SDK.exists():
        run("git", "clone", "-q", SDK_URL, SDK)
        run("git", "-C", SDK, "checkout", "-q", SDK_REV)
    libs = {}
    for name, triple in RUST.items():
        args = ["cargo", "build", "--release", "-p", "kd-mpc"]
        if triple:
            run("rustup", "target", "add", triple)
            args += ["--target", triple]
        run(*args, cwd=ROOT)
        target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
        libs[name] = target / (triple or "") / "release" / "libkd_mpc.a"

    out = HERE / "build"
    out.mkdir(exist_ok=True)
    wrapper = out / "zig-with-rust"
    mac = sys.platform == "darwin"
    unwind = "" if mac else "-lunwind"
    default = ""
    if mac:
        default = "aarch64-macos" if platform.machine() == "arm64" else "x86_64-macos"
    wrapper.write_text(WRAPPER.format(zig=zig_command(), unwind=unwind, default=default, **libs))
    wrapper.chmod(0o755)
    skin()
    run(sys.executable, SDK / "tools" / "build.py", HERE, *sys.argv[1:], env={**os.environ, "ZIG": str(wrapper)})
    run(sys.executable, HERE / "browser_presets.py", SDK)


if __name__ == "__main__":
    main()
