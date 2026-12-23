"""The submarine console look: brushed steel, brass headers, dark screens behind the values, metal
keys and fader handles. Everything here is paint for the skin's pictures (see gen_skin.py)."""
import random

from PIL import Image, ImageChops, ImageDraw, ImageFilter

GREEN = (95, 242, 194)  # phosphor: values
DIMGREEN = (48, 104, 90)  # a value whose element, row or step is off
AMBER = (255, 181, 71)  # what is switched on
LABEL = (160, 192, 188)
INK = (30, 22, 8)  # on brass
EDGE = (96, 116, 124)

_cache = {}


def gradient(w, h, stops):
    """A vertical gradient through (position 0..1, colour) stops."""
    column = Image.new("RGB", (1, h))
    for y in range(h):
        t = y / max(1, h - 1)
        for (a, c1), (b, c2) in zip(stops, stops[1:]):
            if a <= t <= b:
                u = (t - a) / (b - a)
                column.putpixel((0, y), tuple(int(c1[i] + (c2[i] - c1[i]) * u) for i in range(3)))
                break
    return column.resize((w, h))


def steel(w, h):
    """Brushed steel. The same size always gives the same picture."""
    if (w, h) not in _cache:
        rnd = random.Random(w * 10007 + h)
        base = gradient(w, h, [(0, (74, 89, 96)), (0.3, (40, 50, 55)), (0.75, (28, 36, 40)), (1, (46, 57, 62))])
        streak = Image.new("L", (w // 40 + 2, h))
        streak.putdata([rnd.randint(112, 144) for _ in range(streak.width * h)])
        streak = streak.resize((streak.width * 40, h), Image.BILINEAR).crop((0, 0, w, h))
        _cache[w, h] = ImageChops.add(base, Image.merge("RGB", [streak] * 3), 1, -128)
    return _cache[w, h].copy()


def _mask(w, h, r):
    m = Image.new("L", (w, h), 0)
    ImageDraw.Draw(m).rounded_rectangle([0, 0, w - 1, h - 1], r, fill=255)
    return m


def shadow(im, box, r=8, alpha=190, off=4, blur=4):
    x, y, w, h = box
    pad = blur * 3
    s = Image.new("L", (w + 2 * pad, h + off + 2 * pad), 0)
    ImageDraw.Draw(s).rounded_rectangle([pad, pad + off, pad + w, pad + h + off], r, fill=alpha)
    s = s.filter(ImageFilter.GaussianBlur(blur))
    im.paste((0, 0, 0) if im.mode == "RGB" else (0, 0, 0, 255), (x - pad, y - pad), s)


def _fill(im, box, picture, r):
    x, y, w, h = box
    im.paste(picture if im.mode == "RGB" else picture.convert("RGBA"), (x, y), _mask(w, h, r))


def screen(im, box, r=6, lift=0, stripe=None):
    """A recessed instrument screen with scan lines; `lift` lightens it, `stripe` marks its column."""
    x, y, w, h = box
    stops = [(0, (1, 6, 7)), (0.25, (4, 18, 20)), (1, (9, 31, 33))]
    stops = [(at, tuple(v + lift for v in c)) for at, c in stops]
    r = min(r, w // 4, h // 4)
    _fill(im, box, gradient(w, h, stops), r)
    d = ImageDraw.Draw(im)
    for yy in range(y + 3, y + h - 2, 3):
        d.line([x + 3, yy, x + w - 4, yy], fill=(2 + lift, 13 + lift, 15 + lift))
    d.rounded_rectangle([x, y, x + w - 1, y + h - 1], r, outline=EDGE, width=1)
    d.line([x + r, y + 1, x + w - r, y + 1], fill=(0, 0, 0), width=2)
    if stripe:
        d.rounded_rectangle([x + 3, y + 5, x + 7, y + h - 6], 2, fill=stripe)


def plate(im, box, lamps=None, stripe=None):
    """A brass name plate; `lamps` puts a pair of lit lamps at its ends, `stripe` a colour under it."""
    x, y, w, h = box
    shadow(im, box, 4, 150, 3, 2)
    _fill(im, box, gradient(w, h, [(0, (240, 216, 160)), (0.55, (182, 142, 70)), (1, (214, 180, 112))]), 4)
    d = ImageDraw.Draw(im)
    if stripe:
        d.rectangle([x + 3, y + h - 5, x + w - 4, y + h - 2], fill=stripe)
    if lamps:
        r = min(10, h // 2 - 4)
        for cx in (x + 8 + r, x + w - 8 - r):
            lamp(im, cx, y + h // 2, lamps, True, r)


def key(im, box, lit=False):
    """A raised metal key; a lit one glows amber."""
    x, y, w, h = box
    r = min(7, w // 4, h // 4)
    shadow(im, box, r, 210, 3, 3)
    stops = ([(0, (255, 232, 178)), (0.45, AMBER), (1, (190, 116, 10))] if lit
             else [(0, (98, 113, 119)), (0.5, (52, 63, 68)), (1, (30, 38, 42))])
    _fill(im, box, gradient(w, h, stops), r)
    d = ImageDraw.Draw(im)
    d.rounded_rectangle([x, y, x + w - 1, y + h - 1], r, outline=(6, 8, 9), width=2)
    d.line([x + r, y + 2, x + w - r - 1, y + 2], fill=(255, 240, 210) if lit else (160, 175, 180))


def lamp(im, cx, cy, colour, on=True, r=8):
    d = ImageDraw.Draw(im)
    d.ellipse([cx - r, cy - r, cx + r, cy + r], fill=(8, 10, 11), outline=(130, 146, 152))
    i = max(2, r - 3)
    d.ellipse([cx - i, cy - i, cx + i, cy + i], fill=colour if on else (30, 44, 46))
    if on:
        d.ellipse([cx - i + 2, cy - i + 1, cx - 1, cy - 2], fill=(255, 255, 255))


def screw(im, x, y):
    d = ImageDraw.Draw(im)
    d.ellipse([x - 6, y - 5, x + 6, y + 7], fill=(8, 10, 11))
    d.ellipse([x - 5, y - 5, x + 5, y + 5], fill=(92, 106, 112))
    d.ellipse([x - 3, y - 3, x + 2, y + 2], fill=(170, 184, 190))
    d.line([x - 3, y + 2, x + 3, y - 2], fill=(30, 36, 40), width=2)


def console(w, h):
    """A whole page's plate: steel with a screw in each corner."""
    im = steel(w, h)
    for x, y in [(5, 6), (w - 6, 6), (5, h - 8), (w - 6, h - 8)]:
        screw(im, x, y)
    return im


def slot(im, box):
    """The groove a fader runs in."""
    x, y, w, h = box
    d = ImageDraw.Draw(im)
    d.rounded_rectangle([x, y, x + w - 1, y + h - 1], h // 2, fill=(0, 2, 3))
    d.line([x + 3, y + h, x + w - 4, y + h], fill=(110, 126, 132))


def fader(im, box, at, colour, bipolar=False):
    """Inside `box`: the lit part of the groove and the metal handle at `at` (0..1)."""
    x, y, w, h = box
    hw = 22
    d = ImageDraw.Draw(im)
    hx = x + round((w - hw) * at)
    mid, from_ = hx + hw // 2, x + w // 2 if bipolar else x + 2
    d.rectangle([min(mid, from_), y + h // 2 - 2, max(mid, from_), y + h // 2 + 1], fill=colour)
    _fill(im, (hx, y, hw, h),
          gradient(hw, h, [(0, (240, 246, 247)), (0.35, (150, 166, 171)), (0.75, (74, 87, 93)), (1, (128, 142, 148))]), 3)
    d = ImageDraw.Draw(im)
    d.rounded_rectangle([hx, y, hx + hw - 1, y + h - 1], 3, outline=(5, 7, 8))
    d.rectangle([hx + hw // 2 - 1, y + 3, hx + hw // 2 + 1, y + h - 4], fill=colour)
