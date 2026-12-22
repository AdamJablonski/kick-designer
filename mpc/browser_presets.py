"""Preset files (.xpl) for the MPC's preset browser, one per lab preset in web/public/presets.json.

Each file holds only the preset's name: the plugin loads that sound and keeps the kit, patterns and
mod table. (The SDK's own preset builder is not used, because its files would replace all of them.)
"""
import json
import struct
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
LAB = HERE.parent / "web" / "public" / "presets.json"


def part(text):
    """A name as it can appear in a file name: the MPC splits file names at '-'."""
    for a, b in (("-", " "), ("/", "&"), ("\\", "&"), (":", " ")):
        text = text.replace(a, b)
    return " ".join("".join(c for c in text if c not in '*?"<>|').split())[:60].rstrip(". ")


def write(sdk):
    sys.path.insert(0, str(Path(sdk) / "tools"))
    import presets as sdk_presets

    manifest = sdk_presets.load_manifest(str(HERE))
    uid = sdk_presets.plugin_uid(manifest)
    out = HERE / "build" / sdk_presets.folder_name(manifest) / "Presets"
    out.mkdir(parents=True, exist_ok=True)
    for old in out.glob("*.xpl"):
        old.unlink()
    lab = json.loads(LAB.read_text(encoding="utf-8"))["presets"]
    width = max(3, len(str(len(lab))))
    for number, p in enumerate(lab, 1):
        name, group = part(p["name"]), part(p.get("group") or "Other")
        extra = json.dumps({"preset": p["name"]}).encode("utf-8")
        # the SDK framework's state: version 2, no parameter values, then the plugin's own data
        chunk = b"MPCP" + struct.pack("<III", 2, 0, len(extra)) + extra
        state = sdk_presets.fxb_wrap(chunk, uid, 1000, 1)
        text = sdk_presets.xpl_text(manifest, uid, "", name, state)
        stem = sdk_presets.file_stem(number, "", group, name, width)
        (out / f"{stem}.xpl").write_text(text, encoding="utf-8", newline="\n")
    print(f"made {len(lab)} preset files in {out}")


if __name__ == "__main__":
    write(sys.argv[1])
