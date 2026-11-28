# Ink past the page area: the same scene snapped with GPU pages and with CPU tiles
# (scripts/clip-check.sh) must agree everywhere outside the page areas (every `viewport`, and a
# split's `viewport-N`, in the tree): the toolbar, the rows under it, the split's headers, the
# frame's corners and the window around them. GPU pages are composited in an effect slot, outside
# Rune's own drawing; drawn past their clip they covered the toolbar (Rune 9508661) and squared
# the panel's rounded corners (`frame-clip`: inside a page area's rectangle but outside its
# rounded one is checked too). A pixel counts when a channel differs by more than 24. Rune draws
# everything but the pages the same both ways (0 pixels differ in a good run), so more than 8
# fails: a squared corner is about 100, ink over the toolbar 180,000.
# Usage: clip-check.py GPU.png CPU.png TREE.json SCALE
import json, sys
from PIL import Image, ImageChops, ImageDraw
gpu, cpu, tree, s = sys.argv[1], sys.argv[2], sys.argv[3], float(sys.argv[4])
a, b = Image.open(gpu).convert("RGB"), Image.open(cpu).convert("RGB")
pages, frames = [], []
def walk(n):
    if isinstance(n, dict):
        key = n.get("key") or ""
        if n.get("rect") and (key in ("viewport", "frame-clip") or key.startswith("viewport-")):
            x, y, w, h = n["rect"]
            (frames if key == "frame-clip" else pages).append((x * s, y * s, (x + w) * s, (y + h) * s))
        for v in n.values(): walk(v)
    elif isinstance(n, list):
        for v in n: walk(v)
walk(json.load(open(tree)))
diff = ImageChops.difference(a, b).convert("L").point(lambda v: 255 if v > 24 else 0)
mask = Image.new("L", a.size, 255)
for x0, y0, x1, y1 in pages:
    # The page area, and the pixel around it its edge's anti-aliasing may reach.
    mask.paste(0, (int(x0) - 1, int(y0) - 1, int(x1 + 0.999) + 1, int(y1 + 0.999) + 1))
# The panel's rounded corners: what's outside its rounded rectangle (and a pixel of its edge) is
# checked even inside a page area.
for x0, y0, x1, y1 in frames:
    inside = Image.new("L", a.size, 0)
    ImageDraw.Draw(inside).rounded_rectangle((x0 - 1, y0 - 1, x1 + 1, y1 + 1), radius=10 * s + 1, fill=255)
    outside = ImageChops.invert(inside)
    box = Image.new("L", a.size, 0)
    box.paste(255, (int(x0), int(y0), int(x1 + 0.999), int(y1 + 0.999)))
    mask = ImageChops.lighter(mask, ImageChops.multiply(outside, box))
off = ImageChops.multiply(diff, mask)
bad, checked = off.histogram()[255], mask.histogram()[255]
box = off.getbbox()
print(f"{len(pages)} page area(s); {bad} of {checked} pixels outside them differ" + (f", within {tuple(round(v / s) for v in box)} (points)" if box else ""))
sys.exit(1 if bad > 8 else 0)
