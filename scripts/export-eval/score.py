"""Score PDF-to-Markdown/text outputs against ground truth: cheap and deterministic.

usage: python -I score.py OUT GT CORPUS [OTHERS]
  OUT/derringer/<doc>.md (and .json reports), OUT/derringer-txt/<doc>.txt, OUT/timings.tsv;
  OTHERS/<tool>/<doc>.md|txt for other tools. Prints Markdown tables, ours against the targets.

Metrics (docs/export.md, "Evaluation"):
  anchors   share of ground-truth paragraphs whose middle six words appear, in order of the
            output's words (reading order; a split word or interleaved columns break them)
  editsim   1 - normalised Levenshtein distance between word sequences (math, tables and
            captions are not in the reference, so it compares tools, it isn't a ceiling)
  h_f1      heading F1 (fuzzy title match, numbering stripped)
  leaks     words left broken at a line's end ("atten- tion")
  joins     compounds joined wrongly ("multiquery", "sequencealigned", "Englishto")
  footer    pdf32000's copyright footer kept (of 20 pages)
  tables    GFM tables; cells: exact cells of the hand-labelled tables
  code      progit's code blocks fenced; lines: their lines found whole inside fences
  cjk_sp    spaces between two CJK characters
  textsim   character similarity to bench/gen's ground truth (whitespace ignored for CJK)
"""
import difflib, glob, json, os, re, sys

OUT, GT, CORPUS = sys.argv[1:4]
OTHERS = sys.argv[4] if len(sys.argv) > 4 and sys.argv[4] else None
HERE = os.path.dirname(os.path.abspath(__file__))

def words(s):
    return re.findall(r"[a-z0-9]+", s.lower())

def lev_sim(a, b):
    """1 - normalised Levenshtein over sequences (two rows, O(len a * len b))."""
    if not a and not b:
        return 1.0
    try:
        from rapidfuzz.distance import Levenshtein
        return 1 - Levenshtein.normalized_distance(a, b)
    except ImportError:
        pass
    ids = {}
    a = [ids.setdefault(x, len(ids)) for x in a]
    b = [ids.setdefault(x, len(ids)) for x in b]
    prev = list(range(len(b) + 1))
    for i, x in enumerate(a, 1):
        cur = [i] + [0] * len(b)
        for j, y in enumerate(b, 1):
            cur[j] = min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (x != y))
        prev = cur
    return 1 - prev[-1] / max(len(a), len(b))

def ratio(a, b):
    return difflib.SequenceMatcher(None, a, b, autojunk=False).ratio()

# ---------- ground truth ----------
def expand(path, base):
    s = open(path, errors="ignore").read()
    s = re.sub(r"(?<!\\)%.*", "", s)
    def inc(m):
        name = m.group(1).strip()
        p = os.path.join(base, name if name.endswith(".tex") else name + ".tex")
        return expand(p, base) if os.path.exists(p) else ""
    return re.sub(r"\\input\{([^}]*)\}", inc, s)

def latex_gt(main):
    if not os.path.exists(main):
        return None
    s = expand(main, os.path.dirname(main))
    m = re.search(r"\\begin\{document\}(.*?)\\end\{document\}", s, re.S)
    s = m.group(1) if m else s
    s = re.split(r"\\bibliography\{|\\begin\{thebibliography\}", s)[0]
    heads = [re.sub(r"\\[a-zA-Z]+\s*", "", h).strip() for h in re.findall(r"\\(?:sub)*section\*?\{((?:[^{}]|\{[^{}]*\})*)\}", s)]
    for env in ["table", r"table\*", "figure", r"figure\*", "equation", r"equation\*", "align", r"align\*", "tabular", "tabularx"]:
        s = re.sub(r"\\begin\{%s\}.*?\\end\{%s\}" % (env, env), "\n\n", s, flags=re.S)
    s = re.sub(r"\$\$.*?\$\$|\\\[.*?\\\]", " ", s, flags=re.S)
    s = re.sub(r"\$[^$]*\$", " ", s)
    s = re.sub(r"\\(?:cite[tp]?|citep|citet|ref|eqref|label|url|footnote)\{[^}]*\}", " ", s)
    s = re.sub(r"\\(?:sub)*section\*?\{((?:[^{}]|\{[^{}]*\})*)\}", r"\n\n\1\n\n", s)
    s = re.sub(r"\\[a-zA-Z]+\*?(\[[^\]]*\])?", " ", s)
    s = s.replace("{", " ").replace("}", " ").replace("~", " ")
    return {"paras": [p for p in re.split(r"\n\s*\n", s) if len(words(p)) >= 12], "heads": heads}

def asciidoc_gt(files):
    if not all(os.path.exists(f) for f in files):
        return None
    paras, heads, code = [], [], []
    for f in files:
        s = open(f, errors="ignore").read()
        heads += [h.strip() for h in re.findall(r"^={2,4} (.+)$", s, re.M)]
        code += [b for b in re.findall(r"^----$\n(.*?)\n^----$", s, re.S | re.M)]
        s = re.sub(r"^----$.*?^----$", "\n\n", s, flags=re.S | re.M)
        s = re.sub(r"^(\[.*\]|image::.*|\..*|=+ .*|include::.*|ifdef.*|endif.*)$", "\n", s, flags=re.M)
        s = re.sub(r"<<[^>]*>>|\(\(\([^)]*\)\)\)|[*_\x60+]", " ", s)
        paras += [p for p in re.split(r"\n\s*\n", s) if len(words(p)) >= 12]
    return {"paras": paras, "heads": heads, "code": code}

def outline_gt(path, lo, hi):
    if not os.path.exists(path):
        return None
    out = []
    def walk(items):
        for it in items:
            if it.get("page") is not None and lo <= it["page"] <= hi:
                out.append(it["title"])
            walk(it.get("children", []))
    walk(json.load(open(path))["entries"])
    return {"paras": [], "heads": out}

GTS = {
    "attention": latex_gt(f"{GT}/attention_src/ms.tex"),
    "paper_gqa_2col": latex_gt(f"{GT}/gqa_src/main.tex"),
    "progit_p30-49": asciidoc_gt([f"{GT}/progit2/book/{p}" for p in ["01-introduction/sections/help.asc", "02-git-basics/sections/getting-a-repository.asc", "02-git-basics/sections/recording-changes.asc", "02-git-basics/sections/viewing-history.asc"]]),
    "pdf32000_p20-39": outline_gt(f"{GT}/pdf32000_outline.json", 20, 39),
}
GEN = {}
gp = f"{CORPUS}/bench/gen/ground_truth.json"
if os.path.exists(gp):
    for k, v in json.load(open(gp)).items():
        GEN[k[:-4]] = v
LABELLED = json.load(open(f"{HERE}/pdf32000-tables.json"))
LABELLED.pop("_comment", None)

# ---------- metrics ----------
def anchors(paras, n=6):
    out = []
    for p in paras:
        w = words(p)
        k = max(0, len(w) // 2 - n // 2)
        out.append(" ".join(w[k:k + n]))
    return out

def order_score(text, anchs):
    stream = " " + " ".join(words(text)) + " "
    found = [i for i in (stream.find(" " + a + " ") for a in anchs) if i >= 0]
    return len(found) / max(1, len(anchs))

def norm_head(h):
    h = re.sub(r"^[#\s]+", "", h)
    h = re.sub(r"\*\*|__|\x60|\\", "", h)
    h = re.sub(r"^(\d+(\.\d+)*\.?|[A-Z](\.\d+)+\.?|Annex [A-Z]\s*)\s*", "", h.strip())
    return " ".join(words(h))

def heading_f1(out_heads, gt_heads):
    o = [norm_head(h) for h in out_heads if norm_head(h)]
    g = [norm_head(h) for h in gt_heads if norm_head(h)]
    used, tp = set(), 0
    for gh in g:
        best = max(((ratio(gh, oh), i) for i, oh in enumerate(o) if i not in used), default=(0, -1))
        if best[0] >= 0.85:
            used.add(best[1])
            tp += 1
    p = tp / len(o) if o else 0.0
    r = tp / len(g) if g else 0.0
    return 2 * p * r / (p + r) if p + r else 0.0

def leaks(text, vocab):
    return sum(1 for a, b in re.findall(r"([A-Za-z]{2,})-\s+([a-z]{2,})", text) if (a + b).lower() in vocab and (a + "-" + b).lower() not in vocab)

def wrong_joins(text):
    return len(re.findall(r"multiquery|sequencealigned|Englishto", text))

def md_heads(text):
    """ATX headings outside code fences."""
    out, fence = [], False
    for l in text.splitlines():
        if re.match(r"^\x60{3,}", l):
            fence = not fence
        elif not fence and re.match(r"^#{1,6} ", l):
            out.append(l)
    return out

def md_tables(text):
    """GFM tables as lists of rows of cells."""
    tables, cur = [], None
    for l in text.splitlines():
        if l.startswith("|"):
            if re.match(r"^\|?\s*:?-{3,}:?\s*(\|\s*:?-{3,}:?\s*)*\|?\s*$", l):
                continue
            cells = [c.strip() for c in re.split(r"(?<!\\)\|", l.strip().strip("|"))]
            cells = [re.sub(r"\\(.)", r"\1", c).replace("<br>", " ") for c in cells]
            if cur is None:
                cur = []
                tables.append(cur)
            cur.append(cells)
        else:
            cur = None
    return tables

def cell_score(tables, labelled):
    """Share of the labelled cells found exactly (whitespace folded) in the best-matching table."""
    fold = lambda s: " ".join(s.split()).lower().replace("**", "")
    total = hit = 0
    for name, rows in labelled.items():
        want = [[fold(c) for c in r] for r in rows]
        best = 0
        for t in tables:
            got = [[fold(c) for c in r] for r in t]
            n = sum(1 for i, r in enumerate(want) for j, c in enumerate(r) if i < len(got) and j < len(got[i]) and got[i][j] == c)
            best = max(best, n)
        total += sum(len(r) for r in want)
        hit += best
    return hit / total if total else float("nan")

def code_score(text, blocks):
    fences = re.findall(r"^\x60{3,}[^\n]*\n(.*?)\n\x60{3,}$", text, re.S | re.M)
    fenced_lines = set(l.strip() for f in fences for l in f.splitlines())
    # Only the source's blocks in the pages exported: those whose first line is in the output.
    flat = " ".join(text.split())
    def present(b):
        first = next((l.strip() for l in b.splitlines() if len(l.strip()) >= 3), "")
        return first and " ".join(first.split()) in flat
    want = [l.strip() for b in blocks if present(b) for l in b.splitlines() if len(l.strip()) >= 3]
    kept = sum(1 for l in want if l in fenced_lines)
    return len(fences), kept / max(1, len(want))

def cjk_spaces(text):
    return len(re.findall(r"[\u3400-\u9fff\u3000-\u303f\uff00-\uffef] (?=[\u3400-\u9fff\u3000-\u303f\uff00-\uffef])", text))

def textsim(text, ref, cjk):
    clean = lambda s: re.sub(r"\s+", "" if cjk else " ", re.sub(r"<!--.*?-->|[#*_\x60\\]", "", s)).strip()
    return ratio(clean(text), clean(ref))

# ---------- run ----------
def score(tool, doc, path):
    text = open(path, errors="ignore").read()
    is_md = path.endswith(".md")
    r = {}
    gt = GTS.get(doc)
    if gt and gt["paras"]:
        vocab = set(w for p in gt["paras"] for w in re.findall(r"[a-z\-]+", p.lower()))
        r["anchors"] = order_score(text, anchors(gt["paras"]))
        r["editsim"] = lev_sim([w for p in gt["paras"] for w in words(p)], words(text))
        r["leaks"] = leaks(text, vocab)
    if gt and is_md:
        r["h_f1"] = heading_f1(md_heads(text), gt["heads"])
    if doc in ("attention", "paper_gqa_2col"):
        r["joins"] = wrong_joins(text)
    if doc == "pdf32000_p20-39":
        r["footer"] = text.count("Adobe Systems Incorporated 2008")
        if is_md:
            t = md_tables(text)
            r["tables"] = len(t)
            r["cells"] = cell_score(t, LABELLED)
    if doc == "progit_p30-49" and gt and is_md:
        r["code"], r["lines"] = code_score(text, gt["code"])
    if doc in ("udhr_chn", "text_udhr_cmn_hans", "text_udhr_jpn"):
        r["cjk_sp"] = cjk_spaces(text)
    if doc in GEN:
        r["textsim"] = textsim(text, GEN[doc], doc.endswith(("cmn_hans", "jpn")))
    return r

rows = []
def collect(tool, d):
    for p in sorted(glob.glob(f"{d}/*.md") + glob.glob(f"{d}/*.txt")):
        doc = os.path.basename(p).rsplit(".", 1)[0]
        rows.append((tool, doc, score(tool, doc, p)))
collect("derringer", f"{OUT}/derringer")
collect("derringer-txt", f"{OUT}/derringer-txt")
if OTHERS:
    for d in sorted(glob.glob(f"{OTHERS}/*")):
        if os.path.isdir(d) and not os.path.basename(d).startswith("derringer"):
            collect(os.path.basename(d), d)

cols = ["anchors", "editsim", "h_f1", "leaks", "joins", "footer", "tables", "cells", "code", "lines", "cjk_sp", "textsim"]
fmt = lambda v: "" if v is None else (f"{v:.3f}" if isinstance(v, float) else str(v))
for doc in sorted(set(d for _, d, _ in rows)):
    present = [c for c in cols if any(c in r for t, d, r in rows if d == doc)]
    if not present:
        continue
    print(f"\n### {doc}\n")
    print("| tool | " + " | ".join(present) + " |")
    print("|---|" + "---|" * len(present))
    for t, d, r in rows:
        if d == doc:
            print(f"| {t} | " + " | ".join(fmt(r.get(c)) for c in present) + " |")

# Speed: ms per page, whole process.
times = {}
if os.path.exists(f"{OUT}/timings.tsv"):
    for l in open(f"{OUT}/timings.tsv"):
        p = l.rstrip("\n").split("\t")
        if len(p) == 4:
            times.setdefault(p[0], {})[p[1]] = float(p[3])
pages = {}
for j in glob.glob(f"{OUT}/derringer/*.json"):
    try:
        pages[os.path.basename(j)[:-5]] = len(json.load(open(j))["pages"])
    except Exception:
        pass
if times:
    print("\n### Speed (ms per page, whole process)\n")
    docs = sorted(pages)
    print("| tool | " + " | ".join(docs) + " | all |")
    print("|---|" + "---|" * (len(docs) + 1))
    for tool, t in times.items():
        tot_t = sum(t.get(d, 0) for d in docs if d in t)
        tot_p = sum(pages[d] for d in docs if d in t)
        print(f"| {tool} | " + " | ".join(f"{1000 * t[d] / pages[d]:.1f}" if d in t else "" for d in docs) + f" | {1000 * tot_t / max(1, tot_p):.1f} |")

# Ours against the targets.
ours = {d: r for t, d, r in rows if t == "derringer"}
txt = {d: r for t, d, r in rows if t == "derringer-txt"}
checks = [
    ("anchors found, GQA (2 columns)", ours.get("paper_gqa_2col", {}).get("anchors"), ">=", 0.82),
    ("anchors found, attention", ours.get("attention", {}).get("anchors"), ">=", 0.82),
    ("heading F1, attention", ours.get("attention", {}).get("h_f1"), ">=", 0.90),
    ("heading F1, GQA", ours.get("paper_gqa_2col", {}).get("h_f1"), ">=", 0.90),
    ("heading F1, progit 30-49", ours.get("progit_p30-49", {}).get("h_f1"), ">=", 0.90),
    ("heading F1, pdf32000 20-39", ours.get("pdf32000_p20-39", {}).get("h_f1"), ">=", 0.90),
    ("broken words, GQA + attention (md)", sum(ours.get(d, {}).get("leaks", 0) for d in ("paper_gqa_2col", "attention")), "<=", 0),
    ("broken words, GQA + attention (txt)", sum(txt.get(d, {}).get("leaks", 0) for d in ("paper_gqa_2col", "attention")), "<=", 0),
    ("wrong joins (multi-query, sequence-aligned)", sum(ours.get(d, {}).get("joins", 0) for d in ("paper_gqa_2col", "attention")), "<=", 0),
    ("copyright footer kept, pdf32000", ours.get("pdf32000_p20-39", {}).get("footer"), "<=", 0),
    ("tables found, pdf32000 (15 captioned)", ours.get("pdf32000_p20-39", {}).get("tables"), ">=", 15),
    ("labelled cells exact, pdf32000", ours.get("pdf32000_p20-39", {}).get("cells"), ">=", 0.95),
    ("code blocks fenced, progit (50)", ours.get("progit_p30-49", {}).get("code"), ">=", 45),
    ("code lines kept in fences, progit", ours.get("progit_p30-49", {}).get("lines"), ">=", 0.90),
    ("CJK spurious spaces, udhr_chn", ours.get("udhr_chn", {}).get("cjk_sp"), "<=", 0),
]
# Speed on whole documents (scripts/export-eval.sh's speed.tsv: file, pages, seconds).
ms = None
if os.path.exists(f"{OUT}/speed.tsv"):
    print("\n### Speed on whole documents (Markdown, whole process, best of three)\n")
    print("| file | pages | s | ms per page |")
    print("|---|---|---|---|")
    tp = tt = 0
    for l in open(f"{OUT}/speed.tsv"):
        f, n, s = l.split()
        tp += int(n)
        tt += float(s)
        print(f"| {f} | {n} | {float(s):.2f} | {1000 * float(s) / int(n):.2f} |")
    ms = 1000 * tt / max(1, tp)
checks.append(("ms per page, whole documents", ms, "<=", 2.0))
print("\n### Targets (derringer)\n")
print("| metric | ours | target | |")
print("|---|---|---|---|")
for name, v, op, target in checks:
    ok = v is not None and (v >= target if op == ">=" else v <= target)
    print(f"| {name} | {fmt(v)} | {op} {target} | {'yes' if ok else 'NO'} |")
