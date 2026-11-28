#!/usr/bin/env python3
"""Blank-page miss test set for reader-ocr's blank check (GrayImage::is_blank).

Every "content" image has something a reader could want recognised, however
faint or small; the check must never call one of them blank. "blank" images
are real empty scan pages (dust and paper texture only); skipping them is the
speed win, but missing one only costs time.

Backgrounds: empty pages of a real scan rendered at 200 and 300 dpi (pass them
as arguments: PNG files named <anything>-<dpi>dpi.png), plus clean white paper
and a dark cover. Writes bench/data/blank/*.png and manifest.json.

Usage: blank_set.py BG.png... (see examples/bench.rs)
"""
import json, os, random, re, sys
import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "data", "blank")
SUP = "/System/Library/Fonts/Supplemental/"
TIMES = SUP + "Times New Roman.ttf"
ARIAL = SUP + "Arial.ttf"
rng = random.Random(7)


def font(path, pt, dpi):
    return ImageFont.truetype(path, max(4, round(pt * dpi / 72)))


def text_layer(size, items, dpi, mirror=False):
    """RGBA layer with the given (text, pt, rgb, font, (fx, fy)) items."""
    layer = Image.new("RGBA", size, (0, 0, 0, 0))
    d = ImageDraw.Draw(layer)
    for text, pt, rgb, path, (fx, fy) in items:
        d.text((size[0] * fx, size[1] * fy), text, font=font(path, pt, dpi), fill=rgb + (255,))
    if mirror:
        layer = layer.transpose(Image.FLIP_LEFT_RIGHT)
    return layer


def compose(bg, layer, alpha=1.0, blur=0.0):
    if blur:
        layer = layer.filter(ImageFilter.GaussianBlur(blur))
    if alpha < 1.0:
        a = np.asarray(layer).copy()
        a[..., 3] = (a[..., 3] * alpha).astype(np.uint8)
        layer = Image.fromarray(a)
    out = bg.convert("RGBA")
    out.alpha_composite(layer)
    return out.convert("RGB")


def noisy(im, sigma, seed):
    a = np.asarray(im).astype(np.float32)
    a += np.random.default_rng(seed).normal(0, sigma, a.shape[:2])[..., None]
    return Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))


def cases(dpi):
    words = ["the", "Act", "of", "42", "ibid.", "see p. 7"]
    w = lambda: rng.choice(words)
    pos = lambda: (rng.uniform(0.15, 0.7), rng.uniform(0.15, 0.8))
    return [
        ("small-word-8pt", [(w(), 8, (25, 25, 25), TIMES, pos())], {}),
        ("tiny-word-6pt", [(w(), 6, (30, 30, 30), TIMES, pos())], {}),
        ("one-letter-8pt", [("a", 8, (30, 30, 30), TIMES, pos())], {}),
        ("page-number-faint", [("17", 9, None, TIMES, (0.48, 0.93))], {"faint": 45}),
        ("page-number-very-faint", [("203", 8, None, TIMES, (0.48, 0.94))], {"faint": 25}),
        ("lone-digit-faint", [("5", 9, None, TIMES, (0.49, 0.94))], {"faint": 40}),
        ("lone-digit-very-faint", [("7", 8, None, TIMES, (0.49, 0.94))], {"faint": 25}),
        ("lone-letter-6pt", [("I", 6, (40, 40, 40), TIMES, pos())], {}),
        ("light-grey-text", [("Light grey caption text", 9, (200, 200, 200), ARIAL, pos())], {}),
        ("footnote-6pt", [("1 See the note on page 12 of the second volume.", 6, (40, 40, 40), TIMES, (0.12, 0.9))], {}),
        ("pencil-note", [("checked 3/4", 10, (150, 150, 155), ARIAL, pos())], {"blur": 0.8}),
        ("light-red-stamp", [("RECEIVED", 14, (235, 160, 160), ARIAL, pos())], {}),
        ("light-blue-ink", [("approved", 10, (150, 180, 235), TIMES, pos())], {}),
        ("pale-yellow-text", [("highlight", 10, (235, 215, 120), ARIAL, pos())], {}),
        ("show-through-only", [("Mirrored text from the back of the leaf " * 2, 11, (30, 30, 30), TIMES, (0.08, y)) for y in (0.2, 0.25, 0.3, 0.35, 0.4)], {"mirror": True, "alpha": 0.10, "blur": 1.2}),
        ("show-through-plus-number", [("Mirrored text from the back of the leaf " * 2, 11, (30, 30, 30), TIMES, (0.08, y)) for y in (0.2, 0.3, 0.4)], {"mirror": True, "alpha": 0.10, "blur": 1.2, "extra": [("5", 9, None, TIMES, (0.49, 0.94))], "faint": 40}),
    ]


def main():
    os.makedirs(OUT, exist_ok=True)
    bgs = []
    for p in sys.argv[1:]:
        dpi = int(re.search(r"(\d+)dpi", p).group(1))
        bgs.append((os.path.basename(p).split("-")[0], dpi, Image.open(p).convert("RGB")))
    for dpi in (200, 300):
        size = (int(4.25 * dpi), int(5.8 * dpi))
        bgs.append(("white", dpi, noisy(Image.new("RGB", size, (250, 250, 248)), 2.0, dpi)))
        bgs.append(("cover", dpi, noisy(Image.new("RGB", size, (40, 32, 28)), 3.0, dpi + 1)))
    manifest = []
    # Content goes on a few backgrounds of each kind and resolution; every
    # empty page is also checked as it is.
    with_content = set()
    for kind in ("scan", "white", "cover"):
        for dpi in (200, 300):
            with_content.update([i for i, b in enumerate(bgs) if b[0].startswith(kind) and b[1] == dpi][:4])
    for bi, (name, dpi, bg) in enumerate(bgs):
        tag = f"{name}-{dpi}"
        bg.save(os.path.join(OUT, f"blank-{tag}.png"))
        manifest.append({"file": f"blank-{tag}.png", "dpi": dpi, "expect": "blank", "case": "empty " + name})
        if bi not in with_content:
            continue
        paper = np.asarray(bg).reshape(-1, 3)
        paper_rgb = tuple(int(v) for v in np.median(paper, axis=0))
        for case, items, opt in cases(dpi):
            dark_bg = sum(paper_rgb) < 300
            def col(c):
                if c is None:  # faint: a little darker (or lighter) than the paper
                    f = opt.get("faint", 40)
                    return tuple(min(255, v + f) for v in paper_rgb) if dark_bg else tuple(max(0, v - f) for v in paper_rgb)
                if dark_bg:  # light print on a dark cover
                    return tuple(255 - v for v in c)
                return c
            its = [(t, pt, col(c), f, at) for t, pt, c, f, at in items]
            ex = [(t, pt, col(c), f, at) for t, pt, c, f, at in opt.get("extra", [])]
            im = compose(bg, text_layer(bg.size, its, dpi, opt.get("mirror", False)), opt.get("alpha", 1.0), opt.get("blur", 0.0))
            if ex:
                im = compose(im, text_layer(bg.size, ex, dpi))
            f = f"{case}-{tag}.png"
            im.save(os.path.join(OUT, f))
            manifest.append({"file": f, "dpi": dpi, "expect": "content", "case": case + " on " + name})
    with open(os.path.join(OUT, "manifest.json"), "w") as fh:
        json.dump(manifest, fh, indent=1)
    print(len(manifest), "images in", OUT)


if __name__ == "__main__":
    main()
