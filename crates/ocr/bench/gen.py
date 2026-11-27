#!/usr/bin/env python3
"""Generate the reader-ocr benchmark corpus with exact ground truth.

Every page is rendered here, word by word, so each word's ink box, line,
block and reading-order index are known exactly. Degradations (scan noise,
phone-photo perspective and lighting, low resolution, rotation) are applied
afterwards and the boxes are transformed with them.

Sources (fetched by fetch-sources.sh into ~/.cache/reader-ocr/sources):
  - Project Gutenberg #1342, #1228, #2701 (public domain) for English prose
  - UDHR translations from the NLTK udhr2 corpus (Arabic, Chinese, Japanese)
  - macOS desktop pictures (local only, never committed) for non-text photos
Fonts are the macOS system fonts.

Usage: gen.py [OUT_DIR]   (default: bench/data next to this file)
"""
import json, math, os, random, re, sys, unicodedata
import numpy as np
from PIL import Image, ImageDraw, ImageFont, ImageFilter

SRC = os.environ.get("OCR_BENCH_SOURCES", os.path.expanduser("~/.cache/reader-ocr/sources"))
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "data")
SUP = "/System/Library/Fonts/Supplemental/"
SYS = "/System/Library/Fonts/"
FONTS = {
    "times": SUP + "Times New Roman.ttf",
    "georgia": SUP + "Georgia.ttf",
    "georgia-b": SUP + "Georgia Bold.ttf",
    "charter": SUP + "Charter.ttc",
    "palatino": SYS + "Palatino.ttc",
    "baskerville": SUP + "Baskerville.ttc",
    "helvetica": SYS + "Helvetica.ttc",
    "arial": SUP + "Arial.ttf",
    "arial-b": SUP + "Arial Bold.ttf",
    "verdana": SUP + "Verdana.ttf",
    "sf": SYS + "SFNS.ttf",
    "courier": SUP + "Courier New.ttf",
    "zh": SYS + "Hiragino Sans GB.ttc",
    "ja": SYS + "ヒラギノ明朝 ProN.ttc",
    "ja-sans": SYS + "ヒラギノ角ゴシック W3.ttc",
    "ar": SYS + "SFArabic.ttf",
}
_font_cache = {}


def font(name, px):
    key = (name, int(px))
    if key not in _font_cache:
        _font_cache[key] = ImageFont.truetype(FONTS[name], int(px), layout_engine=ImageFont.Layout.RAQM)
    return _font_cache[key]


# ---------------- text sources ----------------

def gutenberg(name):
    t = open(os.path.join(SRC, name), encoding="utf-8", errors="replace").read()
    s = t.find("*** START")
    e = t.find("*** END")
    t = t[t.find("\n", s) + 1 : e if e > 0 else None]
    paras = []
    for p in re.split(r"\n\s*\n", t):
        p = " ".join(p.split())
        p = p.replace("_", "")
        if 250 <= len(p) <= 1400 and not p.isupper() and "CHAPTER" not in p and "[Illustration" not in p:
            paras.append(p)
    return paras


def udhr(lang):
    t = open(os.path.join(SRC, "udhr_zip/udhr2", lang + ".txt"), encoding="utf-8").read()
    lines = [l.strip() for l in t.splitlines() if l.strip()]
    return lines


# ---------------- page model ----------------

class Page:
    def __init__(self, w, h, bg=(255, 255, 255)):
        self.img = Image.new("RGB", (w, h), bg)
        self.draw = ImageDraw.Draw(self.img)
        self.words = []
        self.blocks_text = []
        self.block = -1
        self.line = -1
        self.order = 0

    def new_block(self):
        self.block += 1
        self.blocks_text.append("")

    def new_line(self):
        self.line += 1

    def word(self, x, y, text, f, fill=(20, 20, 20), direction=None):
        """Draw a word with its baseline-left (or baseline-right for rtl) at x, y."""
        bb = self.draw.textbbox((x, y), text, font=f, anchor="ls", direction=direction)
        bb = (math.floor(bb[0]), math.floor(bb[1]), math.ceil(bb[2]), math.ceil(bb[3]))
        pad = 4
        m = Image.new("L", (bb[2] - bb[0] + 2 * pad, bb[3] - bb[1] + 2 * pad), 0)
        ImageDraw.Draw(m).text((x - bb[0] + pad, y - bb[1] + pad), text, font=f, fill=255, anchor="ls", direction=direction)
        ib = m.getbbox()
        self.draw.text((x, y), text, font=f, fill=fill, anchor="ls", direction=direction)
        if ib is None:
            return
        x0, y0, x1, y1 = ib[0] + bb[0] - pad, ib[1] + bb[1] - pad, ib[2] + bb[0] - pad, ib[3] + bb[1] - pad
        self.words.append({"text": text, "quad": [[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
                           "order": self.order, "line": self.line, "block": self.block})
        self.order += 1

    def add_copy(self, s, sep=" "):
        b = self.blocks_text[self.block]
        self.blocks_text[self.block] = (b + sep + s) if b else s

    def copy_text(self):
        return "\n".join(t for t in self.blocks_text if t)


def wrap_latin(tokens, f, width, hyphenate=True):
    """Greedy wrap. Returns lines of (word, joined_with_next_line) tuples."""
    space = f.getlength(" ")
    lines, cur, cur_w = [], [], 0.0
    toks = list(tokens)
    i = 0
    while i < len(toks):
        t = toks[i]
        w = f.getlength(t)
        need = w if not cur else cur_w + space + w
        if need <= width:
            cur.append((t, False))
            cur_w = need
            i += 1
            continue
        # Try to hyphenate a long alphabetic word.
        core = t.rstrip(".,;:!?\"')")
        if hyphenate and len(core) >= 8 and core.isalpha():
            for k in range(len(core) - 3, 3, -1):
                head = t[:k] + "-"
                hw = f.getlength(head)
                if (hw if not cur else cur_w + space + hw) <= width:
                    cur.append((head, True))
                    toks[i] = t[k:]
                    break
            else:
                pass
        if cur:
            lines.append(cur)
            cur, cur_w = [], 0.0
        else:
            cur.append((t, False))
            lines.append(cur)
            cur, cur_w = [], 0.0
            i += 1
    if cur:
        lines.append(cur)
    return lines


def paragraph(page, x0, y, width, text, f, leading=1.3, fill=(20, 20, 20), justify=True, hyphenate=True, y_max=None, indent=0):
    """Lay out a Latin paragraph as one block. Returns (y after, leftover text or None)."""
    lines = wrap_latin(text.split(), f, width, hyphenate)
    lh = f.size * leading
    page.new_block()
    space = f.getlength(" ")
    copy = []
    for li, line in enumerate(lines):
        if y_max is not None and y + lh * 0.3 > y_max:
            # Rest of the paragraph continues elsewhere.
            rest_tokens = []
            for ln in lines[li:]:
                for (t, j) in ln:
                    rest_tokens.append(t[:-1] if j else t)
            # Rejoin hyphen halves.
            rest = []
            pending = ""
            for ln in lines[li:]:
                for (t, j) in ln:
                    if j:
                        pending = t[:-1]
                    else:
                        rest.append(pending + t)
                        pending = ""
            page.add_copy(" ".join(copy).replace("\u0000 ", ""))
            return y, " ".join(rest)
        page.new_line()
        words_w = sum(f.getlength(t) for t, _ in line)
        gaps = len(line) - 1
        extra = 0.0
        if justify and li < len(lines) - 1 and gaps > 0:
            extra = (width - words_w - gaps * space) / gaps
        x = x0
        for (t, joined) in line:
            page.word(x, y, t, f, fill)
            x += f.getlength(t) + space + extra
            copy.append(t[:-1] + "\u0000" if joined else t)
        y += lh
    page.add_copy(" ".join(copy).replace("\u0000 ", ""))
    return y + lh * 0.4, None


def cjk_paragraph(page, x0, y, width, text, f, leading=1.5, fill=(20, 20, 20)):
    page.new_block()
    lh = f.size * leading
    x = x0
    page.new_line()
    out = []
    for ch in text:
        if ch.isspace():
            continue
        w = f.getlength(ch)
        if x + w > x0 + width:
            x = x0
            y += lh
            page.new_line()
        page.word(x, y, ch, f, fill)
        out.append(ch)
        x += w
    page.add_copy("".join(out), sep="")
    return y + lh * 1.4


def rtl_paragraph(page, x_right, y, width, text, f, leading=1.6, fill=(20, 20, 20)):
    page.new_block()
    lh = f.size * leading
    space = f.getlength(" ", direction="rtl")
    words = text.split()
    x = x_right
    page.new_line()
    for wd in words:
        w = f.getlength(wd, direction="rtl")
        if x - w < x_right - width:
            x = x_right
            y += lh
            page.new_line()
        page.word(x - w, y, wd, f, fill, direction="rtl")
        x -= w + space
    page.add_copy(" ".join(words))
    return y + lh * 1.3


# ---------------- degradations ----------------

def scan_noise(img, rng, sigma=5.0, blur=0.5, tint=(250, 248, 242)):
    a = np.asarray(img).astype(np.float32)
    a = a * (np.array(tint) / 255.0)
    im = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))
    if blur:
        im = im.filter(ImageFilter.GaussianBlur(blur))
    a = np.asarray(im).astype(np.float32)
    a += rng.normal(0, sigma, a.shape[:2])[..., None]
    return Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))


def homography(src, dst):
    A = []
    for (x, y), (u, v) in zip(src, dst):
        A.append([x, y, 1, 0, 0, 0, -u * x, -u * y])
        A.append([0, 0, 0, x, y, 1, -v * x, -v * y])
    b = [c for p in dst for c in p]
    h = np.linalg.solve(np.array(A, float), np.array(b, float))
    return np.append(h, 1).reshape(3, 3)


def apply_h(H, p):
    x, y = p
    d = H[2, 0] * x + H[2, 1] * y + H[2, 2]
    return [(H[0, 0] * x + H[0, 1] * y + H[0, 2]) / d, (H[1, 0] * x + H[1, 1] * y + H[1, 2]) / d]


def transform_words(words, f):
    for w in words:
        w["quad"] = [f(p) for p in w["quad"]]


def curl(page, amp):
    """Bend the page like a book page: shift columns vertically by a sine profile."""
    a = np.asarray(page.img)
    h, w = a.shape[:2]
    disp = amp * np.sin(np.pi * np.arange(w) / w)
    ys = np.clip((np.arange(h)[:, None] + disp[None, :]).round().astype(int), 0, h - 1)
    out = a[ys, np.arange(w)[None, :]]
    out[(np.arange(h)[:, None] + disp[None, :]) >= h] = 255
    page.img = Image.fromarray(out)
    transform_words(page.words, lambda p: [p[0], p[1] - amp * math.sin(math.pi * p[0] / w)])


def scan_hard(page, rng, other):
    """Faded, noisy, speckled scan with bleed-through from the back of the page."""
    a = np.asarray(page.img.convert("L")).astype(np.float32)
    back = np.asarray(other.img.convert("L").transpose(Image.FLIP_LEFT_RIGHT).resize(page.img.size)).astype(np.float32)
    a = 255 - (255 - a) * 0.55
    a = a - (255 - back) * 0.10
    a = a * 0.88 + 12
    im = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8)).filter(ImageFilter.GaussianBlur(0.9))
    a = np.asarray(im).astype(np.float32) + rng.normal(0, 12, a.shape)
    speck = rng.random(a.shape)
    a[speck < 0.002] = 30
    a[speck > 0.998] = 255
    tint = np.stack([a * 1.0, a * 0.97, a * 0.88], -1)
    return Image.fromarray(np.clip(tint, 0, 255).astype(np.uint8))


def phone_photo(page, rng, out_w=2268, out_h=3024, blur=(0.9, 1.5), noise=4.0, persp=0.035):
    img = page.img
    w, h = img.size
    # Page corners in the photo: perspective, slight rotation, margins.
    s = min(out_w / w, out_h / h) * rng.uniform(0.78, 0.86)
    cx, cy = out_w / 2 + rng.uniform(-60, 60), out_h / 2 + rng.uniform(-60, 60)
    pw, ph = w * s, h * s
    j = lambda: rng.uniform(-persp, persp) * pw
    dst = [[cx - pw / 2 + j(), cy - ph / 2 + j()], [cx + pw / 2 + j(), cy - ph / 2 + j()],
           [cx + pw / 2 * rng.uniform(0.95, 1.02) + j(), cy + ph / 2 + j()], [cx - pw / 2 * rng.uniform(0.95, 1.02) + j(), cy + ph / 2 + j()]]
    src = [[0, 0], [w, 0], [w, h], [0, h]]
    H = homography(src, dst)
    Hinv = np.linalg.inv(H)
    coeffs = (Hinv / Hinv[2, 2]).flatten()[:8]
    # Background: dark wood-ish texture.
    bg = rng.normal(0, 1, (out_h // 8, out_w // 8))
    bgi = Image.fromarray(((bg - bg.min()) / (np.ptp(bg) + 1e-6) * 60 + 70).astype(np.uint8)).resize((out_w, out_h), Image.BICUBIC)
    bga = np.stack([np.asarray(bgi) * 1.25, np.asarray(bgi) * 0.95, np.asarray(bgi) * 0.7], -1)
    warped = img.transform((out_w, out_h), Image.PERSPECTIVE, tuple(coeffs), Image.BICUBIC, fillcolor=(0, 0, 0))
    mask = Image.new("L", (w, h), 255).transform((out_w, out_h), Image.PERSPECTIVE, tuple(coeffs), Image.BILINEAR, fillcolor=0)
    m = np.asarray(mask).astype(np.float32)[..., None] / 255.0
    a = np.asarray(warped).astype(np.float32) * m + bga * (1 - m)
    # Lighting: directional falloff + vignette + warm cast + a soft shadow.
    yy, xx = np.mgrid[0:out_h, 0:out_w].astype(np.float32)
    ang = rng.uniform(0, 2 * math.pi)
    g = (np.cos(ang) * (xx / out_w - 0.5) + np.sin(ang) * (yy / out_h - 0.5))
    light = 0.92 - 0.22 * g
    r2 = ((xx / out_w - 0.5) ** 2 + (yy / out_h - 0.5) ** 2)
    light *= 1.0 - 0.35 * r2
    sx = rng.uniform(0.2, 0.8) * out_w
    shadow = 1.0 - 0.18 / (1.0 + np.exp(-(xx - sx) / 60.0))
    light *= shadow
    a = a * light[..., None] * np.array([1.0, 0.96, 0.88])
    im = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8)).filter(ImageFilter.GaussianBlur(rng.uniform(*blur)))
    a = np.asarray(im).astype(np.float32) + rng.normal(0, noise, (out_h, out_w, 1))
    im = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))
    transform_words(page.words, lambda p: apply_h(H, p))
    return im


def rotate_page(page, quarter_turns=0, angle=0.0):
    img = page.img
    w, h = img.size
    if quarter_turns:
        q = quarter_turns % 4
        op = {1: Image.ROTATE_270, 2: Image.ROTATE_180, 3: Image.ROTATE_90}[q]  # clockwise turns
        img = img.transpose(op)
        f = {1: lambda p: [h - p[1], p[0]], 2: lambda p: [w - p[0], h - p[1]], 3: lambda p: [p[1], w - p[0]]}[q]
        transform_words(page.words, f)
        page.img = img
    if angle:
        rad = math.radians(angle)
        im = img.rotate(-angle, resample=Image.BICUBIC, expand=True, fillcolor=(255, 255, 255))
        W, Hh = im.size
        cw, ch = img.size
        def f(p):
            x, y = p[0] - cw / 2, p[1] - ch / 2
            return [x * math.cos(rad) - y * math.sin(rad) + W / 2, x * math.sin(rad) + y * math.cos(rad) + Hh / 2]
        transform_words(page.words, f)
        page.img = im


# ---------------- page builders ----------------

def letter(dpi):
    return int(8.5 * dpi), int(11 * dpi)


def single_column(rng, paras, dpi=300, fname="times", pt=11, title=None):
    W, H = letter(dpi)
    p = Page(W, H)
    px = dpi / 72.0
    m = int(1.0 * dpi)
    y = m + pt * px
    if title:
        y, _ = paragraph(p, m, y + 8 * px, W - 2 * m, title, font("georgia-b", 18 * px), justify=False, hyphenate=False)
        y += 6 * px
    f = font(fname, pt * px)
    while paras:
        para = paras.pop(0)
        if y + f.size * 2 > H - m:
            break
        y, rest = paragraph(p, m, y, W - 2 * m, para, f, y_max=H - m)
        if rest:
            break
    # Page number.
    p.new_block(); p.new_line()
    num = str(rng.randint(2, 300))
    p.word(W / 2 - font(fname, 10 * px).getlength(num) / 2, H - m / 2, num, font(fname, 10 * px))
    p.add_copy(num)
    return p


def multi_column(rng, paras, cols=2, dpi=300, fname="times", pt=10):
    W, H = letter(dpi)
    p = Page(W, H)
    px = dpi / 72.0
    m = int(0.75 * dpi)
    gutter = 0.3 * dpi
    y = m + 20 * px
    title = " ".join(paras.pop(0).split()[:9]).rstrip(",;.") 
    y, _ = paragraph(p, m, y, W - 2 * m, title, font("georgia-b", 20 * px), justify=False, hyphenate=False)
    abstract = paras.pop(0)
    y, _ = paragraph(p, m + 0.5 * dpi, y + 4 * px, W - 2 * m - dpi, abstract, font(fname, (pt - 0.5) * px))
    y += 8 * px
    f = font(fname, pt * px)
    colw = (W - 2 * m - gutter * (cols - 1)) / cols
    top = y
    for c in range(cols):
        x = m + c * (colw + gutter)
        y = top
        while paras:
            para = paras.pop(0)
            y, rest = paragraph(p, x, y, colw, para, f, y_max=H - m)
            if rest:
                paras.insert(0, rest)
                break
    return p


def screenshot(rng, scale=2, dark=False):
    W, H = 1280 * scale, 820 * scale
    bg = (30, 30, 32) if dark else (255, 255, 255)
    fg = (225, 225, 225) if dark else (28, 28, 30)
    side = (44, 44, 48) if dark else (242, 242, 245)
    p = Page(W, H, bg)
    d = p.draw
    s = scale
    d.rectangle([0, 0, W, 38 * s], fill=(58, 58, 60) if dark else (232, 232, 235))
    for i, c in enumerate([(255, 95, 86), (255, 189, 46), (39, 201, 63)]):
        d.ellipse([14 * s + i * 20 * s, 13 * s, 26 * s + i * 20 * s, 25 * s], fill=c)
    tf = font("sf", 13 * s)
    title = rng.choice(["Quarterly Report - Draft", "Project Notes", "Release Checklist", "Meeting Minutes"])
    p.new_block(); p.new_line()
    x = W / 2 - tf.getlength(title) / 2
    for wd in title.split():
        p.word(x, 25 * s, wd, tf, fg)
        x += tf.getlength(wd + " ")
    p.add_copy(title)
    d.rectangle([0, 38 * s, 220 * s, H], fill=side)
    items = rng.sample(["Inbox", "Today", "Upcoming", "Projects", "Archive", "Shared with me", "Recent files", "Settings", "Trash", "Favorites"], 7)
    y = 72 * s
    sf = font("sf", 13 * s)
    for it in items:
        p.new_block(); p.new_line()
        x = 24 * s
        for wd in it.split():
            p.word(x, y, wd, sf, fg)
            x += sf.getlength(wd + " ")
        p.add_copy(it)
        y += 28 * s
    x0 = 260 * s
    hf = font("sf", 24 * s)
    paras = PARAS_EN[:]
    rng.shuffle(paras)
    head = " ".join(paras.pop().split()[:5]).rstrip(",;.")
    y, _ = paragraph(p, x0, 90 * s, W - x0 - 40 * s, head, hf, fill=fg, justify=False, hyphenate=False)
    bf = font("sf", 14 * s)
    y += 6 * s
    for _ in range(3):
        y, rest = paragraph(p, x0, y + 6 * s, W - x0 - 60 * s, paras.pop(), bf, leading=1.45, fill=fg, justify=False, hyphenate=False, y_max=H - 110 * s)
        if rest:
            break
    # Buttons.
    bx = x0
    for label in rng.sample(["Save changes", "Cancel", "Share", "Export PDF", "Delete"], 3):
        lw = sf.getlength(label)
        d.rounded_rectangle([bx, H - 70 * s, bx + lw + 32 * s, H - 40 * s], radius=6 * s, fill=(10, 132, 255))
        p.new_block(); p.new_line()
        x = bx + 16 * s
        for wd in label.split():
            p.word(x, H - 50 * s, wd, sf, (255, 255, 255))
            x += sf.getlength(wd + " ")
        p.add_copy(label)
        bx += lw + 52 * s
    return p


def text_rotated(p, cx, cy, text, f, fill=(20, 20, 20)):
    """Draw text rotated 90 degrees counter-clockwise, centred at cx, cy (axis label)."""
    words = text.split()
    total = f.getlength(text)
    pad = 6
    th = int(f.size * 1.6)
    tmp = Image.new("L", (int(total) + 2 * pad, th), 0)
    tdraw = ImageDraw.Draw(tmp)
    x = pad
    boxes = []
    for wd in words:
        bb = tdraw.textbbox((x, th * 0.75), wd, font=f, anchor="ls")
        m = Image.new("L", tmp.size, 0)
        ImageDraw.Draw(m).text((x, th * 0.75), wd, font=f, fill=255, anchor="ls")
        ib = m.getbbox()
        tdraw.text((x, th * 0.75), wd, font=f, fill=255, anchor="ls")
        boxes.append((wd, ib))
        x += f.getlength(wd + " ")
    rot = tmp.transpose(Image.ROTATE_90)
    ox, oy = int(cx - rot.size[0] / 2), int(cy - rot.size[1] / 2)
    color = Image.new("RGB", rot.size, fill)
    p.img.paste(color, (ox, oy), rot)
    tw = tmp.size[0]
    p.new_block(); p.new_line()
    for wd, (x0, y0, x1, y1) in boxes:
        # (x, y) in tmp -> (y, tw - x) in rotated, text frame corners: bottom-left of glyph run first.
        f2 = lambda x, y: [ox + y, oy + tw - x]
        p.words.append({"text": wd, "quad": [f2(x0, y0), f2(x1, y0), f2(x1, y1), f2(x0, y1)],
                        "order": p.order, "line": p.line, "block": p.block})
        p.order += 1
    p.add_copy(text)


def chart(rng, scale=3):
    W, H = 900 * scale, 600 * scale
    p = Page(W, H)
    d = p.draw
    s = scale
    tf = font("arial-b", 18 * s)
    lf = font("arial", 13 * s)
    title = rng.choice(["Monthly active users by region", "Annual rainfall and temperature", "Benchmark results per engine", "Revenue growth over five years"])
    p.new_block(); p.new_line()
    x = W / 2 - tf.getlength(title) / 2
    for wd in title.split():
        p.word(x, 40 * s, wd, tf)
        x += tf.getlength(wd + " ")
    p.add_copy(title)
    L, T, R, B = 110 * s, 80 * s, W - 200 * s, H - 90 * s
    d.line([L, T, L, B], fill=(0, 0, 0), width=2 * s)
    d.line([L, B, R, B], fill=(0, 0, 0), width=2 * s)
    vmax = rng.choice([50, 100, 200, 1000])
    for i in range(6):
        v = vmax * i // 5
        yy = B - (B - T) * i / 5
        d.line([L - 6 * s, yy, L, yy], fill=(0, 0, 0), width=s)
        d.line([L, yy, R, yy], fill=(225, 225, 225), width=s)
        t = str(v)
        p.new_block(); p.new_line()
        p.word(L - 12 * s - lf.getlength(t), yy + 5 * s, t, lf)
        p.add_copy(t)
    cats = rng.sample(["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"], 6)
    n = len(cats)
    series = [((66, 133, 244), rng.choice(["North", "Europe", "Desktop", "2024"])), ((234, 67, 53), rng.choice(["South", "Asia", "Mobile", "2025"]))]
    bw = (R - L) / n / 3
    for i, c in enumerate(cats):
        cx = L + (R - L) * (i + 0.5) / n
        for k, (col, _) in enumerate(series):
            v = rng.uniform(0.15, 0.95)
            x0 = cx - bw + k * bw
            d.rectangle([x0, B - (B - T) * v, x0 + bw * 0.9, B], fill=col)
        p.new_block(); p.new_line()
        p.word(cx - lf.getlength(c) / 2, B + 22 * s, c, lf)
        p.add_copy(c)
    xl = rng.choice(["Month of year", "Reporting period"])
    p.new_block(); p.new_line()
    x = (L + R) / 2 - lf.getlength(xl) / 2
    for wd in xl.split():
        p.word(x, H - 30 * s, wd, lf)
        x += lf.getlength(wd + " ")
    p.add_copy(xl)
    text_rotated(p, 30 * s, (T + B) / 2, rng.choice(["Users in thousands", "Value in millions"]), lf)
    # Legend.
    lx, ly = R + 30 * s, T + 20 * s
    d.rectangle([lx - 10 * s, ly - 20 * s, W - 20 * s, ly + 60 * s], outline=(120, 120, 120), width=s)
    for k, (col, name) in enumerate(series):
        yy = ly + k * 30 * s
        d.rectangle([lx, yy - 12 * s, lx + 16 * s, yy + 2 * s], fill=col)
        p.new_block(); p.new_line()
        p.word(lx + 26 * s, yy, name, lf)
        p.add_copy(name)
    return p


def diagram(rng, scale=3):
    W, H = 1000 * scale, 520 * scale
    p = Page(W, H)
    d = p.draw
    s = scale
    f = font("helvetica", 15 * s)
    labels = rng.sample(["Load document", "Parse objects", "Render page", "Detect text", "Recognise words", "Build layout", "Cache result", "Show selection"], 6)
    pos = []
    for i, lab in enumerate(labels):
        col, row = i % 3, i // 3
        x0 = 60 * s + col * 320 * s
        y0 = 80 * s + row * 230 * s
        d.rounded_rectangle([x0, y0, x0 + 240 * s, y0 + 90 * s], radius=10 * s, outline=(40, 40, 40), width=2 * s, fill=(235, 242, 255))
        pos.append((x0, y0))
        p.new_block(); p.new_line()
        x = x0 + 120 * s - f.getlength(lab) / 2
        for wd in lab.split():
            p.word(x, y0 + 52 * s, wd, f)
            x += f.getlength(wd + " ")
        p.add_copy(lab)
    for i in range(5):
        (ax, ay), (bx, by) = pos[i], pos[i + 1]
        if i % 3 != 2:
            d.line([ax + 240 * s, ay + 45 * s, bx, by + 45 * s], fill=(40, 40, 40), width=2 * s)
        else:
            d.line([ax + 120 * s, ay + 90 * s, bx + 120 * s, by], fill=(40, 40, 40), width=2 * s)
    cap = "Figure " + str(rng.randint(1, 9)) + ": " + rng.choice(["Pipeline from file to selectable text.", "Stages of the processing pipeline."])
    p.new_block(); p.new_line()
    x = 60 * s
    cf = font("times", 16 * s)
    for wd in cap.split():
        p.word(x, H - 30 * s, wd, cf)
        x += cf.getlength(wd + " ")
    p.add_copy(cap)
    return p


def figure_page(rng, dpi=300):
    """A text page with an embedded chart and caption (mixed figure + labels)."""
    W, H = letter(dpi)
    p = Page(W, H)
    px = dpi / 72.0
    m = int(1.0 * dpi)
    f = font("charter", 11 * px)
    paras = PARAS_SCI[:]
    rng.shuffle(paras)
    y, rest = paragraph(p, m, m + 11 * px, W - 2 * m, paras.pop(), f, y_max=H / 2)
    ch = chart(rng, scale=2)
    cw = W - 2 * m
    chh = int(ch.img.size[1] * cw / ch.img.size[0])
    sc = cw / ch.img.size[0]
    p.img.paste(ch.img.resize((cw, chh), Image.LANCZOS), (m, int(y + 10 * px)))
    off = p.block + 1
    for w in ch.words:
        w = dict(w)
        w["quad"] = [[m + q[0] * sc, y + 10 * px + q[1] * sc] for q in w["quad"]]
        w["order"] = p.order
        w["block"] += off
        w["line"] += p.line + 1
        p.words.append(w)
        p.order += 1
    p.blocks_text += ch.blocks_text
    p.block += len(ch.blocks_text)
    p.line += ch.line + 1
    y = y + 10 * px + chh + 14 * px
    cap = "Figure 2. " + " ".join(paras.pop().split()[:22]) + "."
    y, _ = paragraph(p, m, y, W - 2 * m, cap, font("charter", 9.5 * px), justify=False)
    y, _ = paragraph(p, m, y + 6 * px, W - 2 * m, paras.pop(), f, y_max=H - m)
    return p


def vertical_ja(rng, dpi=200):
    W, H = int(8.27 * dpi), int(11.69 * dpi)
    p = Page(W, H)
    f = font("ja", int(16 * dpi / 72))
    text = "".join(UDHR_JA[3:12])
    m = int(0.8 * dpi)
    step = f.size * 1.0
    colw = f.size * 1.7
    x = W - m - f.size
    y = m
    p.new_block(); p.new_line()
    out = []
    for ch in text:
        if ch.isspace():
            continue
        if y + step > H - m:
            y = m
            x -= colw
            p.new_line()
            if x < m:
                break
        cw = f.getlength(ch)
        p.word(x + (f.size - cw) / 2, y + f.size * 0.88, ch, f)
        out.append(ch)
        y += step
    p.add_copy("".join(out), sep="")
    return p


def nontext_chart(rng):
    W, H = 1600, 1000
    p = Page(W, H)
    d = p.draw
    for i in range(12):
        v = rng.uniform(0.1, 0.9)
        x = 100 + i * 115
        d.rectangle([x, H - 80 - (H - 160) * v, x + 80, H - 80], fill=tuple(int(c) for c in rng.choice([(66, 133, 244), (52, 168, 83), (251, 188, 5)])))
    d.line([90, 60, 90, H - 80, W - 60, H - 80], fill=(0, 0, 0), width=3)
    return p


def noise_texture(rng):
    a = rng.normal(0, 1, (125, 200))
    im = Image.fromarray(((a - a.min()) / np.ptp(a) * 255).astype(np.uint8)).resize((1600, 1000), Image.BICUBIC).convert("RGB")
    p = Page(1600, 1000)
    p.img = im
    return p


# ---------------- main ----------------

def save(case_id, category, page, lang, img=None, ext="png", note="", quality=78):
    img = img or page.img
    d = os.path.join(OUT, "images")
    os.makedirs(d, exist_ok=True)
    name = f"{case_id}.{ext}"
    if ext == "jpg":
        img.save(os.path.join(d, name), quality=quality)
    else:
        img.save(os.path.join(d, name))
    gt = {"id": case_id, "category": category, "image": "images/" + name, "width": img.size[0], "height": img.size[1],
          "lang": lang, "note": note, "words": page.words, "copy_text": page.copy_text()}
    with open(os.path.join(OUT, f"{case_id}.json"), "w", encoding="utf-8") as fh:
        json.dump(gt, fh, ensure_ascii=False)
    MANIFEST.append({"id": case_id, "category": category, "lang": lang})
    print(case_id, img.size, len(page.words), "words")


MANIFEST = []
PARAS_EN = []
PARAS_SCI = []
UDHR_JA = []


def main():
    global PARAS_EN, PARAS_SCI, UDHR_JA
    rng = random.Random(1234)
    nrng = np.random.default_rng(1234)
    PARAS_EN = gutenberg("pg1342.txt") + gutenberg("pg2701.txt")
    PARAS_SCI = gutenberg("pg1228.txt")
    rng.shuffle(PARAS_EN)
    rng.shuffle(PARAS_SCI)
    UDHR_JA = udhr("jpn")
    zh = udhr("cmn_hans")
    # The Arabic font has no Latin digits; use Arabic-Indic ones.
    ar = [l.translate(str.maketrans("0123456789", "٠١٢٣٤٥٦٧٨٩")) for l in udhr("arb")]
    os.makedirs(OUT, exist_ok=True)
    en = PARAS_EN[:]
    sci = PARAS_SCI[:]

    # Clean scans, 300 dpi.
    for i, (fn, pt) in enumerate([("times", 11), ("georgia", 10.5), ("palatino", 11), ("helvetica", 10)]):
        src = en if i % 2 == 0 else sci
        p = single_column(rng, src, 300, fn, pt, title=" ".join(src[0].split()[:6]).rstrip(",;.") if i == 0 else None)
        save(f"clean-{i+1}", "clean", p, "en", scan_noise(p.img, nrng, sigma=4, blur=0.45))

    # Phone photos of pages.
    for i, (fn, pt) in enumerate([("times", 11), ("charter", 11), ("baskerville", 12)]):
        p = single_column(rng, en if i != 1 else sci, 300, fn, pt)
        save(f"phone-{i+1}", "phone", p, "en", phone_photo(p, nrng), ext="jpg")

    # Hard phone photos: 12 MP, curled page, strong defocus and perspective, heavy JPEG.
    for i, (fn, pt) in enumerate([("times", 10), ("georgia", 10), ("helvetica", 9)]):
        p = single_column(rng, en if i != 1 else sci, 300, fn, pt)
        curl(p, rng.uniform(25, 45))
        im = phone_photo(p, nrng, 3024, 4032, blur=(2.4, 3.0), noise=7.0, persp=0.06)
        save(f"phone-hard-{i+1}", "phone-hard", p, "en", im, ext="jpg", quality=55)

    # Hard scans: 200 dpi, faded, noisy, speckled, bleed-through, 1.2 degree skew.
    for i, (fn, pt) in enumerate([("times", 10), ("palatino", 10), ("arial", 9)]):
        p = single_column(rng, en if i != 1 else sci, 200, fn, pt)
        other = single_column(rng, en[:], 200, fn, pt)
        rotate_page(p, 0, 1.2)
        other.img = other.img.rotate(-1.2, expand=True, fillcolor=(255, 255, 255))
        save(f"scan-hard-{i+1}", "scan-hard", p, "en", scan_hard(p, nrng, other))

    # Low-resolution 150 dpi scans (one with small 9 pt text).
    for i, (fn, pt) in enumerate([("times", 11), ("arial", 9), ("georgia", 10)]):
        p = single_column(rng, sci if i == 1 else en, 150, fn, pt)
        save(f"lowres-{i+1}", "lowres", p, "en", scan_noise(p.img, nrng, sigma=6, blur=0.6))
    # And 100 dpi, the worst a reader should still handle.
    for i, (fn, pt) in enumerate([("times", 10), ("verdana", 9)]):
        p = single_column(rng, en, 100, fn, pt)
        save(f"lowres100-{i+1}", "lowres-100dpi", p, "en", scan_noise(p.img, nrng, sigma=5, blur=0.5))

    # Screenshots.
    for i, (sc, dark) in enumerate([(1, False), (2, False), (2, True)]):
        p = screenshot(rng, sc, dark)
        save(f"screenshot-{i+1}", "screenshot", p, "en", note=f"@{sc}x{' dark' if dark else ''}")

    # Figures with labels.
    save("figure-1", "figure", chart(rng), "en")
    save("figure-2", "figure", diagram(rng), "en")
    p = figure_page(rng)
    save("figure-3", "figure", p, "en", scan_noise(p.img, nrng, sigma=3, blur=0.4))

    # Multi-column.
    for i, (cols, fn) in enumerate([(2, "times"), (2, "charter"), (3, "helvetica")]):
        p = multi_column(rng, sci if i == 1 else en, cols, 300, fn, 10 if cols == 2 else 8.5)
        save(f"multicol-{i+1}", "multicol", p, "en", scan_noise(p.img, nrng, sigma=3, blur=0.4))

    # Rotated pages.
    for i, (q, ang) in enumerate([(1, 0), (2, 0), (3, 0), (0, 4.0)]):
        p = single_column(rng, en, 300, "times", 11)
        rotate_page(p, q, ang)
        save(f"rotated-{i+1}", "rotated", p, "en", scan_noise(p.img, nrng, sigma=3, blur=0.4), note=f"{q*90+ang} deg")

    # Non-Latin.
    W, H = letter(300)
    p = Page(W, H)
    y = 300 + 40
    f = font("zh", 12 * 300 / 72)
    for para in zh[1:30]:
        if y > H - 400:
            break
        y = cjk_paragraph(p, 300, y, W - 600, para, f)
    save("cjk-zh", "cjk", p, "zh-Hans", scan_noise(p.img, nrng, sigma=3, blur=0.4))
    p = Page(W, H)
    y = 340
    f = font("ja-sans", 12 * 300 / 72)
    for para in UDHR_JA[1:30]:
        if y > H - 400:
            break
        y = cjk_paragraph(p, 300, y, W - 600, para, f)
    save("cjk-ja", "cjk", p, "ja", scan_noise(p.img, nrng, sigma=3, blur=0.4))
    save("cjk-ja-vertical", "cjk-vertical", vertical_ja(rng), "ja")
    p = Page(W, H)
    y = 360
    f = font("ar", 13 * 300 / 72)
    for para in ar[2:30]:
        if y > H - 400:
            break
        y = rtl_paragraph(p, W - 300, y, W - 600, para, f)
    save("arabic-1", "arabic", p, "ar", scan_noise(p.img, nrng, sigma=3, blur=0.4))

    # Non-text images: expect no words.
    photos = sorted(os.listdir(os.path.join(SRC, "photos")))
    for i, ph in enumerate(photos):
        im = Image.open(os.path.join(SRC, "photos", ph)).convert("RGB")
        p = Page(*im.size)
        p.img = im
        save(f"nontext-photo-{i+1}", "nontext", p, "en", note=ph)
    save("nontext-chart", "nontext", nontext_chart(rng), "en")
    save("nontext-noise", "nontext", noise_texture(nrng), "en")

    with open(os.path.join(OUT, "manifest.json"), "w") as fh:
        json.dump(MANIFEST, fh, indent=1)


if __name__ == "__main__":
    main()
