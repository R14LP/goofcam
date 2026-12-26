"""Builds manifests and vector layers. See pack_art.py for photographic materials. Original artwork, no outside assets.

usage: make_art.py chrome.exe        (writes into assets/)
       make_art.py --json            (just the manifests)
A headless browser turns the SVG drawings into PNG files.
"""
import base64
import http.server
import json
import math
import random
import shutil
import struct
import subprocess
import sys
import tempfile
import threading
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import render3d

ROOT = Path(__file__).resolve().parent.parent / "assets"
data = (ROOT / "face_mesh.bin").read_bytes()
UV = [struct.unpack_from("<2f", data, i * 8) for i in range(468)]
S = 1024  # face textures are square
images = {}  # path -> (svg, w, h)
effects = {}

OVAL = [10, 338, 297, 332, 284, 251, 389, 356, 454, 323, 361, 288, 397, 365, 379, 378, 400, 377, 152, 148, 176, 149, 150, 136, 172, 58, 132, 93, 234, 127, 162, 21, 54, 103, 67, 109]
LIPS_OUT = [61, 146, 91, 181, 84, 17, 314, 405, 321, 375, 291, 409, 270, 269, 267, 0, 37, 39, 40, 185]
LIPS_IN = [78, 95, 88, 178, 87, 14, 317, 402, 318, 324, 308, 415, 310, 311, 312, 13, 82, 81, 80, 191]
EYE_R = [33, 7, 163, 144, 145, 153, 154, 155, 133, 173, 157, 158, 159, 160, 161, 246]
EYE_L = [263, 249, 390, 373, 374, 380, 381, 382, 362, 398, 384, 385, 386, 387, 388, 466]
LID_R = [33, 246, 161, 160, 159, 158, 157, 173, 133]
LID_L = [263, 466, 388, 387, 386, 385, 384, 398, 362]
BROW_R = [70, 63, 105, 66, 107, 55, 65, 52, 53, 46]
BROW_L = [300, 293, 334, 296, 336, 285, 295, 282, 283, 276]


def P(i):
    return UV[i][0] * S, UV[i][1] * S


def pts(ids):
    return [P(i) for i in ids]


def grow(points, k, ky=None):
    cx, cy = (sum(p[a] for p in points) / len(points) for a in (0, 1))
    return [(cx + (x - cx) * k, cy + (y - cy) * (ky or k)) for x, y in points]


def curve(points, closed=True):
    """Smooth path through points (Catmull-Rom)."""
    n = len(points)
    get = (lambda i: points[i % n]) if closed else (lambda i: points[max(0, min(n - 1, i))])
    d = f"M{points[0][0]:.1f} {points[0][1]:.1f}"
    for i in range(n if closed else n - 1):
        a, b, c, e = get(i - 1), get(i), get(i + 1), get(i + 2)
        d += "C" + " ".join(f"{v:.1f}" for v in (b[0] + (c[0] - a[0]) / 6, b[1] + (c[1] - a[1]) / 6, c[0] - (e[0] - b[0]) / 6, c[1] - (e[1] - b[1]) / 6, c[0], c[1]))
    return d + ("Z" if closed else "")


def mirror(points):
    return [(S - x, y) for x, y in points]


def blur(name, s):
    return f'<filter id="{name}" x="-50%" y="-50%" width="200%" height="200%"><feGaussianBlur stdDeviation="{s}"/></filter>'


def svg(path, w, h, body, defs=""):
    images[path] = (f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><defs>{defs}</defs>{body}</svg>', w, h)


def effect(id, order, category, en, tr, layers, featured=False):
    effects[id] = dict(name=dict(en=en, tr=tr), category=category, order=order, layers=layers)
    if featured:
        effects[id]["featured"] = True


OVAL_D, LIPS_D = curve(pts(OVAL)), curve(pts(LIPS_OUT)) + curve(pts(LIPS_IN))
EYES_D = curve(pts(EYE_R)) + curve(pts(EYE_L))
NOSE, FOREHEAD, CHIN = P(4), P(10), P(152)
soft = blur("b4", 4) + blur("b8", 8) + blur("b20", 20) + blur("b30", 30)


def face_base(fill, inset=0.93, feather="b8", extra="", lips=False):
    """Paint covering the face, with openings for eyes and mouth."""
    holes = f'<path d="{curve(grow(pts(EYE_R), 1.12, 1.35))}{curve(grow(pts(EYE_L), 1.12, 1.35))}{curve(grow(pts(LIPS_OUT),1.1,1.24) if lips else pts(LIPS_IN))}" fill="black" filter="url(#b4)"/>'
    mask = f'<mask id="m"><path d="{curve(grow(pts(OVAL), inset))}" fill="white" filter="url(#{feather})"/>{holes}</mask>'
    return soft + mask, f'<g mask="url(#m)"><rect width="{S}" height="{S}" fill="{fill}"/>{extra}</g>'


# ---- skin mask used by the smoothing pass ----
holes = "".join(f'<path d="{curve(grow(pts(r), k, ky))}" fill="black" filter="url(#b8)"/>' for r, k, ky in [(EYE_R, 1.35, 2.0), (EYE_L, 1.35, 2.0), (BROW_R, 1.1, 1.5), (BROW_L, 1.1, 1.5), (LIPS_OUT, 1.08, 1.12)])
images["skin_mask.png"] = (f'<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512" viewBox="0 0 {S} {S}"><defs>{soft}<mask id="m"><path d="{curve(grow(pts(OVAL), 0.9))}" fill="white" filter="url(#b30)"/>{holes}</mask></defs><rect width="{S}" height="{S}" fill="white" mask="url(#m)"/></svg>', 512, 512)

images["oval_mask.png"] = (f'<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512" viewBox="0 0 {S} {S}"><defs>{soft}</defs><path d="{curve(grow(pts(OVAL), 0.90))}" fill="white" filter="url(#b20)"/></svg>', 512, 512)

# ---- makeup pieces ----
def makeup(dir, lips, blush, shadow, liner=0.9, wing=1.0):
    cheeks = "".join(f'<ellipse cx="{x:.0f}" cy="{y:.0f}" rx="88" ry="58" transform="rotate({a} {x:.0f} {y:.0f})" fill="{blush}" opacity=".55" filter="url(#b30)"/>' for (x, y), a in [(P(50), 28), (P(280), -28)])
    lids = liners = ""
    for lid, brow, d in ((LID_R, [46, 53, 52, 65, 55], -1), (LID_L, [276, 283, 282, 295, 285], 1)):
        edge = pts(lid)
        above = sorted(pts(brow))

        def brow_y(x):
            for (x0, y0), (x1, y1) in zip(above, above[1:]):
                if x <= x1:
                    return y0 + (y1 - y0) * max(0, (x - x0) / (x1 - x0))
            return above[-1][1]

        # Highest over the middle of the eye, meeting the lid at both corners.
        top = [(x + d * 10 * (1 - k / 8), y + (brow_y(x) - y) * 0.62 * math.sin(math.pi * (k + 0.9) / 9.6) ** 0.7) for k, (x, y) in enumerate(edge)]
        lids += f'<path d="{curve(edge + top[::-1])}" fill="{shadow}" opacity=".8" filter="url(#b8)"/>'
        (x, y), (x2, y2) = edge[0], edge[2]
        tail = (x + d * 30 * wing, y - 20 * wing)
        liners += f'<g opacity="{liner}" filter="url(#b1)"><path d="{curve([(px, py - 2) for px, py in edge], False)}" stroke="#120c10" stroke-width="7" stroke-linecap="round" fill="none"/><path d="M{tail[0]:.1f} {tail[1]:.1f}L{x2:.1f} {y2 - 5:.1f}L{x:.1f} {y + 2:.1f}Z" fill="#120c10" stroke="#120c10" stroke-width="2" stroke-linejoin="round"/></g>'
    svg(f"effects/{dir}/makeup.webp", S, S, cheeks + lids + liners, soft + blur("b1", 1.2))
    svg(f"effects/{dir}/lips.webp", S, S, f'<path d="{LIPS_D}" fill="{lips}" fill-rule="evenodd" filter="url(#b3)"/>', blur("b3", 3))


makeup("glam", "#c2213f", "#e0607a", "#6b3a52")
effect("glam", 41, "beauty", "Glam", "Işıltı", [
    dict(type="retouch", amount=0.75, brighten=0.12),
    dict(type="faceTexture", texture="makeup.webp", blend="multiply", opacity=0.85),
    dict(type="faceTexture", texture="lips.webp", blend="multiply", opacity=0.75),
    dict(type="color", saturation=1.06, contrast=1.03, highlights=[0.05, 0.02, 0.0], highlightsAmount=1.0)])
makeup("peach", "#e8705c", "#f08a6c", "#c98a63", liner=0.55, wing=0.35)
effect("peach", 42, "beauty", "Peach", "Şeftali", [
    dict(type="retouch", amount=0.7, brighten=0.15),
    dict(type="faceTexture", texture="makeup.webp", blend="multiply", opacity=0.8),
    dict(type="faceTexture", texture="lips.webp", blend="multiply", opacity=0.6)])
effect("smooth", 40, "beauty", "Smooth", "Pürüzsüz", [dict(type="retouch", amount=0.85, brighten=0.1)])
effect("blue-eyes", 43, "beauty", "Blue eyes", "Mavi göz", [dict(type="iris", color=[0.25, 0.55, 0.95], opacity=0.85)])
effect("green-eyes", 44, "beauty", "Green eyes", "Yeşil göz", [dict(type="iris", color=[0.30, 0.75, 0.40], opacity=0.85)])

random.seed(4)
dots = ""
for _ in range(95):
    side = random.choice((-1, 1))
    x, y = NOSE[0] + side * abs(random.gauss(0, 135)), NOSE[1] - 48 + random.gauss(0, 34)
    dots += f'<ellipse cx="{x:.0f}" cy="{y:.0f}" rx="{random.uniform(2.2, 5):.1f}" ry="{random.uniform(2, 4.4):.1f}" fill="#8a4a2c" opacity="{random.uniform(.35, .8):.2f}"/>'
svg("effects/freckles/freckles.webp", S, S, f'<g filter="url(#b1)">{dots}</g>', blur("b1", 1))
effect("freckles", 45, "beauty", "Freckles", "Çil", [dict(type="retouch", amount=0.4), dict(type="faceTexture", texture="freckles.webp", blend="multiply", opacity=0.8)])

# ---- drawing helpers for the animated and furry pieces ----
def inside(poly, x, y):
    hit = False
    for (x0, y0), (x1, y1) in zip(poly, poly[1:] + poly[:1]):
        if (y0 > y) != (y1 > y) and x < (x1 - x0) * (y - y0) / (y1 - y0) + x0:
            hit = not hit
    return hit


def mix(a, b, t):
    t = max(0.0, min(1.0, t))
    return tuple(x + (y - x) * t for x, y in zip(a, b))


def rgb(c, light=0.0):
    return "#" + "".join(f"{int(max(0, min(255, v + light))):02x}" for v in c)


def fur(poly, count, flow, color, length, width, seed=1):
    """Short hairs inside a shape. flow(x, y) gives degrees, color(x, y) gives RGB."""
    rng = random.Random(seed)
    xs, ys = [p[0] for p in poly], [p[1] for p in poly]
    hairs, out = [], []
    while len(hairs) < count:
        x, y = rng.uniform(min(xs), max(xs)), rng.uniform(min(ys), max(ys))
        if inside(poly, x, y):
            hairs.append((x, y))
    for x, y in hairs:
        a = math.radians(flow(x, y) + rng.gauss(0, 13))
        l, bend = length * rng.uniform(0.6, 1.3), rng.gauss(0, 0.22)
        x1, y1 = x + math.cos(a) * l * 0.5, y + math.sin(a) * l * 0.5
        x2, y2 = x1 + math.cos(a + bend) * l * 0.5, y1 + math.sin(a + bend) * l * 0.5
        out.append(f'<path d="M{x:.0f} {y:.0f}Q{x1:.0f} {y1:.0f} {x2:.0f} {y2:.0f}" stroke="{rgb(color(x, y), rng.gauss(0, 15))}" stroke-width="{width * rng.uniform(.6, 1.3):.1f}" stroke-linecap="round" fill="none"/>')
    return "".join(out)


def sheet(path, columns, w, h, cells, defs=""):
    """Animation frames side by side. Each cell is clipped to its own box."""
    rows = -(-len(cells) // columns)
    body = "".join(f'<svg x="{k % columns * w}" y="{k // columns * h}" width="{w}" height="{h}" viewBox="0 0 {w} {h}">{c}</svg>' for k, c in enumerate(cells))
    svg(path, columns * w, rows * h, body, defs)


def ease(t):
    t = max(0.0, min(1.0, t))
    return t * t * (3 - 2 * t)


def track(keys, t):
    """Smoothly follows (time, value) keys."""
    for (t0, a), (t1, b) in zip(keys, keys[1:]):
        if t <= t1:
            return a + (b - a) * ease((t - t0) / (t1 - t0))
    return keys[-1][1]


# ---- solid objects, rendered by render3d.py ----
HEAD = [234, 454]  # the middle of the head, between the ears
EYE_A, EYE_B = dict(at=[33, 133], size=[0.34, 0.24]), dict(at=[263, 362], size=[0.34, 0.24])
MOUTH = dict(at=[0, 17], size=[0.53, 0.16], stretch=[0, 17])


def part(p, **more):
    return {**p, **more}


def solid(texture, at, unit, y=0.0, z=0.0, **more):
    """A sprite from render3d.py. `unit`: face widths per object unit; y down and z forward from `at`."""
    o = render3d.objects[texture]
    folder, name = texture.rsplit("/", 1)
    n = len(o["frames"])
    layer = dict(type="sprite", texture=name, at=at, width=round(2 * o["view"] * o["w"] / o["h"] * unit, 3), offset=[0, y, z], billboard=True, frames=n, columns=o["columns"])
    if "yaw" in o["frames"][0]:
        layer["follow"] = {"expression": "headYaw", "from": o["frames"][0]["yaw"], "to": o["frames"][-1]["yaw"]}
    return {**layer, **more}


def character(id, order, en, tr, unit, face_y, radius, k=1.0, gap=0.215, eyes=-0.13, mouth=0.13, flex=0.72, **more):
    """You disappear; an object with your eyes and mouth stands in its own scene."""
    # Smaller than life, so the whole object fits into the picture.
    unit, k = unit * 0.68, k * 0.70
    shift = lambda x, y: [round(x * k, 3), round(y * k, 3)]
    depth = round(radius * unit * 0.96, 3)
    effect(id, order, "characters", en, tr, [
        dict(type="overlay", texture="scene.webp"),
        solid(f"effects/{id}/{id}.webp", HEAD, unit, y=round(face_y * unit, 3), flex=flex, **more),
        dict(type="faceParts", feather=0.48, melt=0.78, parts=[
            part(MOUTH, size=[0.59, 0.15], to=HEAD, shift=shift(0, mouth), scale=round(1.3 * k, 3), depth=depth),
            part(EYE_A, size=[0.35, 0.20], to=HEAD, shift=shift(-gap, eyes), scale=round(1.3 * k, 3), depth=depth),
            part(EYE_B, size=[0.35, 0.20], to=HEAD, shift=shift(gap, eyes), scale=round(1.3 * k, 3), depth=depth)])], featured=id in FEATURED)


def scene(id, body, defs=""):
    svg(f"effects/{id}/scene.webp", 1280, 720, body, defs)


def grain(id, frequency, matrix, octaves=4, seed=1):
    """Natural looking texture from noise; `matrix` turns noise into colour."""
    return f'<filter id="{id}" x="0" y="0" width="100%" height="100%"><feTurbulence type="fractalNoise" baseFrequency="{frequency}" numOctaves="{octaves}" seed="{seed}"/><feColorMatrix values="{matrix}"/></filter>'


rng = random.Random(12)
grass = "".join(f'<path d="M{x:.0f} 118 q{rng.uniform(-10, 10):.0f} {-rng.uniform(20, 40):.0f} {rng.uniform(-43, 43):.0f} {-rng.uniform(24, 50):.0f}" stroke="{rng.choice(["#4d7a24", "#6a9a30", "#83b13c", "#3a611c", "#9cc24e"])}" stroke-width="{rng.uniform(2, 5):.1f}" fill="none" stroke-linecap="round"/>' for x in (rng.uniform(-10, 1290) for _ in range(900)))
stones = "".join(f'<ellipse cx="{rng.uniform(0, 1280):.0f}" cy="{rng.uniform(170, 720):.0f}" rx="{rng.uniform(2, 9):.0f}" ry="{rng.uniform(1, 6):.0f}" fill="{rng.choice(["#6d5a48", "#4a3a2c", "#857059"])}" opacity=".7"/>' for _ in range(80))
roots = "".join(f'<path d="M{x} 110 q{rng.uniform(-40, 40):.0f} 60 {rng.uniform(-30, 30):.0f} {rng.uniform(70, 170):.0f}" stroke="#a88d68" stroke-width="2" fill="none" opacity=".5"/>' for x in range(20, 1280, 46))
scene("potato", f'<rect width="1280" height="130" fill="url(#sky)"/><g transform="translate(0 104)"><rect width="1280" height="616" fill="#3b2617"/><rect width="1280" height="616" filter="url(#dirt)"/><rect width="1280" height="616" fill="url(#deep)"/></g><ellipse cx="640" cy="440" rx="560" ry="400" fill="url(#behind)"/>{stones}{roots}{grass}',
      grain("dirt", "0.088 0.145", "1.12 0 0 0 -0.29  0.82 0 0 0 -0.24  0.58 0 0 0 -0.19  0 0 0 0 1", 5, 4) + '<linearGradient id="sky" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#8fc4ea"/><stop offset="1" stop-color="#e2f0f6"/></linearGradient><radialGradient id="behind"><stop offset="0" stop-color="#0c0603" stop-opacity=".85"/><stop offset="1" stop-color="#0c0603" stop-opacity="0"/></radialGradient><linearGradient id="deep" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#120a05" stop-opacity=".55"/><stop offset=".12" stop-color="#120a05" stop-opacity="0"/><stop offset="1" stop-color="#0a0502" stop-opacity=".55"/></linearGradient>')
snow = lambda n, r: "".join(f'<circle cx="{rng.uniform(0, 1280):.0f}" cy="{rng.uniform(0, 720):.0f}" r="{rng.uniform(*r):.1f}" fill="#fff" opacity="{rng.uniform(.4, .95):.2f}"/>' for _ in range(n))
flakes = "".join(f'<circle cx="{rng.randrange(1280)}" cy="{rng.randrange(720)}" r="{rng.randrange(5,26)}" fill="white" opacity=".35"/>' for _ in range(160))
scene("pickle", f'<rect width="1280" height="720" fill="url(#g)"/><g filter="url(#b8)">{flakes}</g>{snow(155,(1,4))}',
      soft + '<radialGradient id="g" cx=".46" cy=".48" r=".72"><stop stop-color="#fff78e"/><stop offset=".53" stop-color="#e7d214"/><stop offset="1" stop-color="#ab9e05"/></radialGradient>')

scene("banana", '<rect width="1280" height="720" fill="url(#g)"/>', '<radialGradient id="g" cx=".5" cy=".42" r=".75"><stop offset="0" stop-color="#ffe873"/><stop offset=".6" stop-color="#fbcb2c"/><stop offset="1" stop-color="#dd9a0c"/></radialGradient>')
scene("icecream", '<rect width="1280" height="720" fill="url(#g)"/>', '<radialGradient id="g" cx=".5" cy=".42" r=".75"><stop offset="0" stop-color="#a77cf0"/><stop offset=".6" stop-color="#6a35c4"/><stop offset="1" stop-color="#34136e"/></radialGradient>')
scene("peanut", '<rect width="1280" height="720" fill="url(#g)"/>' + "".join(f'<path d="M640 300 L{640 + 1200 * math.cos(a):.0f} {300 + 1200 * math.sin(a):.0f} L{640 + 1200 * math.cos(a + .13):.0f} {300 + 1200 * math.sin(a + .13):.0f}Z" fill="#fff" opacity=".10"/>' for a in (k * math.tau / 24 for k in range(24))), '<radialGradient id="g" cx=".5" cy=".42" r=".75"><stop offset="0" stop-color="#6fe3dc"/><stop offset=".7" stop-color="#1fa3b0"/><stop offset="1" stop-color="#0c6476"/></radialGradient>')
planks = "".join(f'<rect x="0" y="{y}" width="1280" height="118" fill="{c}"/><rect x="0" y="{y}" width="1280" height="5" fill="#1d0f07" opacity=".6"/>' for y, c in zip(range(0, 720, 120), ["#7a4a2b", "#83512f", "#704226", "#7f4d2d", "#8a5633", "#744529"]))
scene("broccoli", f'{planks}<rect width="1280" height="720" filter="url(#wood)" opacity=".5"/><rect width="1280" height="720" fill="url(#v)"/>', grain("wood", "0.004 0.09", "0 0 0 0 0.12  0 0 0 0 0.05  0 0 0 0 0.02  1.8 0 0 0 -0.55", 4, 9) + '<radialGradient id="v" cx=".5" cy=".45" r=".8"><stop offset=".3" stop-color="#ffd9a0" stop-opacity=".22"/><stop offset="1" stop-color="#160a04" stop-opacity=".7"/></radialGradient>')
twinkle = "".join(f'<circle cx="{rng.uniform(0, 1280):.0f}" cy="{rng.uniform(0, 460):.0f}" r="{abs(rng.gauss(0, 1.3)) + .5:.1f}" fill="#fff" opacity="{rng.uniform(.4, 1):.2f}"/>' for _ in range(260))
scene("alien", f'<rect width="1280" height="720" fill="url(#g)"/>{twinkle}', '<linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#031028"/><stop offset=".55" stop-color="#0a6a86"/><stop offset="1" stop-color="#22e0cf"/></linearGradient>')
rays = "".join(f'<path d="M{x} -20 L{x + w} -20 L{x + w * 2.4 + d} 740 L{x - w + d} 740Z" fill="#c8f6ff" opacity=".10" filter="url(#b20)"/>' for x, w, d in [(180, 60, -160), (420, 90, -70), (700, 70, 40), (940, 100, 150)])
bubbles = "".join(f'<circle cx="{rng.uniform(0, 1280):.0f}" cy="{rng.uniform(40, 720):.0f}" r="{r:.1f}" fill="#dffaff" fill-opacity=".12" stroke="#e8fcff" stroke-width="1.6" stroke-opacity=".7"/>' for r in (rng.uniform(3, 15) for _ in range(60)))
plankton = "".join(f'<circle cx="{rng.randrange(1280)}" cy="{rng.randrange(720)}" r="{rng.uniform(.45,2.1):.2f}" fill="white" opacity=".38"/>' for _ in range(640))
scene("jellyfish", f'<rect width="1280" height="720" fill="url(#g)"/>{rays}{plankton}<g opacity=".5" filter="url(#b4)">{bubbles}</g>', soft + '<radialGradient id="g" cx=".44" cy="0" r=".95"><stop stop-color="#218fba"/><stop offset=".6" stop-color="#073765"/><stop offset="1" stop-color="#020d21"/></radialGradient>')

scene("popcat", '<g filter="url(#b8)"><rect x="-30" y="-30" width="1340" height="780" fill="#a39a8a"/><rect width="1280" height="720" fill="url(#g)"/><rect x="60" y="-20" width="300" height="620" rx="4" fill="#d9d2c4"/><rect x="92" y="30" width="236" height="230" rx="4" fill="none" stroke="#b9b1a1" stroke-width="7"/><rect x="92" y="300" width="236" height="260" rx="4" fill="none" stroke="#b9b1a1" stroke-width="7"/><circle cx="336" cy="300" r="13" fill="#a08c5a"/><rect y="600" width="1280" height="120" fill="#8f7c66"/><rect y="592" width="1280" height="14" fill="#e6e0d4"/><rect width="1280" height="720" fill="url(#v)"/></g>', soft + '<linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#c9c0b0"/><stop offset="1" stop-color="#a39a8a"/></linearGradient><radialGradient id="v" cx=".5" cy=".4" r=".8"><stop offset=".5" stop-color="#000" stop-opacity="0"/><stop offset="1" stop-color="#1a130c" stop-opacity=".45"/></radialGradient>')

FEATURED = "dog potato hearts big-mouth popcat flowers pickle banana disguise slime cartoon baby icecream puppy neon face-swap".split()
character("potato", 60, "Potato Boss", "Patates Patron", 1.36, 0.235, 0.37, k=1.06, gap=0.201, eyes=-0.135, mouth=0.086)
character("pickle", 61, "Christmas Pickle", "Noel Turşusu", 1.32, 0.155, 0.26, k=0.65, gap=0.195, eyes=-0.16, mouth=0.092)
character("banana", 62, "Banana", "Muz", 1.333, 0.191, 0.143, k=0.55, gap=0.198, eyes=-0.335, mouth=-0.086)

character("icecream", 63, "Ice Cream", "Dondurma", 1.45, 0.17, 0.43, k=0.92)
character("jellyfish", 64, "Jellyfish", "Denizanası", 1.23, 0.48, 0.49, k=0.79, gap=0.212, eyes=-0.23, mouth=-0.012, fps=10, flex=1.0)
character("peanut", 65, "Peanut", "Fıstık", 1.29, 0.29, 0.38, k=0.84)
character("broccoli", 66, "Broccoli", "Brokoli", 1.19, -0.234, 0.34, k=0.81)
character("alien", 67, "Alien", "Uzaylı", 1.95, 0.12, 0.40, k=1.0, gap=0.30, eyes=-0.14, mouth=0.28)
# Fixed destinations in the painted pile share one live expression.
harvest = []
for x, y, w, h, turn in render3d.HARVEST:
    if x + w * 0.55 > 1280:  # A partial potato at the edge, without a face.
        continue
    a = math.radians(turn)
    for patch, dx, dy, scale in [(EYE_A,-.355,-.24,2.32), (EYE_B,.355,-.24,2.32), (MOUTH,0,.11,2.55)]:
        u, v = x + w * (dx*math.cos(a) - dy*math.sin(a)), y + w * (dx*math.sin(a) + dy*math.cos(a))
        harvest.append(part(patch, screen=[round(u/1280,5),round(v/720,5),round(w/720,5)], scale=scale, turn=turn))
effect("funny-potato", 104, "characters", "Funny Potato", "Komik Patatesler", [
    dict(type="overlay", texture="scene.webp"), dict(type="faceParts", feather=0.43, melt=0.88, parts=harvest)])
effect("popcat", 4, "characters", "Pop Cat", "Pop Cat", [
    dict(type="overlay", texture="scene.webp"),
    solid("effects/popcat/popcat.webp", HEAD, 1.24, y=0.55, alternate=dict(expression="jawOpen", above=0.145), flex=0.34)])

BLUSH = lambda color, k: dict(type="faceTexture", texture="blush.webp", blend="multiply", opacity=k)


def blush(id, color):
    svg(f"effects/{id}/blush.webp", 512, 512, f'<g transform="scale(.5)">{"".join(f"""<ellipse cx="{x:.0f}" cy="{y:.0f}" rx="96" ry="66" fill="{color}" opacity=".6" filter="url(#b30)"/>""" for x, y in (P(50), P(280)))}</g>', soft)


# A wet streak on the glass, timed with the tongue.
def streak(t):
    wet = track([(.43, 0), (.61, .74), (.80, .56), (1, 0)], t)
    top = track([(.43, 245), (.62, 42), (1, 42)], t)
    rand = random.Random(448)
    drops = ""
    for _ in range(32):
        x, y, r = rand.randint(48,208), rand.randint(0,192), rand.uniform(1,5)
        y += top + 45 * max(0,t-.6) * r/4
        drops += f'<ellipse cx="{x}" cy="{y:.1f}" rx="{r:.1f}" ry="{r*1.42:.1f}" fill="url(#drop)"/>'
    return f'<g opacity="{wet:.2f}"><path d="M45 281 Q26 {top+5:.0f} 119 {top:.0f} T210 269 Q150 291 45 281Z" fill="#f0fbff" opacity=".30" filter="url(#b8)"/>{drops}</g>'


sheet("effects/dog/streak.webp", 6, 260, 320, [streak(k / 30) for k in range(30)], blur("b8", 10) + '<radialGradient id="drop" cx=".37" cy=".25" r=".75"><stop stop-color="white"/><stop offset=".27" stop-color="#fff" stop-opacity=".35"/><stop offset=".77" stop-color="#506070" stop-opacity=".35"/><stop offset="1" stop-color="white" stop-opacity=".84"/></radialGradient>')
LICK = dict(frames=30, columns=6, fps=25, once=True, trigger=dict(expression="jawOpen", above=0.185))

effect("dog", 1, "cute", "Dog Face", "Köpek Yüzü", [
    dict(type="retouch", amount=0.5, brighten=0.06),
    solid("effects/dog/ears.webp", 10, 0.545, y=-0.143, z=-0.23),
    solid("effects/dog/snout.webp", 4, 0.471, y=0.052, z=-0.155),
    dict(type="sprite", texture="streak.webp", at=[13, 14], width=0.77, offset=[0, -0.31, 0.05], billboard=True, pinAt=14, **LICK),
    solid("effects/dog/tongue.webp", [13, 14], 0.66, y=-0.018, z=0.05, **LICK)], featured=True)
effect("puppy", 2, "cute", "Panting puppy", "Dilli köpek", [
    dict(type="retouch", amount=0.4),
    solid("effects/puppy/ears.webp", 10, 0.66, y=0.42, z=-0.32),
    solid("effects/puppy/nose.webp", 4, 0.25, y=0.0, z=-0.06),
    solid("effects/puppy/tongue.webp", [13, 14], 0.44, y=0.32, z=0.02, fps=20, trigger=dict(expression="jawOpen", above=0.2))], featured=True)
effect("cat", 3, "cute", "Cat Face", "Kedi Yüzü", [
    dict(type="retouch", amount=0.55, brighten=0.08),
    dict(type="warp", points=[dict(at=159, radius=0.2, bulge=0.18), dict(at=386, radius=0.2, bulge=0.18)]),
    solid("effects/cat/ears.webp", 10, 0.55, y=-0.164, z=-0.205),
    solid("effects/cat/whiskers.webp", 4, 0.577, y=0.050, z=-0.05)])
blush("bunny", "#f07a90")
svg("effects/bunny/nose.webp", 500, 420, '<path d="M196 60 C224 44 276 44 304 60 C318 82 280 118 250 122 C220 118 182 82 196 60Z" fill="url(#n)"/><ellipse cx="236" cy="66" rx="18" ry="7" fill="#fff" opacity=".6"/><g filter="url(#s)"><rect x="207" y="236" width="42" height="88" rx="10" fill="url(#t)"/><rect x="252" y="236" width="42" height="88" rx="10" fill="url(#t)"/></g>', '<filter id="s"><feDropShadow dx="0" dy="3" stdDeviation="3" flood-color="#000" flood-opacity=".5"/></filter><linearGradient id="n" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#ffb3c0"/><stop offset="1" stop-color="#d4607c"/></linearGradient><linearGradient id="t" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#d8d2cc"/><stop offset=".3" stop-color="#fff"/><stop offset="1" stop-color="#ece8e2"/></linearGradient>')
effect("bunny", 6, "cute", "Bunny", "Tavşan", [
    dict(type="retouch", amount=0.6, brighten=0.1), BLUSH("", 0.7),
    solid("effects/bunny/ears.webp", 10, 0.477, y=-0.205, z=-0.26),
    dict(type="sprite", texture="nose.webp", at=4, width=0.48, offset=[0, 0.15, 0])])
blush("hearts", "#ff5a8a")
effect("hearts", 5, "cute", "Heart Eyes", "Kalp Gözler", [
    dict(type="retouch", amount=0.6, brighten=0.12), BLUSH("", 1.0),
    solid("effects/hearts/heart.webp", EYE_R, 0.246, y=0.0, z=0.05, fps=14),
    solid("effects/hearts/heart.webp", EYE_L, 0.246, y=0.0, z=0.05, fps=14)], featured=True)
blush("flowers", "#f58a80")
effect("flowers", 7, "cute", "Flower Crown", "Çiçek Tacı", [
    dict(type="retouch", amount=0.75, brighten=0.14), BLUSH("", 0.8),
    dict(type="warp", points=[dict(at=159, radius=0.2, bulge=0.14), dict(at=386, radius=0.2, bulge=0.14), dict(at=152, radius=0.4, shift=[0, -0.03])]),
    solid("effects/flowers/flowers.webp", 10, 0.727, y=-0.05, z=-0.443),
    dict(type="color", saturation=1.06, brightness=0.02, highlights=[0.06, 0.03, 0.02], highlightsAmount=1)], featured=True)

# ---- things to wear ----
effect("disguise", 20, "funny", "Groucho", "Bıyıklı Gözlük", [solid("effects/disguise/disguise.webp", 168, 0.62, y=0.17, z=-0.12)], featured=True)
effect("sunglasses", 21, "funny", "Sunglasses", "Güneş Gözlüğü", [solid("effects/sunglasses/glasses.webp", 168, 0.76, y=0.055, z=-0.20)])
effect("king", 22, "funny", "Crown", "Taç", [solid("effects/king/crown.webp", 10, 0.74, y=-0.30, z=-0.40)])
effect("gentleman", 23, "funny", "Gentleman", "Beyefendi", [
    solid("effects/gentleman/mustache.webp", 164, 0.40, y=0.015, z=-0.05),
    solid("effects/gentleman/hat.webp", 10, 0.622, y=-0.196, z=-0.40)])
effect("slime", 24, "funny", "Slime", "Yeşil Jel", [
    solid("effects/slime/slime.webp", 10, 0.66, y=0.035, z=-0.24, fps=10, flex=0.53),
    dict(type="color", saturation=1.05, shadows=[-0.01, 0.05, -0.01], shadowsAmount=1)], featured=True)
effect("devil", 80, "dark", "Little devil", "Şeytan", [
    dict(type="iris", color=[0.95, 0.12, 0.1], opacity=0.9),
    solid("effects/devil/horns.webp", 10, 0.60, y=-0.27, z=-0.2),
    dict(type="color", contrast=1.08, saturation=0.95, vignette=0.7, shadows=[0.10, -0.02, -0.02], shadowsAmount=1)])


def googly(t):
    x, y = 100 + 34 * math.sin(t * math.tau), 112 + 22 * math.cos(t * math.tau * 2)
    return f'<circle cx="100" cy="100" r="92" fill="url(#w)" stroke="#2a2a30" stroke-width="3"/><circle cx="{x:.1f}" cy="{y:.1f}" r="43" fill="#09090c"/><circle cx="{x - 13:.1f}" cy="{y - 15:.1f}" r="9" fill="#fff" opacity=".85"/><path d="M34 74 A76 76 0 0 1 90 26" stroke="#fff" stroke-width="10" stroke-linecap="round" fill="none" opacity=".8"/>'


sheet("effects/googly/eye.webp", 6, 200, 200, [googly(k / 18) for k in range(18)], '<radialGradient id="w" cx=".42" cy=".36" r=".7"><stop offset="0" stop-color="#fff"/><stop offset=".75" stop-color="#eceef2"/><stop offset="1" stop-color="#a7acb8"/></radialGradient>')
effect("googly", 25, "funny", "Googly Eyes", "Oynak Gözler", [dict(type="sprite", texture="eye.webp", at=e, width=0.44, offset=[d, 0, 0.05], frames=18, columns=6, fps=15, flip=f) for e, d, f in ((EYE_R, -0.02, False), (EYE_L, 0.02, True))])

# Pizza: a slice wrapped around the face, jaw pulled into its tip.
fx, fy = FOREHEAD
rng = random.Random(8)
slice_ = f'M{P(127)[0] - 70:.0f} {fy - 60:.0f} L{P(356)[0] + 70:.0f} {fy - 60:.0f} L{P(365)[0] + 60:.0f} {P(365)[1]:.0f} L{CHIN[0]:.0f} {CHIN[1] + 60:.0f} L{P(136)[0] - 60:.0f} {P(136)[1]:.0f}Z'
pep = "".join(f'<g transform="translate({x:.0f} {y:.0f}) scale({k})"><circle r="70" fill="#8d1a0c"/><circle r="63" fill="url(#pep)"/><circle r="63" filter="url(#spots)" clip-path="url(#round)" opacity=".8"/><path d="M-44 -34 A56 56 0 0 1 10 -55" stroke="#ff9a72" stroke-width="7" stroke-linecap="round" fill="none" opacity=".55"/></g>' for x, y, k in [(fx - 118, fy + 140, .95), (fx + 122, fy + 146, 1.0), (NOSE[0], NOSE[1] - 46, .72), (P(50)[0] - 22, P(50)[1] + 38, .92), (P(280)[0] + 26, P(280)[1] + 44, .9), (CHIN[0] - 4, CHIN[1] - 34, .72)])
defs, base = face_base("#f2b63a", lips=True, inset=1.02, feather="b4", extra=f'<rect width="{S}" height="{S}" filter="url(#cheese)"/><rect width="{S}" height="{S}" filter="url(#burnt)"/>{pep}<path d="M0 0 H{S} V{fy + 58:.0f} Q{fx} {fy + 84:.0f} 0 {fy + 58:.0f}Z" fill="url(#crust)"/><rect width="{S}" height="{fy + 72:.0f}" filter="url(#burnt)" opacity=".7"/>')
svg("effects/pizza/paint.webp", S, S, base, defs + grain("cheese", "0.011 0.016", "0 0 0 0 1  0 0 0 0 0.90  0 0 0 0 0.55  3.4 0 0 0 -1.45", 3, 3) + grain("burnt", "0.03", "0 0 0 0 0.62  0 0 0 0 0.24  0 0 0 0 0.04  3.2 0 0 0 -1.75", 4, 8) + grain("spots", "0.07", "0 0 0 0 0.42  0 0 0 0 0.05  0 0 0 0 0.02  3 0 0 0 -1.5", 3, 5)
    + '<clipPath id="round"><circle r="63"/></clipPath><radialGradient id="pep" cx=".4" cy=".35" r=".75"><stop offset="0" stop-color="#e0492c"/><stop offset="1" stop-color="#b02514"/></radialGradient><linearGradient id="crust" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#8a4a18"/><stop offset=".7" stop-color="#d08a3c"/><stop offset="1" stop-color="#e8b468"/></linearGradient>')
effect("pizza", 26, "funny", "Pizza Face", "Pizza Surat", [
    dict(type="faceTexture", texture="paint.webp", opacity=0.97),
    dict(type="warp", points=[dict(at=172, radius=0.60, shift=[0.13, 0.0]), dict(at=397, radius=0.60, shift=[-0.13, 0.0]), dict(at=152, radius=0.40, shift=[0, 0.07]), dict(at=54, radius=0.45, shift=[-0.07, -0.04]), dict(at=284, radius=0.45, shift=[0.07, -0.04])])])
effect("face-swap", 27, "funny", "Face Swap", "Yüz Değiştirme", [dict(type="faceSwap")], featured=True)

# Rainbow pouring out of an open mouth.
def rainbow(t):
    w, h = 300, 720
    bands = ["#ff4d5e", "#ff9a3d", "#ffe04a", "#5fd66b", "#41b7f5", "#7a6cf0", "#d266e8"]
    edge = lambda k, y: 150 + (k - 3.5) * (17 + 14 * ease(y / 260)) + math.sin(y / 58 - t * math.tau) * 7 * ease(y / 160)
    ys = list(range(0, h + 40, 24))
    out = ""
    for k, c in enumerate(bands):
        side = [(edge(k, y), y) for y in ys] + [(edge(k + 1, y) + 1, y) for y in reversed(ys)]
        out += '<path d="M' + "L".join(f"{x:.1f} {y}" for x, y in side) + f'Z" fill="{c}"/>'
    out += "".join(f'<path d="M{edge(e, 30):.0f} {(y0 + t * 240) % 960 - 200:.0f} q{b} 60 0 120" stroke="#fff" stroke-width="9" stroke-linecap="round" fill="none" opacity=".5"/>' for e, y0, b in [(1.4, 0, 8), (3.2, 420, -8), (5.3, 200, 7), (2.2, 700, 6), (4.4, 880, -6)] for y0 in (y0, y0 + 240, y0 + 480, y0 + 720))
    out += "".join(f'<path transform="translate({x} {(y + t * 240) % 960 - 120:.0f}) scale({s})" d="M0 -20 C3 -5 5 -3 20 0 C5 3 3 5 0 20 C-3 5 -5 3 -20 0 C-5 -3 -3 -5 0 -20Z" fill="#fff"/>' for x, y0, s in [(40, 60, .9), (262, 150, 1.2), (66, 210, .6)] for y in (y0, y0 + 240, y0 + 480, y0 + 720))
    return f'<g mask="url(#top)">{out}</g>'


sheet("effects/rainbow/rainbow.webp", 6, 300, 720, [rainbow(k / 12) for k in range(12)], '<linearGradient id="f" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity="0"/><stop offset=".035" stop-color="#fff"/></linearGradient><mask id="top"><rect width="300" height="720" fill="url(#f)"/></mask>')
effect("rainbow", 28, "funny", "Rainbow mouth", "Gökkuşağı kusma", [
    dict(type="warp", points=[dict(at=EYE_R, radius=0.26, bulge=0.38), dict(at=EYE_L, radius=0.26, bulge=0.38)]),
    dict(type="sprite", texture="rainbow.webp", at=[13, 14], width=0.72, offset=[0, 0.84, 0.02], frames=12, columns=6, fps=18, trigger=dict(expression="jawOpen", above=0.22))])

# Streams of tears.
def tears(t):
    ys = list(range(0, 520, 20))
    wave = lambda y, s: 100 + s * (24 + 10 * ease(y / 200)) + math.sin(y / 34 - t * math.tau) * 5
    stream = "M" + "L".join(f"{x:.1f} {y}" for x, y in [(wave(y, -1), y) for y in ys] + [(wave(y, 1), y) for y in reversed(ys)]) + "Z"
    drops = "".join(f'<path transform="translate({x} {(y + t * 200) % 600 - 60:.0f}) scale({s})" d="M0 -22 C10 -6 14 2 14 9 A14 14 0 0 1 -14 9 C-14 2 -10 -6 0 -22Z" fill="url(#w)" stroke="#fff" stroke-width="2" stroke-opacity=".8"/>' for x, y0, s in [(36, 40, .8), (166, 140, 1)] for y in (y0, y0 + 200, y0 + 400))
    shine = "".join(f'<path d="M88 {(y + t * 200) % 600 - 80:.0f} v54" stroke="#fff" stroke-width="8" stroke-linecap="round" opacity=".75"/>' for y in (0, 200, 400))
    return f'<g mask="url(#fade)"><path d="{stream}" fill="url(#w)" stroke="#e8f8ff" stroke-width="3"/>{shine}{drops}</g>'


sheet("effects/cry/tears.webp", 6, 200, 480, [tears(k / 12) for k in range(12)], '<linearGradient id="w" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="#9fdcff" stop-opacity=".92"/><stop offset=".5" stop-color="#5bbcf7" stop-opacity=".78"/><stop offset="1" stop-color="#9fdcff" stop-opacity=".92"/></linearGradient><linearGradient id="f" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity="0"/><stop offset=".05" stop-color="#fff"/><stop offset=".75" stop-color="#fff"/><stop offset="1" stop-color="#fff" stop-opacity="0"/></linearGradient><mask id="fade"><rect width="200" height="480" fill="url(#f)"/></mask>')
effect("cry", 29, "funny", "Cry baby", "Sulu göz", [
    dict(type="warp", points=[dict(at=EYE_R, radius=0.27, bulge=0.4), dict(at=EYE_L, radius=0.27, bulge=0.4), dict(at=61, radius=0.14, shift=[0, 0.05]), dict(at=291, radius=0.14, shift=[0, 0.05]), dict(at=107, radius=0.14, shift=[0, -0.03]), dict(at=336, radius=0.14, shift=[0, -0.03])]),
    dict(type="sprite", texture="tears.webp", at=145, width=0.3, offset=[0, 0.35, 0.01], frames=12, columns=6, fps=18),
    dict(type="sprite", texture="tears.webp", at=374, width=0.3, offset=[0, 0.35, 0.01], frames=12, columns=6, fps=18, flip=True)])

# ---- faces taken apart ----
NO_EYES = [dict(at=[33, 133], size=[0.40, 0.30]), dict(at=[263, 362], size=[0.40, 0.30])]
NO_BROWS = [dict(at=9, size=[0.42, 0.22]), dict(at=[70, 107], size=[0.42, 0.22]), dict(at=[300, 336], size=[0.42, 0.22])]
NO_NOSE = [dict(at=[4, 2], size=[0.46, 0.36]), dict(at=6, size=[0.22, 0.36])]
NO_MOUTH = [dict(at=[0, 17], size=[0.64, 0.26], stretch=[0, 17])]


effect("no-nose", 30, "funny", "No nose", "Burunsuz", [
    dict(type="faceParts", erase=NO_NOSE + NO_EYES + NO_BROWS + NO_MOUTH, parts=[
        part(MOUTH, to=4, size=[0.62,0.19], shift=[0, 0.02], scale=1.71, lipMask=True, depth=-0.09),
        part(EYE_A, to=6, shift=[-0.23, -0.021], scale=1.58, depth=-0.104), part(EYE_B, to=6, shift=[0.23, -0.021], scale=1.58, depth=-0.104)])])
effect("derp", 31, "funny", "Squished face", "Sıkışık surat", [
    dict(type="faceParts", erase=NO_NOSE + NO_EYES + NO_BROWS + NO_MOUTH, parts=[
        part(EYE_A, to=4, shift=[-0.115, -0.09], scale=0.78), part(EYE_B, to=4, shift=[0.115, -0.09], scale=0.78),
        part(MOUTH, to=4, shift=[0, 0.03], scale=0.62)])])
effect("mega-mouth", 32, "funny", "All mouth", "Dev ağız", [
    dict(type="faceParts", erase=NO_NOSE + NO_EYES + NO_BROWS + NO_MOUTH, parts=[
        part(EYE_A, to=151, shift=[-0.17, 0.05], scale=0.85), part(EYE_B, to=151, shift=[0.17, 0.05], scale=0.85),
        part(MOUTH, to=4, shift=[0, -0.11], scale=1.95, lipMask=True)])])
effect("upside-down", 33, "funny", "Upside down", "Ters yüz", [
    dict(type="faceParts", erase=NO_NOSE + NO_EYES + NO_BROWS + NO_MOUTH, parts=[
        part(EYE_A, to=[13, 14], shift=[0.19, -0.03], turn=180, scale=1.1), part(EYE_B, to=[13, 14], shift=[-0.19, -0.03], turn=180, scale=1.1),
        part(MOUTH, to=168, shift=[0, 0.05], turn=180, scale=1.1)])])


# ---- face paint ----
defs, base = face_base("#f28a1e", extra=
    f'<path d="{curve(grow(pts(LIPS_OUT), 1.7, 2.3))}" fill="#fff6e8" filter="url(#b20)"/>'
    + "".join(f'<path d="{curve(grow(pts(e), 1.5, 2.6))}" fill="#fff6e8" filter="url(#b8)"/>' for e in (EYE_R, EYE_L)))
def stripes(points):
    out = ""
    for (x0, y0), (x1, y1), w in points:
        for f in (lambda x: x, lambda x: S - x):
            mx, my = (x0 + x1) / 2, (y0 + y1) / 2 - 16
            out += f'<path d="M{f(x0):.0f} {y0:.0f} Q{f(mx):.0f} {my - w:.0f} {f(x1):.0f} {y1:.0f} Q{f(mx):.0f} {my + w:.0f} {f(x0):.0f} {y0:.0f}Z" fill="#17100d"/>'
    return out
fx, fy = FOREHEAD
tiger = stripes([((P(234)[0] + 20, NOSE[1] - 60), (P(50)[0] + 40, NOSE[1] - 20), 17), ((P(234)[0] + 30, NOSE[1] + 30), (P(50)[0] + 34, NOSE[1] + 50), 16), ((P(58)[0] + 16, NOSE[1] + 150), (P(50)[0] + 40, NOSE[1] + 120), 15),
                  ((fx - 170, fy + 60), (fx - 40, fy + 120), 15), ((fx - 120, fy + 20), (fx - 26, fy + 66), 13), ((fx - 200, fy + 130), (fx - 60, fy + 172), 14)])
tiger += f'<path d="M{fx} {fy + 40} q-14 60 0 130 q14 -70 0 -130Z" fill="#17100d"/><path d="{curve(grow(pts([64, 4, 294, 2]), 1.15))}" fill="#241613"/>'
svg("effects/tiger/paint.webp", S, S, base + f'<g filter="url(#b1)">{tiger}</g>', defs + blur("b1", 1.2))
effect("tiger", 8, "cute", "Tiger", "Kaplan", [
    dict(type="faceTexture", texture="paint.webp", opacity=0.82),
    dict(type="iris", color=[0.85, 0.65, 0.1], opacity=0.9)])

left = [(P(127)[0] + 6, P(127)[1] - 26), (P(70)[0], P(70)[1] - 26), (P(105)[0], P(105)[1] - 20), (P(107)[0], P(107)[1] - 2), (P(168)[0], P(168)[1] - 6)]
low = [(P(195)[0], P(195)[1]), (P(126)[0] - 4, P(126)[1] - 16), (P(101)[0], P(101)[1] - 14), (P(50)[0], P(50)[1] - 44), (P(116)[0] - 10, P(116)[1] - 12)]
outline = left + mirror(left[:-1])[::-1] + mirror(low[1:])[::-1] + [low[0]] + low[1:]
eye_holes = curve(grow(pts(EYE_R), 1.35, 1.9)) + curve(grow(pts(EYE_L), 1.35, 1.9))
svg("effects/hero/mask.webp", S, S, f'<path d="{curve(outline)}{eye_holes}" fill="url(#r)" fill-rule="evenodd" stroke="#3b0410" stroke-width="7"/><path d="{eye_holes}" fill="none" stroke="#3b0410" stroke-width="9"/>', '<linearGradient id="r" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#f0304a"/><stop offset="1" stop-color="#9c0f2a"/></linearGradient>')
effect("hero", 68, "characters", "Hero", "Kahraman", [dict(type="faceTexture", texture="mask.webp", opacity=0.97), dict(type="color", contrast=1.1, saturation=1.12)])

diamonds = "".join(f'<path d="M{x:.0f} {y - 118:.0f} Q{x + 34:.0f} {y:.0f} {x:.0f} {y + 118:.0f} Q{x - 34:.0f} {y:.0f} {x:.0f} {y - 118:.0f}Z" fill="#2a6fe0"/>' for x, y in [(P(159)[0], P(145)[1]), (P(386)[0], P(145)[1])])
defs, base = face_base("#fbf7f2", extra=diamonds + f'<path d="{curve(grow(pts(LIPS_OUT), 1.32, 1.6))}" fill="#d9142f"/>' + "".join(f'<circle cx="{x:.0f}" cy="{y + 16:.0f}" r="52" fill="#f0506a" filter="url(#b8)"/>' for x, y in (P(50), P(280))))
svg("effects/clown/paint.webp", S, S, base, defs)
svg("effects/clown/nose.webp", 300, 300, '<circle cx="150" cy="150" r="140" fill="url(#g)"/><ellipse cx="105" cy="90" rx="38" ry="24" fill="#fff" opacity=".75" transform="rotate(-30 105 90)"/>', '<radialGradient id="g" cx=".35" cy=".3" r=".85"><stop offset="0" stop-color="#ff7a70"/><stop offset=".5" stop-color="#e3192b"/><stop offset="1" stop-color="#8e0716"/></radialGradient>')
effect("clown", 82, "dark", "Clown", "Palyaço", [
    dict(type="faceTexture", texture="paint.webp", opacity=0.85),
    dict(type="sprite", texture="nose.webp", at=4, width=0.24, offset=[0, -0.01, 0.03])])

sockets = f'<path d="{curve(grow(pts(EYE_R), 1.55, 3.3))}{curve(grow(pts(EYE_L), 1.55, 3.3))}" fill="#0d0b0d" filter="url(#b8)"/>'
nose = f'<path d="M{NOSE[0]:.0f} {NOSE[1] - 70:.0f} C{NOSE[0] - 50:.0f} {NOSE[1] - 10:.0f} {NOSE[0] - 52:.0f} {NOSE[1] + 34:.0f} {NOSE[0] - 14:.0f} {NOSE[1] + 26:.0f} L{NOSE[0]:.0f} {NOSE[1] + 8:.0f} L{NOSE[0] + 14:.0f} {NOSE[1] + 26:.0f} C{NOSE[0] + 52:.0f} {NOSE[1] + 34:.0f} {NOSE[0] + 50:.0f} {NOSE[1] - 10:.0f} {NOSE[0]:.0f} {NOSE[1] - 70:.0f}Z" fill="#0d0b0d"/>'
mx, my = (P(13)[0] + P(14)[0]) / 2, (P(13)[1] + P(14)[1]) / 2
half_w = (P(291)[0] - P(61)[0]) / 2 + 62
teeth = f'<path d="M{mx - half_w:.0f} {my:.0f} Q{mx:.0f} {my + 26:.0f} {mx + half_w:.0f} {my:.0f}" stroke="#0d0b0d" stroke-width="9" fill="none"/>' + "".join(f'<path d="M{mx + k * 30:.0f} {my - 44 + abs(k) * 4:.0f} q6 46 0 {104 - abs(k) * 9}" stroke="#0d0b0d" stroke-width="7" fill="none" stroke-linecap="round"/>' for k in range(-5, 6))
hollows = "".join(f'<path d="M{f(P(234)[0] + 26):.0f} {NOSE[1] + 6:.0f} Q{f(P(50)[0] + 20):.0f} {NOSE[1] + 50:.0f} {f(P(57)[0] - 44):.0f} {my + 10:.0f} Q{f(P(50)[0] - 40):.0f} {NOSE[1] + 130:.0f} {f(P(234)[0] + 26):.0f} {NOSE[1] + 6:.0f}Z" fill="#1c181b" opacity=".8" filter="url(#b8)"/>' for f in (lambda x: x, lambda x: S - x))
defs, base = face_base("#efeae0", extra=sockets + nose + hollows + teeth)
svg("effects/skull/paint.webp", S, S, base, defs)
effect("skull", 83, "dark", "Skull", "Kuru kafa", [dict(type="faceTexture", texture="paint.webp", opacity=0.9), dict(type="color", saturation=0.7, contrast=1.12, vignette=0.6)])

# ---- shape ----
effect("big-mouth", 10, "funny", "Big Mouth", "Koca Ağız", [
    dict(type="faceParts", erase=NO_NOSE + NO_MOUTH, feather=0.36, parts=[
        part(MOUTH, size=[0.64,0.20], to=4, shift=[0,0.007], scale=1.97, lipMask=True, depth=-0.125)]),
    dict(type="warp", points=[dict(at=e,radius=0.29,bulge=0.32) for e in (EYE_R,EYE_L)] +
         [dict(at=172,radius=0.51,shift=[-0.075,0.032]),dict(at=397,radius=0.51,shift=[0.075,0.032])])], featured=True)

effect("big-eyes", 11, "funny", "Big Eyes", "Koca Gözler", [dict(type="warp", points=[dict(at=EYE_R, radius=0.38, bulge=0.63), dict(at=EYE_L, radius=0.38, bulge=0.63), dict(at=[13, 14], radius=0.36, bulge=-0.63), dict(at=172, radius=0.45, shift=[0.07, 0]), dict(at=397, radius=0.45, shift=[-0.07, 0])])])
effect("baby", 12, "cute", "Baby Face", "Bebek Yüzü", [
    dict(type="retouch", amount=0.95, brighten=0.16), dict(type="faceTexture", texture="blush.webp", blend="multiply", opacity=0.55),
    dict(type="warp", points=[dict(at=EYE_R, radius=0.30, bulge=0.34), dict(at=EYE_L, radius=0.30, bulge=0.34), dict(at=4, radius=0.24, bulge=-0.42), dict(at=[13, 14], radius=0.28, bulge=-0.38),
        dict(at=152, radius=0.55, shift=[0, -0.084]), dict(at=205, radius=0.42, bulge=0.20, shift=[-0.03, 0.02]), dict(at=425, radius=0.42, bulge=0.20, shift=[0.03, 0.02]), dict(at=151, radius=0.68, bulge=0.23)])], featured=True)
blush("baby", "#f58a86")
effect("big-nose", 13, "funny", "Big Nose", "Koca Burun", [dict(type="warp", points=[dict(at=4, radius=0.46, bulge=0.60), dict(at=[13, 14], radius=0.30, bulge=-0.65, shift=[0, 0.05]), dict(at=EYE_R, radius=0.24, bulge=-0.35), dict(at=EYE_L, radius=0.24, bulge=-0.35)])])
effect("chubby", 14, "funny", "Chubby", "Tombul", [dict(type="warp", points=[dict(at=205, radius=0.62, bulge=0.32, shift=[-0.11, 0]), dict(at=425, radius=0.62, bulge=0.32, shift=[0.11, 0]), dict(at=152, radius=0.5, bulge=0.25), dict(at=[1, 168], radius=0.4, bulge=-0.22)])])
effect("tiny-face", 15, "funny", "Tiny Face", "Minik Yüz", [dict(type="warp", points=[dict(at=[1, 168, 0], radius=0.85, bulge=-0.80)])])
effect("big-head", 16, "funny", "Big Brain", "Koca Kafa", [dict(type="warp", points=[dict(at=10, radius=1.0, bulge=0.45), dict(at=172, radius=0.5, shift=[0.13, 0]), dict(at=397, radius=0.5, shift=[-0.13, 0])])])
effect("warp", 17, "funny", "Face Warp", "Eğri Büğrü", [dict(type="warp", points=[dict(at=EYE_R, radius=0.34, bulge=0.60), dict(at=EYE_L, radius=0.30, bulge=-0.50), dict(at=[13, 14], radius=0.45, bulge=0.30, shift=[0.14, 0.03]), dict(at=4, radius=0.32, shift=[-0.11, 0]), dict(at=205, radius=0.5, shift=[-0.10, -0.04]), dict(at=152, radius=0.5, shift=[0.12, 0.05])])])
effect("faceless", 81, "dark", "Faceless", "Yüzsüz", [dict(type="faceParts", erase=NO_NOSE + NO_EYES + NO_BROWS + NO_MOUTH), dict(type="retouch", amount=0.8)])

# ---- whole-picture styles ----
# Soft coloured shadows and bounced light follow the mesh under the cartoon pass.
def pool(at, dx, dy, w, h, color, opacity):
    x, y = P(at)
    return f'<ellipse cx="{x+dx:.1f}" cy="{y+dy:.1f}" rx="{w}" ry="{h}" fill="{color}" opacity="{opacity}" filter="url(#b20)"/>'


model = pool(151, -46, 0, 123, 80, "#ffe2ba", .22) + pool(152, 0, -63, 86, 42, "#ffdeaf", .23)
for eye, cheek, jaw, sign in [(159,50,172,-1),(386,280,397,1)]:
    model += pool(eye, 0, -12, 116, 57, "#4d1229", .43)
    model += pool(cheek, 0, 0, 90, 56, "#fa5244", .18)
    model += pool(cheek, -sign*23, -16, 66, 19, "#ffe4b7", .33)
    model += pool(jaw, 0, -25, 62, 211, "#49203c", .45)
model += pool(2, 0, 8, 52, 18, "#4d1725", .40) + pool(4, -9, -12, 42, 28, "#ffded2", .29)
model += pool(17, 0, 30, 75, 19, "#611830", .3)
model += f'<path d="{LIPS_D}" fill="#b43451" fill-rule="evenodd" opacity=".31" filter="url(#b4)"/>'
defs, obj = face_base("none", extra=model)
svg("effects/cartoon/light.webp", S,S,obj,defs)
effect("cartoon", 90, "color", "Cartoon Face", "Çizgi Film Yüzü", [
    dict(type="retouch", amount=1.0, brighten=0.1),
    dict(type="faceTexture", texture="light.webp", opacity=0.70),
    dict(type="iris", color=[0.34,0.63,0.74], opacity=0.56),
    dict(type="warp", points=[dict(at=EYE_R, radius=0.32, bulge=0.44), dict(at=EYE_L, radius=0.32, bulge=0.44), dict(at=4, radius=0.24, bulge=-0.31), dict(at=172, radius=0.45, shift=[0.05, 0]), dict(at=397, radius=0.45, shift=[-0.05, 0])]),
    dict(type="style", look="cartoon")], featured=True)
effect("neon", 91, "color", "Neon", "Neon", [dict(type="style", look="neon")], featured=True)
effect("glitch", 92, "color", "Glitch", "Sinyal Bozukluğu", [dict(type="style", look="glitch")])

# ---- colour looks ----
effect("sunset", 93, "color", "Sunset", "Gün batımı", [dict(type="color", contrast=1.06, saturation=1.12, shadows=[0.08, 0.0, 0.08], shadowsAmount=0.8, highlights=[0.12, 0.05, -0.08], highlightsAmount=0.9, vignette=0.35)])
effect("film", 94, "color", "Old film", "Eski film", [dict(type="color", saturation=0.0, contrast=1.18, brightness=0.02, vignette=0.9, grain=0.13)])
effect("retro", 95, "color", "Retro", "Retro", [dict(type="color", saturation=0.82, contrast=0.94, shadows=[0.06, 0.04, 0.12], shadowsAmount=1.0, highlights=[0.06, 0.03, -0.10], highlightsAmount=1.0, grain=0.05, vignette=0.4)])
effect("cold", 97, "color", "Winter", "Kış", [dict(type="color", saturation=0.88, contrast=1.05, shadows=[-0.02, 0.03, 0.12], shadowsAmount=0.9, highlights=[-0.04, 0.02, 0.06], highlightsAmount=0.9)])

# ---- backgrounds ----
effect("blur", 100, "background", "Blur background", "Bulanık arka plan", [dict(type="background", blur=2.4)])
effect("studio", 101, "background", "Studio", "Stüdyo", [dict(type="background", image="studio.webp")])
svg("effects/studio/studio.webp", 1280, 720, '<rect width="1280" height="720" fill="url(#g)"/><ellipse cx="640" cy="760" rx="760" ry="180" fill="#0d1018" opacity=".45"/>', '<radialGradient id="g" cx=".5" cy=".42" r=".75"><stop offset="0" stop-color="#8b98ad"/><stop offset=".55" stop-color="#4a566b"/><stop offset="1" stop-color="#1b212d"/></radialGradient>')
# Three receding rows of towers, defocused windows and reflections across the water.
rng = random.Random(57)
blocks, glints = [], []
for row, base in enumerate(("#484261","#292d50","#171832")):
    x = -60
    while x < 1280:
        width = rng.randint(36,106)
        y = rng.randint(105+row*84, 351+row*61)
        edge = x + int(width*.68)
        blocks.append(f'<path fill="{base}" d="M{x} 545V{y}l{edge-x} -10L{x+width} {y}V545Z"/><path d="M{edge} {y-10}l{x+width-edge} 10V545H{edge}Z" fill="#0c1228" opacity=".51"/>')
        if rng.random()<.32:
            blocks.append(f'<path d="M{edge} {y}v-48" stroke="{base}" stroke-width="4"/><circle cx="{edge}" cy="{y-48}" r="4" fill="#ff4167"/>')
        for xx in range(x+6,x+width-5,11):
            color = rng.choice(["#ffb47e","#ffe09f","#6aabff","#b2dafa","#d887bf"])
            for yy in range(y+6,540,15):
                if rng.random()<.45:
                    blocks.append(f'<rect x="{xx}" y="{yy}" width="6" height="8" fill="{color}" opacity="{rng.uniform(.24,1):.2f}"/>')
            for _ in range(15):
                glints.append(f'<rect x="{xx+rng.randint(-14,14)}" y="{rng.randint(547,720)}" width="{rng.randint(6,32)}" height="3" fill="{color}" opacity="{rng.uniform(.1,.42):.2f}"/>')
        x+=width+rng.randint(0,18)
bokeh = "".join(f'<circle cx="{rng.uniform(0,1280):.0f}" cy="{rng.gauss(552,46):.0f}" r="{rng.uniform(7,32):.0f}" fill="{rng.choice(["#ffb35c","#ff7a6b","#ffd98a","#7ab8ff","#c98cff"])}" opacity="{rng.uniform(.13,.40):.2f}"/>' for _ in range(77))
svg("effects/night-city/city.webp",1280,720, f'<rect width="1280" height="720" fill="url(#g)"/><g filter="url(#b4)">{"".join(blocks+glints)}</g><g filter="url(#b2)">{bokeh}</g>',
    '<linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop stop-color="#0c1d42"/><stop offset=".34" stop-color="#715687"/><stop offset=".66" stop-color="#fc9786"/><stop offset=".76" stop-color="#302747"/><stop offset="1" stop-color="#0e152d"/></linearGradient>' + blur("b2", 2.5)+blur("b4",3.8))
effect("night-city", 102, "background", "Night city", "Gece şehir", [dict(type="background", image="city.webp")])
random.seed(2)
stars = "".join(f'<circle cx="{random.uniform(0, 1280):.0f}" cy="{random.uniform(0, 720):.0f}" r="{abs(random.gauss(0, 1.3)) + .4:.1f}" fill="{random.choice(["#fff", "#cfe0ff", "#ffe6c9"])}" opacity="{random.uniform(.4, 1):.2f}"/>' for _ in range(420))
svg("effects/space/space.webp", 1280, 720, f'<rect width="1280" height="720" fill="#05060f"/><ellipse cx="330" cy="260" rx="460" ry="220" transform="rotate(-24 330 260)" fill="#5a2a9c" opacity=".55" filter="url(#n)"/><ellipse cx="960" cy="430" rx="420" ry="190" transform="rotate(-20 960 430)" fill="#14509c" opacity=".6" filter="url(#n)"/>{stars}<circle cx="1090" cy="150" r="82" fill="url(#pl)"/><ellipse cx="1090" cy="150" rx="140" ry="26" transform="rotate(-18 1090 150)" fill="none" stroke="#e8c79a" stroke-width="9" opacity=".8"/>', '<filter id="n" x="-50%" y="-80%" width="200%" height="260%"><feGaussianBlur stdDeviation="70"/></filter><radialGradient id="pl" cx=".35" cy=".3" r=".8"><stop offset="0" stop-color="#ffd9a0"/><stop offset="1" stop-color="#8a4a2a"/></radialGradient>')
effect("space", 103, "background", "Space", "Uzay", [dict(type="background", image="space.webp")])

PAGE = b"""<script>(async()=>{const jobs=await(await fetch('/jobs')).json();for(const[path,svg,w,h]of jobs){const i=new Image();i.src='data:image/svg+xml;base64,'+svg;for(let n=0;;n++)try{await i.decode();break}catch(e){if(n>4)throw path+': '+e;await new Promise(r=>setTimeout(r,300))}
const c=document.createElement('canvas');c.width=w;c.height=h;c.getContext('2d').drawImage(i,0,0,w,h);await fetch('/save?'+path,{method:'POST',body:c.toDataURL(path.endsWith('.webp')?'image/webp':'image/png',.92).split(',')[1]});}await fetch('/done',{method:'POST'});})().catch(e=>fetch('/error',{method:'POST',body:String(e)}))</script>"""


def rasterise(browser):
    done, errors = threading.Event(), []

    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, *a):
            pass

        def reply(self, body=b"", kind="text/html"):
            self.send_response(200)
            self.send_header("Content-Type", kind)
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            self.reply(json.dumps([[p, base64.b64encode(s.encode()).decode(), w, h] for p, (s, w, h) in images.items()]).encode() if self.path == "/jobs" else PAGE)

        def do_POST(self):
            body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
            if self.path.startswith("/save?") and self.path[6:] in images:
                out = ROOT / self.path[6:]
                out.parent.mkdir(parents=True, exist_ok=True)
                data = base64.b64decode(body)
                if not out.exists() or out.read_bytes() != data:
                    out.write_bytes(data)
            elif self.path == "/error":
                errors.append(body.decode())
            self.reply()
            if self.path in ("/done", "/error"):
                done.set()

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    profile = tempfile.mkdtemp()
    p = subprocess.Popen([browser, "--headless=new", "--no-first-run", f"--user-data-dir={profile}", f"http://127.0.0.1:{server.server_port}/"], stderr=subprocess.DEVNULL)
    ok = done.wait(60)
    p.terminate()
    p.wait(45)
    shutil.rmtree(profile, ignore_errors=True)
    if errors or not ok:
        sys.exit(f"drawing failed: {errors or 'timeout'}")


import portraits
portraits.place(effects)
for tear in effects["cry"]["layers"][1:]:
    tear.update(width=.185, offset=[0,.224,.018], opacity=.58, fps=12)
effects["freckles"]["layers"][-1]["opacity"] = 1
effects["smooth"]["layers"][0].update(amount=1, brighten=.13)
images = {p:v for p,v in images.items() if portraits.original(p)}
effect("anime", 35, "cute", "Anime Eyes", "Anime Gözleri", [
    dict(type="retouch", amount=.94, brighten=.13),
    dict(type="iris", color=[.51,.35,.92], opacity=.97),
    dict(type="warp", points=[dict(at=eye,radius=.36,bulge=.57) for eye in (EYE_R,EYE_L)] +
         [dict(at=4,radius=.27,bulge=-.36),dict(at=172,radius=.42,shift=[.07,0]),
          dict(at=397,radius=.42,shift=[-.07,0])]),
    dict(type="style", look="cartoon")])
effect("shook", 33, "funny", "Startled", "Şaşkın", [
    dict(type="warp", points=[dict(at=eye, radius=.37, bulge=.61) for eye in (EYE_R,EYE_L)] +
         [dict(at=i,radius=.24,shift=[0,-.036]) for i in (105,334)] +
         [dict(at=[13,14], radius=.31, bulge=-.38)])])
effect("tongue-tied", 34, "funny", "Tongue Tied", "Dilim Dolandı", [
    dict(type="warp", points=[dict(at=[13,14],radius=.38,bulge=.42)]),
    dict(type="sprite",at=[13,14],texture="tongue.webp",width=.74,offset=[0,.36,.08],
         frames=12,columns=6,fps=15,flex=1,trigger=dict(expression="jawOpen",above=.14))])
for order, (mode, tr) in enumerate([("stretch", "Uzat"), ("glide", "Kaydır"), ("break", "Dondur")], 120):
    effect("mosh-" + mode, order, "color", "Datamosh " + mode.title(), "Datamosh " + tr,
           [dict(type="mosh", mode=mode, repeats=4, opacity=0.5)])
if sys.argv[1] == "--mosh":
    effects = {k: v for k, v in effects.items() if k.startswith("mosh-")}
elif sys.argv[1] != "--json":
    rasterise(sys.argv[1])
for id, e in effects.items():
    d = ROOT / "effects" / id
    d.mkdir(parents=True, exist_ok=True)
    (d / "effect.json").write_text(json.dumps(e, indent=2, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n")
print(len(effects), "effects,", len(images), "images")
