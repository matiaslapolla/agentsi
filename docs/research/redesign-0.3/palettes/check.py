#!/usr/bin/env python3
"""Check every palette in palettes.json. Standard library only.

    python3 check.py            table of the lowest values, exit 1 on a failure
    python3 check.py --verbose  also each state pair

It also checks that index.html carries the same data as palettes.json.

Contrast is WCAG 2.2. Color vision deficiency is full dichromacy, simulated with
Brettel 1997 (the sRGB parameters of DaltonLens/libDaltonLens, public domain).
Distance is CIEDE2000.
"""
import json
import math
import re
import sys
from itertools import combinations
from pathlib import Path

SURFACES = ["canvas", "surface", "raised", "hover", "selected"]
TEXTS = ["text", "text-2", "text-3", "accent", "ok", "warn", "danger"]
STATES = ["accent", "ok", "warn", "danger"]
IDLE = "text-3"
TINTS = ["ok-tint", "warn-tint", "danger-tint"]
TOKENS = SURFACES + ["text", "text-2", "text-3", "line", "control-border"] + STATES + TINTS
TERMINAL = [
    "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
    "bright-black", "bright-red", "bright-green", "bright-yellow",
    "bright-blue", "bright-magenta", "bright-cyan", "bright-white",
]
# Programs paint these slots as a background too, so they need only 3:1 as text.
BACKGROUND_SLOT = {"light": "bright-white", "dark": "black"}

MIN_TEXT = 4.5
MIN_CONTROL = 3.0
MIN_STATE_NORMAL = 20.0
MIN_STATE_CVD = 8.0
MIN_IDLE_CVD = 6.0
MIN_HOVER = 2.0
MIN_SELECTED = 4.0
MIN_TERMINAL_HUES = 10.0

BRETTEL = {
    "protanopia": (
        (0.14980, 1.19548, -0.34528, 0.10764, 0.84864, 0.04372, 0.00384, -0.00540, 1.00156),
        (0.14570, 1.16172, -0.30742, 0.10816, 0.85291, 0.03892, 0.00386, -0.00524, 1.00139),
        (0.00048, 0.00393, -0.00441),
    ),
    "deuteranopia": (
        (0.36477, 0.86381, -0.22858, 0.26294, 0.64245, 0.09462, -0.02006, 0.02728, 0.99278),
        (0.37298, 0.88166, -0.25464, 0.25954, 0.63506, 0.10540, -0.01980, 0.02784, 0.99196),
        (-0.00281, -0.00611, 0.00892),
    ),
    "tritanopia": (
        (1.01277, 0.13548, -0.14826, -0.01243, 0.86812, 0.14431, 0.07589, 0.80500, 0.11911),
        (0.93678, 0.18979, -0.12657, 0.06154, 0.81526, 0.12320, -0.37562, 1.12767, 0.24796),
        (0.03901, -0.02788, -0.01113),
    ),
}


def linear(color):
    values = [int(color[i:i + 2], 16) / 255 for i in (1, 3, 5)]
    return [v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4 for v in values]


def contrast(a, b):
    la, lb = (0.2126 * r + 0.7152 * g + 0.0722 * b for r, g, b in (linear(a), linear(b)))
    return (max(la, lb) + 0.05) / (min(la, lb) + 0.05)


def simulate(rgb, kind):
    first, second, normal = BRETTEL[kind]
    m = first if sum(n * v for n, v in zip(normal, rgb)) >= 0 else second
    out = [sum(m[row * 3 + i] * rgb[i] for i in range(3)) for row in range(3)]
    return [min(1.0, max(0.0, v)) for v in out]


def lab(rgb):
    r, g, b = rgb
    xyz = (
        (0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047,
        0.2126729 * r + 0.7151522 * g + 0.0721750 * b,
        (0.0193339 * r + 0.1191920 * g + 0.9503041 * b) / 1.08883,
    )
    x, y, z = (v ** (1 / 3) if v > 216 / 24389 else (24389 / 27 * v + 16) / 116 for v in xyz)
    return 116 * y - 16, 500 * (x - y), 200 * (y - z)


def ciede2000(p, q):
    l1, a1, b1 = p
    l2, a2, b2 = q
    c7 = ((math.hypot(a1, b1) + math.hypot(a2, b2)) / 2) ** 7
    g = 0.5 * (1 - math.sqrt(c7 / (c7 + 25 ** 7)))
    a1, a2 = a1 * (1 + g), a2 * (1 + g)
    c1, c2 = math.hypot(a1, b1), math.hypot(a2, b2)
    h1 = math.degrees(math.atan2(b1, a1)) % 360
    h2 = math.degrees(math.atan2(b2, a2)) % 360
    dh = 0.0 if c1 * c2 == 0 else (h2 - h1 + 180) % 360 - 180
    dl, dc = l2 - l1, c2 - c1
    dhh = 2 * math.sqrt(c1 * c2) * math.sin(math.radians(dh / 2))
    lm, cm = (l1 + l2) / 2, (c1 + c2) / 2
    if c1 * c2 == 0:
        hm = h1 + h2
    elif abs(h1 - h2) <= 180:
        hm = (h1 + h2) / 2
    else:
        hm = (h1 + h2 + 360) / 2 if h1 + h2 < 360 else (h1 + h2 - 360) / 2
    t = (1 - 0.17 * math.cos(math.radians(hm - 30)) + 0.24 * math.cos(math.radians(2 * hm))
         + 0.32 * math.cos(math.radians(3 * hm + 6)) - 0.20 * math.cos(math.radians(4 * hm - 63)))
    sl = 1 + 0.015 * (lm - 50) ** 2 / math.sqrt(20 + (lm - 50) ** 2)
    sc, sh = 1 + 0.045 * cm, 1 + 0.015 * cm * t
    rc = 2 * math.sqrt(cm ** 7 / (cm ** 7 + 25 ** 7))
    rt = -math.sin(math.radians(60 * math.exp(-(((hm - 275) / 25) ** 2)))) * rc
    return math.sqrt((dl / sl) ** 2 + (dc / sc) ** 2 + (dhh / sh) ** 2 + rt * dc / sc * dhh / sh)


def distance(a, b, kind=None):
    pair = (linear(a), linear(b))
    if kind:
        pair = [simulate(rgb, kind) for rgb in pair]
    return ciede2000(*(lab(rgb) for rgb in pair))


def lowest(values):
    return min(values, key=lambda item: item[0])


def measure(mode, tokens, terminal):
    """Return (name, limit, lowest value, where) for each rule."""
    canvas = tokens["canvas"]
    slot = BACKGROUND_SLOT[mode]
    rows = [
        ("text", MIN_TEXT, *lowest(
            [(contrast(tokens[t], tokens[s]), f"{t} on {s}") for t in TEXTS for s in SURFACES])),
        ("on tint", MIN_TEXT, *lowest(
            [(contrast(tokens[t], tokens[k]), f"{t} on {k}")
             for k in TINTS for t in ("text", "text-2", k.removesuffix("-tint"))])),
        ("button", MIN_TEXT, contrast(tokens["surface"], tokens["text"]), "surface on text"),
        ("control", MIN_CONTROL, *lowest(
            [(contrast(tokens["control-border"], tokens[s]), f"border on {s}") for s in SURFACES])),
        ("focus", MIN_CONTROL, *lowest(
            [(contrast(tokens["accent"], tokens[s]), f"accent on {s}") for s in SURFACES])),
        ("normal", MIN_STATE_NORMAL, *lowest(
            [(distance(tokens[a], tokens[b]), f"{a}/{b}") for a, b in combinations(STATES, 2)])),
    ]
    for kind in BRETTEL:
        rows.append((kind[:7], MIN_STATE_CVD, *lowest(
            [(distance(tokens[a], tokens[b], kind), f"{a}/{b}")
             for a, b in combinations(STATES, 2)])))
        rows.append((f"{kind[:4]} idle", MIN_IDLE_CVD, *lowest(
            [(distance(tokens[a], tokens[IDLE], kind), f"{a}/idle") for a in STATES])))
    rows += [
        ("hover", MIN_HOVER, *lowest(
            [(distance(tokens["hover"], tokens[s]), f"hover/{s}") for s in ("canvas", "surface")])),
        ("selected", MIN_SELECTED, *lowest(
            [(distance(tokens["selected"], tokens[s]), f"selected/{s}")
             for s in ("canvas", "surface")])),
        ("terminal", MIN_TEXT, *lowest(
            [(contrast(terminal[n], canvas), n) for n in TERMINAL if n != slot])),
        ("term. slot", MIN_CONTROL, contrast(terminal[slot], canvas), slot),
        ("term. hues", MIN_TERMINAL_HUES, *lowest(
            [(distance(terminal[a], terminal[b]), f"{a}/{b}")
             for a, b in combinations(TERMINAL[1:7], 2)])),
    ]
    return rows


def main():
    verbose = "--verbose" in sys.argv[1:]
    data = json.loads(Path(__file__).with_name("palettes.json").read_text(encoding="utf-8"))
    failures = 0
    for palette in [data["reference"], *data["palettes"]]:
        reference = palette is data["reference"]
        for mode in ("light", "dark"):
            tokens, terminal = palette[mode]["tokens"], palette[mode]["terminal"]
            if list(tokens) != TOKENS or list(terminal) != TERMINAL:
                sys.exit(f"{palette['name']} {mode}: wrong token list")
            print(f"\n{palette['name']} {mode}{' (reference, not judged)' if reference else ''}")
            for name, limit, value, where in measure(mode, tokens, terminal):
                good = value >= limit
                failures += not good and not reference
                mark = "ok  " if good else "LOW " if reference else "FAIL"
                print(f"  {mark} {name:<11}{value:6.2f}  min {limit:<5} {where}")
            if verbose:
                for a, b in combinations(STATES, 2):
                    values = "  ".join(f"{k[:7]} {distance(tokens[a], tokens[b], k):5.1f}" for k in BRETTEL)
                    print(f"       {a}/{b}: normal {distance(tokens[a], tokens[b]):5.1f}  {values}")
    page = Path(__file__).with_name("index.html").read_text(encoding="utf-8")
    embedded = re.search(r'<script type="application/json" id="data">(.*?)</script>', page, re.S)
    if not embedded or json.loads(embedded[1]) != data:
        failures += 1
        print("\nFAIL index.html does not carry the data of palettes.json")
    print(f"\n{len(data['palettes'])} palettes, {failures} failures")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
