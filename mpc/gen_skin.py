#!/usr/bin/env python3
"""Write the touch screens: mpc/skins/ (TUI.json, Q-Links.json and their pictures).

The screens are tables. Values are read and edited in cells; the four Q-Link knobs turn one of four
columns (A to D), which the MPC frames on screen. Nothing here is a drawn knob.

    python3 mpc/gen_skin.py DATA.json       # DATA.json: cargo run -p kd-mpc --example skin_data

mpc/build.py runs both, and the SDK build copies mpc/skins/ into the plugin. Needs Pillow.
"""
import json
import shutil
import re
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

sys.path.insert(0, str(Path(__file__).resolve().parent))
import theme
from theme import DIMGREEN, GREEN, LABEL

OUT = Path(__file__).resolve().parent / "skins"
W, H = 1280, 628

BG = (18, 18, 20)
CARD = (34, 34, 38)
ALT = (42, 42, 47)
HEAD = (48, 48, 54)
LINE = (70, 70, 78)
TXT = (245, 245, 248)
DIM = (140, 140, 150)
FAINT = (92, 92, 100)
COL = [(255, 162, 26), (70, 190, 235), (130, 205, 90), (190, 145, 245)]
LETTERS = "ABCD"

FONT_DIRS = [
    "/usr/share/fonts/truetype/dejavu",
    "/usr/share/fonts/dejavu",
    "/System/Library/Fonts/Supplemental",
    "/Library/Fonts",
]


def font(size, bold=True):
    for name in ["DejaVuSans%s.ttf" % ("-Bold" if bold else ""), "Arial%s.ttf" % (" Bold" if bold else "")]:
        for d in FONT_DIRS:
            if (Path(d) / name).exists():
                return ImageFont.truetype(str(Path(d) / name), size)
    return ImageFont.load_default(size)


def argb(c, a=255):
    return "%02x%02x%02x%02x" % (a, *c)


TINTS = {}  # a column's tinted fill -> the column's colour


def tint(c, a):
    out = tuple(int(c[i] * a + CARD[i] * (1 - a)) for i in range(3))
    TINTS[out] = c
    return out


PIPS = {1: [(2, 2)], 2: [(1, 1), (3, 3)], 3: [(1, 1), (2, 2), (3, 3)],
        4: [(1, 1), (3, 1), (1, 3), (3, 3)], 5: [(1, 1), (3, 1), (2, 2), (1, 3), (3, 3)],
        6: [(1, 1), (3, 1), (1, 2), (3, 2), (1, 3), (3, 3)]}


# the lists the plugin draws itself; the plugin numbers them from 1 in this order (params.rs LIST_KINDS)
LISTS = [("method", "METHOD"), ("shape", "SHAPER"), ("beater", "BEATER"), ("reverb", "REVERB"),
         ("target", "EDITING"), ("steal", "VOICE STEAL"), ("modtarget", "MOD TARGET"), ("modcurve", "MOD CURVE"),
         ("kitgroup", "PRESET GROUP"), ("pattern", "PATTERN")] + [("chain%d" % i, "CHAIN %d" % i) for i in range(1, 9)] + [
         ("mop", "SAMPLE MATH: WHAT"), ("msrc", "SAMPLE MATH: FROM"), ("quirk", "QUIRK")]


def list_of(pid):
    """(list number, element or mod row) that a cell of `pid` opens, or None; 15 = the selected element."""
    ids = [p for p, _ in LISTS]
    per_row = re.fullmatch(r"[em](\d+)_(method|shape|target|curve)", pid)
    if per_row:
        kind = per_row.group(2)
        kind = {"target": "modtarget", "curve": "modcurve"}.get(kind, kind)
        return ids.index(kind) + 1, int(per_row.group(1)) - 1
    stage = re.fullmatch(r"x(\d+)(op|src)", pid)
    if stage:
        return ids.index("m" + stage.group(2)) + 1, int(stage.group(1)) - 1
    return (ids.index(pid) + 1, 15) if pid in ids else None


def die_face(size, face, angle=0):
    """A square button's picture: a die showing `face`, tilted by `angle` degrees."""
    w, h = size
    m = w // 6
    die = Image.new("RGBA", (w - 2 * m, h - 2 * m), (0, 0, 0, 0))
    d = ImageDraw.Draw(die)
    d.rounded_rectangle([0, 0, die.width - 1, die.height - 1], radius=m, fill=(232, 223, 196))
    r = max(2, w // 18)
    for fx, fy in PIPS[face]:
        cx, cy = die.width * fx // 4, die.height * fy // 4
        d.ellipse([cx - r, cy - r, cx + r, cy + r], fill=(20, 20, 24))
    die = die.rotate(angle, resample=Image.BICUBIC, expand=True)
    out = theme.steel(w, h).convert("RGBA")
    theme.key(out, (1, 1, w - 3, h - 3))
    big = Image.new("RGBA", (w * 2, h * 2), (0, 0, 0, 0))  # room for the tilted corners
    big.alpha_composite(die, (w - die.width // 2, h - die.height // 2))
    out.alpha_composite(big.crop((w // 2, h // 2, w // 2 + w, h // 2 + h)))
    return out


def fit(d, text, width, size, bold=True):
    """The size, at most `size`, at which `text` fits a cell `width` wide."""
    while size > 11 and d.textlength(text, font=font(size, bold)) > width - 6:
        size -= 1
    return size


def centred(d, box, text, size=22, fill=TXT, bold=True):
    x, y, w, h = box
    f = font(size, bold)
    size = fit(d, text, w, size, bold)
    f = font(size, bold)
    left, _, right, _ = d.textbbox((0, 0), text, font=f)
    # the height of a capital, not of this text: labels side by side share one baseline
    _, top, _, bottom = d.textbbox((0, 0), "H", font=f)
    d.text((x + (w - (right - left)) / 2 - left, y + (h - (bottom - top)) / 2 - top), text, font=f, fill=fill)


def rect(box):
    return "%d %d %d %d" % box


# ---- widgets -------------------------------------------------------------------------------


def bounds(box, focus="No", when=None):
    b = {
        "version": 2 if when else 1,
        "acceptsHWFocus": focus,
        "showWhenDataModelInvalid": "Show",
        "whenVisible": "Always",
        "boundsType": "Absolute",
        "bounds": rect(box),
    }
    if when:
        b["additionalInvalidatingHandles"] = when
    return b


def entry(name, kind, data, box, handle=None, focus="No", when=None):
    return {
        "version": 2,
        "componentData": {"version": 1, "name": name, "type": kind, "data": data},
        "handle remapping": {"version": 1, "map": [{"key": "Data", "value": handle}] if handle else []},
        "bounds": bounds(box, focus, when),
    }


def background(image="", colour="0"):
    one = {"version": 1, "colour": colour, "image": image}
    return {"version": 1, "focussed": one, "unfocussed": one}


def component(actions, children, ignore=False, image="", colour="0"):
    return {
        "version": 2,
        "actions": actions,
        "backgroundData": background(image, colour),
        "ignoreMousePresses": ignore,
        "disableCoarseDataWheel": False,
        "componentsData": children,
    }


def action(on, handler, handle, extra=""):
    return {"version": 1, "onAction": on, "handler": handler, "handleName": handle, "additionalData": extra}


FOCUS_LOST = [{"version": 1, "onAction": "Focus Lost", "handler": "Focus Lost", "handleName": "Focus Lost", "additionalData": ""}]


def is_row_target(pid):
    return re.fullmatch(r"m\d+_target", pid) is not None


def overlay(kind, data):
    """An overlay as the SDK's own skin writer makes it, on an opaque background."""
    child = entry("overlay", kind, data, (0, 0, 1280, 800))
    child["handle remapping"]["map"] = []
    child["bounds"]["showWhenDataModelInvalid"] = "Show"
    return component([], [child], ignore=True, colour="ff1e1d1e")


# ---- the skin ------------------------------------------------------------------------------


FADER_STEPS = 64  # positions of a drawn fader handle


class Skin:
    def __init__(self, data):
        self.params = data["params"]
        self.methods = data["methods"]
        self.by_id = {p["id"]: p for p in self.params}
        self.parts = {}  # component definitions, by name
        self.seen = {}  # definition JSON -> name
        self.used_choices = set()
        self.faders = {}  # (width, column, bipolar) -> film strip
        self.pages = []
        self.parts["bar"] = overlay(
            "KnobOverlay",
            {"version": 2, "version ": 1, "actions": FOCUS_LOST, "overlayType": "HorizontalBarSlider",
             "scaleType": "Linear", "polarityType": "Unipolar", "showMinusSign": True, "handleName": "Data"},
        )

    def index(self, pid):
        return self.by_id[pid]["index"]

    def handle(self, pid):
        return "Parameter %d" % self.index(pid)

    def when(self, pid, step, steps=None):
        """Visible only while parameter `pid` is at `step`."""
        p = self.by_id[pid]
        if steps is None:
            steps = len(p["choices"]) if p["kind"] == "choice" else int(p["max"] - p["min"]) + 1
        if p["kind"] in ("choice", "bool"):
            self.used_choices.add(pid)
        return ["IndexedEnabling/%d/%d/%s" % (step, steps, self.handle(pid))]

    def define(self, definition):
        key = json.dumps(definition, sort_keys=True)
        if key not in self.seen:
            self.seen[key] = "c%d" % len(self.seen)
            self.parts[self.seen[key]] = definition
        return self.seen[key]

    def page(self, name, key, sub=0):
        page = Page(self, name, key, sub)
        self.pages.append(page)
        return page

    def write(self):
        for page in self.pages:  # first: they add to the parameters that need replacementStrings
            for which in sorted(page.lists):
                page.popup(which)
        replacements = []
        for p in self.params:
            if p["id"] not in self.used_choices:
                continue
            if p["kind"] == "choice":
                names = p["choices"]
            elif p["kind"] == "bool":
                names = ["·", "on"]
            else:  # a whole number that radio buttons set
                names = [str(v) for v in range(int(p["min"]), int(p["max"]) + 1)]
            replacements.append({"key": "Parameter %d" % p["index"], "value": names})
        tabs, maps = [], []
        for page in self.pages:
            tab_bg = "%s.png" % page.slug
            page.image.save(OUT / tab_bg)
            children = [entry("page", "Image", {"version": 2, "imageType": "Regular", "colour": "0", "image": tab_bg}, (0, 0, W, H))]
            tabs.append({
                "version": 1, "tabName": page.name, "fnKeyIndex": page.key, "fnKeySubIndex": page.sub,
                "componentDefinition": component([], children + page.under + page.children, colour=argb(BG)),
                "qlinkBoundsData": [rect(r) for r in page.frames],
            })
            links = {}
            for col in range(4):
                for row, q in enumerate([13 - 0, 9, 5, 1]):
                    pid = page.knobs[col][row] if col < len(page.knobs) and row < len(page.knobs[col]) else None
                    links["Q-Link %d" % (q + col)] = self.index(pid) if pid else -1
            maps.append({"Tab": page.key + 1, "SubTab": page.sub + 1, "Bank Direction": "Column", "Q-Links": links})

        tui = {"pageData": {
            "version": 1,
            "componentDefinitions": {
                "version": 2, "importFiles": [],
                "localComponentDefinitions": [{"key": k, "value": v} for k, v in self.parts.items()],
            },
            "replacementStrings": replacements,
            "info": {"version": 1, "type": "CompleteDescription"},
            "tabs": tabs,
        }}
        # the overlay widgets carry two "version" keys, which a dict cannot hold
        text = json.dumps(tui, ensure_ascii=False, indent=1).replace('"version ":', '"version":')
        (OUT / "TUI.json").write_text(text, encoding="utf-8")

        program = ["master", "knob", "wheel", "preset", "el", "gain", "dur", "pan",
                   "hardness", "tone", "rvmix", "rvtime", "apdepth", "swing", "duck", "pscale"]
        qlinks = {
            "version": 4,
            "info": {"version": 1, "type": "CompleteDescription"},
            "Screen Mode Q-Links": {"version": 4, "map": maps},
            "Program Mode Q-Links": {"Q-Link %d" % (i + 1): self.index(p) for i, p in enumerate(program)},
        }
        (OUT / "Q-Links.json").write_text(json.dumps(qlinks, indent=1), encoding="utf-8")


class Page:
    def __init__(self, skin, name, key, sub):
        self.skin, self.name, self.key, self.sub = skin, name, key, sub
        self.slug = "%s%d" % (name.lower().replace(" ", "_"), sub)
        self.image = theme.console(W, H)
        self.d = ImageDraw.Draw(self.image)
        self.under = []  # highlights, below every value
        self.children = []
        self.frames = []  # the four Q-Link columns, A to D
        self.knobs = []  # per column, up to four parameter ids
        self.pictures = 0
        self.lists = set()  # choice lists this page can open

    # -- painted on the background
    def title(self, text):
        width = int(self.d.textlength(text, font=font(24))) + 40
        theme.plate(self.image, (16, 6, width, 34))
        centred(self.d, (16, 6, width, 34), text, 24, theme.INK)

    def box(self, box, text=None, fill=CARD, colour=TXT, size=22, bold=True):
        x, y, w, h = box
        inner = (x + 1, y + 1, w - 3, h - 3)
        if fill == HEAD and colour == DIM:  # a table's column heading
            theme.screen(self.image, inner, 3, lift=16)
            colour = LABEL
        elif fill == HEAD:
            theme.key(self.image, inner)
        elif fill in (CARD, ALT):
            theme.screen(self.image, inner, lift=8 if fill == ALT else 0)
        elif text is not None:  # a column's name
            room = w - self.d.textlength(text, font=font(size, bold))
            lamps = TINTS.get(fill) if room >= 80 else None  # lamps only where the name leaves them room
            theme.plate(self.image, inner, lamps, None if lamps else TINTS.get(fill))
            colour = theme.INK
        else:
            theme.screen(self.image, inner)
        if text is not None:
            centred(self.d, box, text, size, colour, bold)

    def picture(self, size, paint):
        self.pictures += 1
        name = "%s_%d.png" % (self.slug, self.pictures)
        img = Image.new("RGBA", size, (0, 0, 0, 0))
        paint(ImageDraw.Draw(img))
        img.save(OUT / name)
        return name

    def image_at(self, name, box, when=None, under=True):
        e = entry("picture", "Image", {"version": 2, "imageType": "Regular", "colour": "0", "image": name}, box, when=when)
        (self.under if under else self.children).append(e)

    # -- live
    def label(self, pid, box, size=24, colour=GREEN, when=None):
        p = self.skin.by_id[pid]
        # a mod target's text is the plugin's own: the parameter's name for that row's method
        if p["kind"] in ("choice", "bool") and not is_row_target(pid):
            self.skin.used_choices.add(pid)
        data = {"version": 1, "textStyle": self.style(size, colour), "type": "Value", "handleName": "Data"}
        self.children.append(entry("value", "Label", data, box, self.skin.handle(pid), when=when))

    def style(self, size, colour):
        return {"version": 1, "font": {"version": 1, "name": "Titillium Web", "style": "SemiBold", "height": float(size)},
                "colour": argb(colour), "justification": "horizontallyCentred verticallyCentred", "case": "Original"}

    def cell(self, pid, box, widget, qlink=None, when=None):
        """A control filling `box`, with `widget` (kind, data) under the finger or mouse. Touching it also
        picks the Q-Link column of `qlink`; a double tap on a number opens the big editor."""
        _, _, w, h = box
        ring = entry("focus", "Focus", {"version": 1, "backgroundColour": "19ffffff", "outlineColour": "ffffffff",
                                        "backgroundInset": 2.0, "outlineThickness": 2.0}, (0, 0, w, h))
        ring["bounds"]["whenVisible"] = "WhenFocussed"
        children = [ring]  # first, so that it never takes the taps
        if widget:
            children.append(entry("control", widget[0], widget[1], (0, 0, w, h)))
        actions = []
        if qlink:
            actions.append(action("Mouse Down", "Q-Link", self.skin.handle(qlink)))
        if widget and widget[0] == "Knob" and self.skin.by_id[pid]["kind"] != "choice":
            actions.append(action("Double Click", "Show Overlay", "Data", "bar"))
            actions.append(action("Enter Pressed", "Show Overlay", "Data", "bar"))
        name = self.skin.define(component(actions, children))
        self.children.append(entry("cell", name, {"version": 1, "handleName": "Data"}, box, self.skin.handle(pid), "Yes", when))

    def tap(self, pid, box, qlink=None):
        """An invisible button: a tap or click flips a switch (and runs a momentary action)."""
        data = {"version": 2, "onImage": "hit_area.png", "offImage": "hit_area.png", "buttonId": 1,
                "numButtonsInGroup": 1, "handleName": "Data", "gestureBehaviour": "Instant"}
        self.skin.used_choices.add(pid)
        self.cell(pid, box, ("Button", data), qlink)

    def value(self, pid, box, size=24, qlink=None, colour=GREEN, when=None):
        """A value that is changed in place: numbers by dragging up and down (a double tap opens the
        MPC's big editor), lists by a tap, which opens a list the plugin draws itself (the desktop app
        draws the MPC's own lists without their names), switches by a tap."""
        kind = self.skin.by_id[pid]["kind"]
        if kind == "bool":
            self.label(pid, box, size, colour, when)
            self.tap(pid, box, qlink)
            return
        if kind == "choice":
            if not is_row_target(pid):
                self.skin.used_choices.add(pid)
            listed = list_of(pid)
            if listed:
                which, at = listed
                self.label(pid, box, size, colour, when)
                self.lists.add(which)
                self.skin.used_choices.add("pick")
                steps = len(LISTS) * 16 + 16
                tap = {"version": 2, "onImage": "hit_area.png", "offImage": "hit_area.png", "buttonId": which * 16 + at,
                       "numButtonsInGroup": steps, "handleName": "Data", "gestureBehaviour": "Instant"}
                self.cell("pick", box, ("Button", tap), qlink, when=when)
                return
        data = {"version": 4, "knobType": "ValueSlider", "textStyle": self.style(size, colour),
                "dragOrientation": "Vertical", "handleName": "Data"}
        self.cell(pid, box, ("Knob", data), qlink, when=when)

    def popup(self, which):
        """The list `which`, drawn over the whole page while it is open: a tap sets the value (and the
        plugin closes the list), CLOSE or a tap on the current value just closes it."""
        pid, title = LISTS[which - 1]
        names = self.skin.by_id[pid]["choices"]
        cols = 2 if len(names) <= 8 else 4 if len(names) <= 16 else 5
        rows = (len(names) + cols - 1) // cols
        w, h = 1240 // cols, min(96, 480 // rows)
        cells = [(20 + (i % cols) * w, 80 + (i // cols) * h, w - 8, h - 8) for i in range(len(names))]
        close = (1060, 12, 200, 56)

        back = theme.console(W, H)
        d = ImageDraw.Draw(back)
        d.text((24, 22), title, font=font(30), fill=theme.AMBER)
        targets = pid == "modtarget"  # past gain and attack, named by the row's method (below)
        shown = 2 if targets else len(names)
        for (x, y, cw, ch), name in list(zip(cells, names))[:shown] + [(close, "CLOSE")]:
            theme.key(back, (x, y, cw, ch))
            centred(d, (x, y, cw, ch), name, 26 if cols < 5 else 21, TXT)
        name = "list%d.png" % which
        back.save(OUT / name)
        is_open = self.skin.when("popup", which, len(LISTS) + 1)
        self.image_at(name, (0, 0, W, H), is_open, under=False)
        if targets:
            for m, slots in enumerate(self.skin.methods):
                sheet = Image.new("RGBA", (W, H), (0, 0, 0, 0))
                sd = ImageDraw.Draw(sheet)
                for (x, y, cw, ch), name in zip(cells[2:], slots):
                    theme.key(sheet, (x, y, cw, ch))
                    centred(sd, (x, y, cw, ch), name, 24, TXT)
                sheet.save(OUT / ("targets%d.png" % m))
                self.image_at("targets%d.png" % m, (0, 0, W, H), is_open + self.skin.when("rowmethod", m), under=False)
        for i, ((x, y, cw, ch), text) in enumerate(zip(cells, names)):
            picture = "list%d_%d.png" % (which, i)
            if targets:  # see-through, so that the name under it stays
                lit = Image.new("RGBA", (cw, ch), theme.AMBER + (60,))
                ImageDraw.Draw(lit).rectangle([0, 0, cw - 1, ch - 1], outline=theme.AMBER + (255,), width=4)
            else:
                lit = Image.new("RGBA", (cw, ch), (0, 0, 0, 0))
                theme.key(lit, (0, 0, cw, ch), lit=True)
                centred(ImageDraw.Draw(lit), (0, 0, cw, ch), text, 26 if cols < 5 else 21, (10, 10, 12))
            lit.save(OUT / picture)
            self.radio(pid, (x, y, cw, ch), i, len(names), picture, when=is_open)
            # the value it already has sends no change, so this closes the list for it
            self.radio("popup", (x, y, cw, ch), 0, len(LISTS) + 1,
                       when=is_open + self.skin.when(pid, i, len(names)))
        self.radio("popup", close, 0, len(LISTS) + 1, when=is_open)

    def radio(self, pid, box, step, steps, lit=None, when=None):
        """A tap sets `pid` to `step` of `steps`; `lit` is the picture drawn while it is there."""
        data = {"version": 2, "onImage": lit or "hit_area.png", "offImage": "hit_area.png", "buttonId": step,
                "numButtonsInGroup": steps, "handleName": "Data", "gestureBehaviour": "Instant"}
        self.skin.used_choices.add(pid)
        self.children.append(entry("radio", "Button", data, box, self.skin.handle(pid), "Yes", when))

    def selector(self, pid, box, step, steps, text, size=20):
        x, y, w, h = box
        self.box(box, text, HEAD, TXT, size)

        def paint(d):
            theme.key(d._image, (1, 1, w - 3, h - 3), lit=True)
            centred(ImageDraw.Draw(d._image), (0, 0, w, h), text, size, theme.INK)

        self.radio(pid, box, step, steps, self.picture((w, h), paint))

    def button(self, pid, box, text, size=19):
        """A momentary action or an on/off switch with its caption."""
        x, y, w, h = box
        self.box(box, text, HEAD, TXT, size)
        p = self.skin.by_id[pid]
        momentary = pid in ("prev", "next", "rndpreset", "init", "reroll", "adopt", "rndmods", "clrmods", "rndwheel",
                            "clrwheel", "kitstore", "kitpreset", "kitclear", "autokit", "clrkit", "clrlocks",
                            "clrpat", "cpypat", "rndpat", "capture", "rerollback", "modsback", "bprev", "bnext",
                            "mprev", "mnext", "sprev", "snext", "chaos")
        if not momentary and p["kind"] == "bool":
            def paint(d):
                theme.key(d._image, (1, 1, w - 3, h - 3), lit=True)
                centred(ImageDraw.Draw(d._image), (0, 0, w, h), text, size, theme.INK)

            self.image_at(self.picture((w, h), paint), box, self.skin.when(pid, 1, 2), under=False)
        self.tap(pid, box)

    def field(self, pid, box, caption, size=28):
        """A title-bar cell: caption on the left, value on the right."""
        x, y, w, h = box
        half = w * 45 // 100
        self.box(box, None, CARD)
        centred(self.d, (x, y, half, h), caption, 17, LABEL)
        self.value(pid, (x + half, y, w - half, h), size)

    def dice(self, pid, box):
        """A square button showing a die: a tap runs the random action `pid`."""
        x, y, w, h = box
        self.box(box, None, HEAD)
        face = die_face((w, h), 5)
        self.image.paste(face, (x, y), face)
        # while it rolls, the plugin steps `die` through these tilted faces
        die = "moddie" if pid == "rndmods" else "wheeldie"
        for step, (face, angle) in enumerate([(2, 18), (6, 40), (3, -28), (1, -12), (4, 8)], 1):
            img = die_face((w, h), face, angle)
            frame = self.picture((w, h), lambda d, img=img: d._image.paste(img, (0, 0)))
            self.image_at(frame, box, self.skin.when(die, step, 6), under=False)
        self.tap(pid, box)

    def switch(self, pid, box, qlink):
        """A large switch that reads OFF or ON."""
        x, y, w, h = box
        def face(im, at_x, at_y, on):
            theme.screen(im, (at_x + 1, at_y + 1, w - 3, h - 3))
            theme.lamp(im, at_x + 26, at_y + h // 2, GREEN, on, 10)
            centred(ImageDraw.Draw(im), (at_x, at_y, w, h), "ON" if on else "OFF", 30, GREEN if on else DIMGREEN)

        face(self.image, x, y, False)

        def paint(d):
            face(d._image, 0, 0, True)

        self.image_at(self.picture((w, h), paint), box, self.skin.when(pid, 1, 2), under=False)
        self.tap(pid, box, qlink)

    def frame(self, box, ids):
        self.frames.append(box)
        self.knobs.append(ids)

    def cards(self, cards, bars=True):
        """Four cards of four values; each card is one Q-Link column."""
        for c, (title, rows) in enumerate(cards):
            x = 10 + c * 316
            self.box((x, 48, 310, 46), "%s  %s" % (LETTERS[c], title), tint(COL[c], 0.55), size=23)
            for r, row in enumerate(rows):
                y = 98 + r * 130
                if row is None:
                    continue
                pid, name = row
                self.box((x, y, 310, 124), None, tint(COL[c], 0.14))
                self.d.rectangle([x, y, x + 5, y + 122], fill=COL[c])
                if name:
                    self.d.text((x + 18, y + 8), name, font=font(20, False), fill=LABEL)
                self.d.text((x + 284, y + 8), str(r + 1), font=font(18), fill=COL[c])
                kind = self.skin.by_id[pid]["kind"]
                self.value(pid, (x + 6, y + 34, 302, 62), 64 if kind != "choice" else 46, qlink=pid)
                if bars and kind in ("float", "int"):
                    self.bar(pid, (x + 20, y + 102, 270, 10), c)
            self.frame((x, 98, 310, 516), [r[0] if r else None for r in rows])

    def bar(self, pid, box, c, bipolar=False):
        x, y, w, h = box
        theme.slot(self.image, (x, y + h // 2 - 4, w, 8))
        tall = 22
        key = (w, c, bipolar)
        if key not in self.skin.faders:
            name = "fader_%d.png" % len(self.skin.faders)
            sheet = Image.new("RGBA", (w, tall * FADER_STEPS), (0, 0, 0, 0))
            for i in range(FADER_STEPS):
                theme.fader(sheet, (0, i * tall, w, tall), i / (FADER_STEPS - 1), COL[c], bipolar)
            sheet.save(OUT / name)
            self.skin.faders[key] = name
        strip_data = {"version": 2, "imageType": "FilmStrip", "colour": "0", "image": self.skin.faders[key],
                      "numFrames": FADER_STEPS, "handleName": "Data"}
        self.children.append(entry("fader", "Image", strip_data, (x, y + h // 2 - tall // 2, w, tall),
                                   self.skin.handle(pid)))
        data = {"version": 2, "sliderType": "ColourBar", "direction": "Horizontal", "backgroundColour": "00000000",
                "outlineColour": "00000000", "valueColour": "00000000", "isBipolar": bipolar, "handleName": "Data"}
        self.children.append(entry("bar", "Slider", data, box, self.skin.handle(pid)))


# ---- pages ---------------------------------------------------------------------------------


BARS, DOTS, LEVELS = 64, 32, 32  # crates/kd-mpc/src/scope.rs
DRY_COL = (93, 100, 110)


def strip(p, pids, boxes, frames, paint):
    """A row of film strips, one per parameter: the picture follows the parameter's value."""
    w, h = boxes[0][2], boxes[0][3]

    def draw(d):
        for level in range(frames):
            paint(d, level, level * h, w, h)

    name = p.picture((w, h * frames), draw)
    data = {"version": 2, "imageType": "FilmStrip", "colour": "0", "image": name, "numFrames": frames,
            "handleName": "Data"}
    for pid, box in zip(pids, boxes):
        p.children.append(entry("strip", "Image", data, box, p.skin.handle(pid)))


def waveform(p, prefix, x, y, step, width, height, colour):
    """The last hit's waveform: `BARS` bars mirrored about the middle."""
    def bar(d, level, top, w, h):
        half = max(1, round(level / (LEVELS - 1) * (h / 2 - 1)))
        d.rectangle([0, top + h // 2 - half, w - 1, top + h // 2 + half - 1], fill=colour + (255,))

    strip(p, ["%s%d" % (prefix, i + 1) for i in range(BARS)],
          [(x + i * step, y, width, height) for i in range(BARS)], LEVELS, bar)


def curve_dots(p, x, y, size):
    """In (left to right) against out (bottom to top); a parameter of 0 has no dot."""
    cell = size // DOTS

    def dot(d, level, top, w, h):
        if level:
            at = top + round((1 - (level - 1) / (LEVELS - 1)) * (h - 5))
            d.rectangle([0, at, w - 1, at + 4], fill=COL[0] + (255,))

    strip(p, ["cv%d" % (i + 1) for i in range(DOTS)],
          [(x + i * cell, y, cell, size) for i in range(DOTS)], LEVELS + 1, dot)


def perform_page(s):
    """The first screen: Aphex, beater and variation, one Q-Link column each; presets along the top."""
    p = s.page("PERFORM", 0)
    p.button("prev", (10, 6, 70, 56), "<", 30)
    p.box((82, 6, 420, 56))
    p.value("preset", (82, 6, 420, 56), 34, qlink="preset")
    p.button("next", (504, 6, 70, 56), ">", 30)
    p.button("rndpreset", (580, 6, 150, 56), "RANDOM", 22)
    p.field("master", (738, 6, 188, 56), "master", 32)
    p.field("rvmix", (932, 6, 188, 56), "reverb", 32)
    p.box((1126, 6, 146, 56))
    waveform(p, "wv", 1135, 9, 2, 2, 50, COL[0])
    columns = [
        ("APHEX", [("aphex", "aphex"), ("apdepth", "depth"), ("apseed", "seed"), ("apbeat", "beaters")],
         [("reroll", "REROLL"), ("rerollback", "BACK"), ("adopt", "ADOPT")]),
        ("BEATER", [("beater", "beater"), ("hardness", "hardness"), ("layer", "tick"), ("tone", "tone")],
         [("bprev", "PREV"), ("bnext", "NEXT")]),
        ("VARIATION", [("knob", "mod knob"), ("modmax", "range"), ("modcount", "rows"), ("wheel", "beater wheel")],
         [("modsback", "BACK"), ("clrmods", "CLEAR")]),
    ]
    width = 418
    for c, (title, rows, buttons) in enumerate(columns):
        x = 10 + c * (width + 3)
        hint = "   \u00b7   double tap: chaos" if title == "VARIATION" else ""  # says where the hidden one is
        p.box((x, 68, width, 34), "%s  %s%s" % (LETTERS[c], title, hint), tint(COL[c], 0.6), size=21)
        if title == "VARIATION":
            p.tap("chaos", (x, 68, width, 34))  # hidden: a double tap rolls chaos
        for r, (pid, name) in enumerate(rows):
            y = 104 + r * 86
            p.box((x, y, width, 86), None, tint(COL[c], 0.14))
            p.d.rectangle([x, y, x + 5, y + 83], fill=COL[c])
            p.d.text((x + 16, y + 8), name, font=font(19, False), fill=LABEL)
            # the mod knob and beater wheel have a dice (new random table) square to their right
            dice = {"knob": "rndmods", "wheel": "rndwheel"}.get(pid)
            side = 84 if dice else 0
            p.d.text((x + width - 26 - side, y + 8), str(r + 1), font=font(17), fill=COL[c])
            if s.by_id[pid]["kind"] == "bool":
                p.switch(pid, (x + 130, y + 10, width - 170, 66), pid)
            else:
                p.value(pid, (x + 130, y + 4, width - 170 - side, 64), 56, qlink=pid)
            if s.by_id[pid]["kind"] in ("float", "int"):
                p.bar(pid, (x + 16, y + 70, width - 34 - side, 8), c)
            if dice:
                p.dice(dice, (x + width - 82, y + 3, 80, 80))
        p.frame((x, 104, width, 344), [pid for pid, _ in rows])
        bw = width // len(buttons)
        for k, (pid, text) in enumerate(buttons):
            p.button(pid, (x + k * bw, 450, bw, 66), text, 24)
    p.frame((10, 6, 1110, 56), ["preset", "master", "rvmix"])
    p.d.text((18, 524), "ELEMENTS  tap to switch on or off", font=font(17), fill=LABEL)
    for e in range(10):
        x = 10 + e * 126
        on, method = "e%d_on" % (e + 1), "e%d_method" % (e + 1)
        theme.key(p.image, (x + 1, 549, 121, 71))
        theme.lamp(p.image, x + 18, 566, theme.AMBER, False)

        def paint(d, e=e):
            theme.lamp(d._image, 18, 18, theme.AMBER, True)

        centred(p.d, (x, 552, 124, 26), str(e + 1), 18, TXT)
        p.image_at(p.picture((124, 74), paint), (x, 548, 124, 74), s.when(on, 1, 2))
        p.label(method, (x, 582, 124, 32), 30, DIMGREEN, when=s.when(on, 0, 2))
        p.label(method, (x, 582, 124, 32), 30, GREEN, when=s.when(on, 1, 2))
        p.tap(on, (x, 548, 124, 74))


def preset_page(s):
    p = s.page("PRESET", 1)
    p.title("PRESET")
    p.cards([
        ("sound", [("preset", "preset"), ("master", "master"), ("knob", "mod knob"), ("wheel", "beater wheel")]),
        ("editing", [("el", "element"), ("kitkey", "kit key"), ("target", "editing"), ("kiton", "kit on")]),
    ])
    for r, (pid, text) in enumerate([("prev", "PREV"), ("next", "NEXT"), ("rndpreset", "RANDOM"), ("init", "INIT PATCH")]):
        p.button(pid, (646, 98 + r * 130, 624, 124), text, 34)


ELEMENT_COLUMNS = [  # id, heading, width, Q-Link column, knob
    ("on", "on", 62, 2, 0), ("method", "method", 160, 2, 1), ("gain", "gain", 108, 0, 0), ("delay", "delay ms", 108, 0, 1),
    ("dur", "length ms", 118, 0, 2), ("attack", "attack ms", 108, 0, 3), ("shape", "shaper", 138, 1, 0),
    ("amt", "amt", 104, 1, 1), ("pan", "pan", 118, 1, 2), ("width", "width", 112, 1, 3),
]
SELECTED_PROXY = {"on": "el_on", "method": "method", "gain": "gain", "delay": "delay", "dur": "dur", "attack": "attack",
                  "shape": "shape", "amt": "shape_amt", "pan": "pan", "width": "width"}


def elements_page(s):
    p = s.page("ELEMENTS", 2)
    p.title("ELEMENTS")
    for i, (pid, text) in enumerate([("mprev", "< METHOD"), ("mnext", "METHOD >"),
                                     ("sprev", "< SHAPER"), ("snext", "SHAPER >")]):
        p.button(pid, (240 + i * 130 + (10 if i > 1 else 0), 4, 126, 40), text, 18)
    p.field("target", (780, 4, 240, 40), "editing")
    p.button("plock", (1030, 4, 240, 40), "P-LOCK")
    top, row_h, left, num = 122, 50, 10, 66
    p.box((left, 48, num, 72), "#", HEAD, DIM, 18)
    xs, x = {}, left + num
    for pid, heading, width, col, _ in ELEMENT_COLUMNS:
        xs[pid] = (x, width)
        p.box((x, 48, width, 40), heading, tint(COL[col], 0.45), size=19)
        x += width
    for col, ids, text in [(2, ("on", "method"), "C"), (0, ("gain", "attack"), "A"), (1, ("shape", "width"), "B")]:
        x0 = xs[ids[0]][0]
        x1 = sum(xs[ids[1]])
        p.box((x0, 90, x1 - x0, 30), text, tint(COL[col], 0.55), size=17)
    right = x

    # the selected row's highlight, one picture per Q-Link column so each stays inside its frame
    def number(d):
        d.rectangle([0, 0, num - 2, row_h - 2], outline=COL[3], width=3)
        d.rectangle([0, 0, 4, row_h - 2], fill=COL[3])
        d.text((6, 3), "1", font=font(13), fill=COL[3])

    lit = [(left, num, p.picture((num, row_h), number))]
    for c in range(3):
        cells = [(pid, width, knob) for pid, _, width, col, knob in ELEMENT_COLUMNS if col == c]
        x0, wide = xs[cells[0][0]][0], sum(width for _, width, _ in cells)

        def paint(d, c=c, cells=cells, x0=x0):
            for pid, width, knob in cells:
                cx = xs[pid][0] - x0
                d.rectangle([cx, 0, cx + width - 2, row_h - 2], fill=COL[c] + (55,))
                d.rectangle([cx, 0, cx + 4, row_h - 2], fill=COL[c])
                d.text((cx + 9, 3), str(knob + 1), font=font(13), fill=COL[c])

        lit.append((x0, wide, p.picture((wide, row_h), paint)))
    for r in range(10):
        y = top + r * row_h
        p.box((left, y, num, row_h), None, HEAD)
        for pid, _, width, _, _ in ELEMENT_COLUMNS:
            p.box((xs[pid][0], y, width, row_h), None, CARD)
        for x0, wide, name in lit:
            p.image_at(name, (x0, y, wide, row_h), s.when("el", r, 10))
        centred(p.d, (left, y, num, row_h), str(r + 1), 22)
        # the row number points the knobs at a row; editing any of its cells does too
        p.radio("el", (left, y, num, row_h), r, 10)
        for pid, _, width, col, _ in ELEMENT_COLUMNS:
            first = {0: "gain", 1: "shape", 2: "el_on"}[col]
            cell, box = "e%d_%s" % (r + 1, pid), (xs[pid][0], y, width, row_h)
            if pid == "on":
                p.value(cell, box, 31, qlink=first)
                continue
            # dim while the element is off
            on = "e%d_on" % (r + 1)
            p.value(cell, box, 31, qlink=first, colour=DIMGREEN, when=s.when(on, 0, 2))
            p.value(cell, box, 31, qlink=first, when=s.when(on, 1, 2))
    for col in range(3):
        ids = [None] * 4
        for pid, _, _, c, knob in ELEMENT_COLUMNS:
            if c == col:
                ids[knob] = SELECTED_PROXY[pid]
        cs = [xs[pid] for pid, _, _, c, _ in ELEMENT_COLUMNS if c == col]
        p.frame((cs[0][0], 48, sum(w for _, w in cs), 574), ids)
    p.frame((left, 48, num, 574), ["el"])


def params_page(s, sub):
    p = s.page("PARAMS", 3, sub)
    p.title("PARAMS %d/2" % (sub + 1))
    for e in range(10):
        p.selector("el", (240 + e * 62, 4, 60, 40), e, 10, str(e + 1))
    p.button("mprev", (880, 4, 66, 40), "<", 24)
    p.field("method", (950, 4, 250, 40), "method")
    p.button("mnext", (1204, 4, 66, 40), ">", 24)
    first = sub * 16
    columns = []
    for c in range(4):
        rows = []
        for r in range(4):
            slot = first + c * 4 + r
            rows.append(("p%d" % (slot + 1), "") if slot < 25 else None)
        if any(rows):
            columns.append(("params %d-%d" % (first + c * 4 + 1, min(25, first + c * 4 + 4)), rows))
    p.cards(columns)
    # the parameter names follow the element's method: one transparent sheet of names per method
    for m, names in enumerate(s.methods):
        here = names[first:first + 16]
        if not here:
            continue

        def paint(d, here=here):
            for i, name in enumerate(here):
                d.text((i // 4 * 316 + 18, (i % 4) * 130 + 8), name, font=font(21, False), fill=LABEL)

        # under the cells: a picture on top would take their taps and drags
        p.image_at(p.picture((1260, 520), paint), (10, 98, 1260, 520), s.when("method", m))


def sound_page(s):
    p = s.page("SOUND", 4)
    p.title("SOUND")
    p.field("steal", (300, 4, 340, 40), "voice steal", 28)
    p.button("reroll", (660, 4, 190, 40), "REROLL")
    p.button("adopt", (860, 4, 190, 40), "ADOPT NOTE")
    p.button("plock", (1060, 4, 210, 40), "P-LOCK")
    p.cards([
        ("BEATER", [("beater", "beater"), ("hardness", "hardness"), ("layer", "tick"), ("tone", "tone")]),
        ("REVERB", [("reverb", "type"), ("rvtime", "time s"), ("rvmix", "mix"), ("rvdamp", "damp")]),
        ("APHEX", [("aphex", "aphex"), ("apseed", "seed"), ("apdepth", "depth"), ("apbeat", "beaters")]),
        ("OUTPUT", [("master", "master"), ("choke", "choke group"), ("duck", "duck"), ("pscale", "pitch scale")]),
    ])


def fx_page(s):
    """The effects on the whole sound: grains with freeze, the tuned comb and the reverb."""
    p = s.page("SOUND", 4, 1)
    p.title("FX")
    p.cards([
        ("GRAINS", [("gramt", "amount"), ("grsize", "size ms"), ("grdens", "grains per s"), ("grspray", "spray ms")]),
        ("GRAIN PITCH", [("grjit", "jitter cents"), ("grrev", "reverse"), ("groct", "octave up"), ("grfreeze", "freeze")]),
        ("TUNE", [("tnamt", "amount"), ("tnnote", "note"), ("tnring", "ring")]),
        ("REVERB", [("reverb", "type"), ("rvtime", "time s"), ("rvmix", "mix"), ("rvdamp", "damp")]),
    ])


def math_page(s):
    """The hidden sample math: blank until a double tap on its FX title. Columns A to D are four chained
    steps (one Q-Link column each), the fifth is the quirk."""
    p = s.page("SOUND", 4, 2)
    p.title("FX")
    top = [("mdice", "DICE"), ("mundo", "UNDO"), ("moff", "ALL OFF")]
    starts = ["DIFFERENCE", "FUZZ", "TAIL CUTTER", "FOLD", "EDGE", "TUNED COMB", "DUST"]  # fx.rs STARTS
    top += [("mst%d" % (i + 1), text) for i, text in enumerate(starts)]
    size = min(fit(p.d, text, 113, 17) for _, text in top)  # one size for the whole row
    for i, (pid, text) in enumerate(top):
        p.button(pid, (100 + i * 117, 4, 113, 40), text, size)
    # the pictures: in to out, and the last hit before (grey) and after (orange) the effects
    p.box((10, 50, 138, 132))
    p.d.line([15, 116, 142, 116], fill=(70, 70, 82))
    p.d.line([79, 52, 79, 179], fill=(70, 70, 82))
    p.d.line([15, 179, 142, 53], fill=(70, 70, 82))
    curve_dots(p, 15, 52, 128)
    p.box((152, 50, 1118, 132))
    waveform(p, "dw", 167, 54, 17, 15, 124, DRY_COL)
    waveform(p, "wv", 171, 54, 17, 7, 124, COL[0])
    for c in range(5):
        x = 10 + c * 253
        p.box((x, 186, 248, 32))
        p.label("fm%d" % (c + 1), (x, 186, 248, 32), 26)
    columns = [("A", ["x1op", "x1src", "x1k", "x1amt"]), ("B", ["x2op", "x2src", "x2k", "x2amt"]),
               ("C", ["x3op", "x3src", "x3k", "x3amt"]), ("D", ["x4op", "x4src", "x4k", "x4amt"]),
               ("QUIRK", ["quirk", "qamt", "qspeed", "qmix"])]
    for c, (title, ids) in enumerate(columns):
        x = 10 + c * 253
        colour = COL[c] if c < 4 else TXT
        p.box((x, 222, 248, 30), title, tint(colour, 0.55 if c < 4 else 0.2), size=19)
        names = ["quirk", "amount", "speed", "mix"] if c == 4 else ["what", "from", "back", "amount"]
        for r, (pid, name) in enumerate(zip(ids, names)):
            y = 256 + r * 93
            p.box((x, y, 248, 91), None, tint(colour, 0.14 if c < 4 else 0.08))
            p.d.rectangle([x, y, x + 5, y + 89], fill=colour)
            p.d.text((x + 16, y + 4), name, font=font(17, False), fill=LABEL)
            p.value(pid, (x + 6, y + 24, 240, 62), 34, qlink=pid if c < 4 else None)
        if c < 4:
            p.frame((x, 256, 248, 370), ids)

    # closed: a cover over everything but the title, which opens it with a double tap
    def paint(d):
        d._image.paste(theme.console(W, H).convert("RGBA"), (0, 0))
        theme.plate(d._image, (16, 6, 66, 34))
        cover = ImageDraw.Draw(d._image)
        centred(cover, (16, 6, 66, 34), "FX", 24, theme.INK)
        cover.rounded_rectangle([10, 2, 88, 45], 6, outline=theme.AMBER, width=2)
        cover.text((14, 56), "double tap FX to open the function builder", font=font(22), fill=theme.AMBER)

    p.image_at(p.picture((W, 628), paint), (0, 0, W, 628), s.when("mathopen", 0, 2), under=False)
    p.tap("mathtap", (0, 0, 92, 46))


def mod_page(s):
    p = s.page("MOD", 5)
    for x, pid, caption in [(10, "knob", "knob"), (204, "modcount", "count"), (354, "modmax", "range")]:
        p.field(pid, (x, 4, 146, 40), caption, 28)
    p.dice("rndmods", (160, 4, 40, 40))
    p.button("clrmods", (504, 4, 160, 40), "CLEAR", 16)
    p.field("wheel", (674, 4, 146, 40), "wheel", 28)
    p.field("wheelkinds", (868, 4, 146, 40), "kinds", 28)
    p.dice("rndwheel", (824, 4, 40, 40))
    p.button("clrwheel", (1130, 4, 140, 40), "CLEAR WHEEL", 16)
    columns = [("#", 50), ("used", 58), ("elem", 62), ("target", 138), ("depth", 228), ("curve", 92)]
    for half in range(2):
        x = 10 + half * 635
        for name, width in columns:
            p.box((x, 48, width, 38), name, HEAD, DIM, 17)
            x += width
    for r in range(16):
        half, row = divmod(r, 8)
        col = half * 2 + row // 4
        knob = row % 4
        x, y = 10 + half * 635, 88 + row * 66 + (8 if row >= 4 else 0)
        n = r + 1
        p.box((x, y, 50, 66), str(n), HEAD, TXT, 21)
        x += 50
        used = "m%d_used" % n

        def rows_value(pid, box, size, qlink=None):  # dim while the row is unused
            p.value(pid, box, size, qlink=qlink, colour=DIMGREEN, when=s.when(used, 0, 2))
            p.value(pid, box, size, qlink=qlink, when=s.when(used, 1, 2))

        p.box((x, y, 58, 66))
        p.value(used, (x, y, 58, 66), 31)
        x += 58
        for pid, width in [("m%d_el" % n, 62), ("m%d_target" % n, 138)]:
            p.box((x, y, width, 66))
            rows_value(pid, (x, y, width, 66), 27 if pid.endswith("target") else 31)
            x += width
        depth = "m%d_depth" % n
        p.box((x, y, 228, 66), None, tint(COL[col], 0.24))
        p.d.rectangle([x, y, x + 4, y + 64], fill=COL[col])
        p.d.text((x + 9, y + 3), str(knob + 1), font=font(13), fill=COL[col])
        if knob == 0:
            p.d.text((x + 204, y + 4), LETTERS[col], font=font(19), fill=COL[col])
        rows_value(depth, (x + 10, y, 80, 66), 34, qlink=depth)
        p.bar(depth, (x + 96, y + 28, 118, 10), col, bipolar=True)
        x += 228
        p.box((x, y, 92, 66))
        rows_value("m%d_curve" % n, (x, y, 92, 66), 29)
    for col in range(4):
        half, block = divmod(col, 2)
        x = 10 + half * 635 + 50 + 58 + 62 + 138
        ids = ["m%d_depth" % (half * 8 + block * 4 + k + 1) for k in range(4)]
        p.frame((x, 88 + block * 272, 228, 264), ids)


def kit_page(s):
    p = s.page("KIT", 6)
    p.title("KIT")
    p.button("kiton", (130, 4, 140, 40), "KIT ON")
    p.field("target", (280, 4, 240, 40), "editing", 28)
    p.field("preset", (530, 4, 420, 40), "preset", 28)
    p.field("kitgroup", (960, 4, 310, 40), "group", 28)
    for i, (pid, text) in enumerate([("kitstore", "STORE NOTE"), ("kitpreset", "PRESET > KEY"), ("kitclear", "CLEAR KEY"),
                                     ("autokit", "AUTO KIT"), ("clrkit", "CLEAR KIT")]):
        p.button(pid, (10 + i * 253, 48, 249, 40), text)
    key = s.by_id["kitkey"]
    lo, count = int(key["min"]), int(key["max"] - key["min"]) + 1
    cw, ch = 157, 65
    for k in range(count):
        row, col = divmod(k, 8)
        x, y = 10 + col * cw, 96 + row * ch
        p.box((x, y, cw, ch), None, CARD)
        p.d.text((x + 10, y + 18), "%+d" % (lo + k) if lo + k else "0", font=font(22), fill=TXT)

        def paint(d):
            d.rectangle([0, 0, cw - 2, ch - 2], outline=COL[0], width=5)

        lit = p.picture((cw, ch), paint) if k == 0 else lit
        p.label("kit%d" % (k + 1), (x + 80, y, 70, ch), 34, COL[0])
        p.radio("kitkey", (x, y, cw, ch), k, count, lit)
    p.frame((10, 96, cw * 8, ch * 8), ["kitkey", "preset", "kitgroup", "kiton"])


LANE_ROWS = [("on", None), ("note", "note"), ("velocity", "vel"), ("chance", "prob"), ("ratchet", "ratchet"),
             ("nudge", "nudge"), ("morph", "morph"), ("ghost", "ghost"), ("chord 2", "chord2"),
             ("chord 3", "chord3"), ("chord 4", "chord4")]


def steps_page(s):
    p = s.page("STEPS", 7)
    p.title("STEPS")
    for i, name in enumerate("ABCD"):
        p.selector("pattern", (130 + i * 66, 4, 62, 40), i, 4, name)
    p.button("seqon", (410, 4, 180, 40), "LAB SEQ")
    p.button("plock", (600, 4, 180, 40), "P-LOCK")
    p.field("step", (790, 4, 240, 40), "edit step", 28)
    p.button("clrlocks", (1040, 4, 230, 40), "CLEAR LOCKS")
    left, lw, cw, gap, top, rh = 10, 130, 70, 4, 96, 44

    def cx(i):
        return left + lw + (i // 4) * (4 * cw + gap) + (i % 4) * cw

    for b in range(4):
        p.box((cx(b * 4), 48, 4 * cw, 24), "%s  beat %d" % (LETTERS[b], b + 1), tint(COL[b], 0.55), size=16)
    for i in range(16):
        centred(p.d, (cx(i), 72, cw, 24), str(i + 1), 17, DIM)

    lit = []
    for b in range(4):
        def paint(d, b=b):
            for k in range(4):
                x = k * cw
                d.rectangle([x, 0, x + cw - 2, rh - 2], fill=COL[b] + (70,))
                d.rectangle([x, 0, x + 3, rh - 2], fill=COL[b])
                d.text((x + 7, 2), str(k + 1), font=font(12), fill=COL[b])

        lit.append(p.picture((4 * cw, rh), paint))
    for r, (name, field) in enumerate(LANE_ROWS):
        y = top + r * rh
        p.selector("lane", (left, y, lw - 4, rh - 1), r, len(LANE_ROWS), name, 19)
        for i in range(16):
            p.box((cx(i), y, cw, rh), None, CARD if (i // 4) % 2 == 0 else ALT)
        for b in range(4):
            p.image_at(lit[b], (cx(b * 4), y, 4 * cw, rh), s.when("lane", r))
        for i in range(16):
            box = (cx(i), y, cw, rh)
            pid = "s%d" % (i + 1) if field is None else "s%d_%s" % (i + 1, field)
            if field in ("note", "vel"):
                # dim while the step is off
                on = "s%d" % (i + 1)
                p.value(pid, box, 30, qlink="lane%d" % (i + 1), colour=DIMGREEN, when=s.when(on, 0, 2))
                p.value(pid, box, 30, qlink="lane%d" % (i + 1), when=s.when(on, 1, 2))
            else:
                p.value(pid, box, 28, qlink="lane%d" % (i + 1))
    y = top + len(LANE_ROWS) * rh
    p.box((left, y, lw - 4, rh - 1), "p-locks", HEAD, DIM, 19)

    def picked(d):
        d.rectangle([0, 0, cw - 2, rh - 2], outline=TXT, width=3)

    ring = p.picture((cw, rh), picked)
    for i in range(16):
        p.box((cx(i), y, cw, rh), None, CARD if (i // 4) % 2 == 0 else ALT)
        p.label("s%d_locks" % (i + 1), (cx(i), y, cw, rh), 28)
        p.radio("step", (cx(i), y, cw, rh), i, 16, ring)
    for b in range(4):
        p.frame((cx(b * 4), 48, 4 * cw, y + rh - 48), ["lane%d" % (b * 4 + k + 1) for k in range(4)])


def seq_page(s):
    p = s.page("SEQ", 8)
    p.title("SEQ")
    p.button("capture", (300, 4, 230, 40), "CAPTURE")
    p.button("rndpat", (540, 4, 230, 40), "RANDOM PAT")
    p.button("cpypat", (780, 4, 230, 40), "COPY > NEXT")
    p.button("clrpat", (1020, 4, 250, 40), "CLEAR PAT")
    p.cards([
        ("chain 1-4", [("chain%d" % i, "chain %d" % i) for i in range(1, 5)]),
        ("chain 5-8", [("chain%d" % i, "chain %d" % i) for i in range(5, 9)]),
        ("sequencer", [("pattern", "pattern"), ("swing", "swing"), ("seqon", "lab sequencer"), ("record", "record")]),
    ], bars=False)


def main():
    data = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
    shutil.rmtree(OUT, ignore_errors=True)
    OUT.mkdir()
    Image.new("RGBA", (8, 8), (0, 0, 0, 0)).save(OUT / "hit_area.png")
    skin = Skin(data)
    perform_page(skin)
    preset_page(skin)
    elements_page(skin)
    params_page(skin, 0)
    params_page(skin, 1)
    sound_page(skin)
    fx_page(skin)
    math_page(skin)
    mod_page(skin)
    kit_page(skin)
    steps_page(skin)
    seq_page(skin)
    skin.write()
    print("gen_skin: %d pages, %d parameters" % (len(skin.pages), len(skin.params)))


if __name__ == "__main__":
    main()
