#!/usr/bin/python3 -I
"""The fidelity sweep (docs/fidelity.md): every file of a corpus through PDFium and reader-core's
vendored hayro, each file and engine in its own process, classified and ranked.

  scripts/fidelity.py theirs               PDFium's renders, once (they don't change)
  scripts/fidelity.py ours RUN             reader-core's, compared with PDFium's
  scripts/fidelity.py report RUN [BASE]    classes, worst files; against BASE: what changed,
                                           pages no longer byte-identical, timings

FIDELITY (default ~/workspace/fidelity) holds manifest.tsv, files/ and runs/; the engine is
target/release/examples/fidelity (cargo build --release -p reader-core --example fidelity) and
PDFium READER_PDFIUM_LIB. PAGES (default 2) first pages at 1x and 2x; TIMEOUT (60 s) per file and
engine; JOBS (16) at once; memory capped at 8 GB a process.
"""
import concurrent.futures as cf, json, os, resource, signal, subprocess, sys, time
from collections import Counter, defaultdict

F = os.path.expanduser(os.environ.get("FIDELITY", "~/workspace/fidelity"))
EXE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "target/release/examples/fidelity")
PAGES = os.environ.get("PAGES", "2")
TIMEOUT = float(os.environ.get("TIMEOUT", "60"))
JOBS = int(os.environ.get("JOBS", "16"))
# A page counts as a visual mismatch when more than this share of its pixels differ beyond the
# anti-aliasing tolerance (fidelity.rs: a channel outside the other's 3x3 range widened by 64).
MISMATCH = float(os.environ.get("MISMATCH", "0.005"))


def files():
    rows = [l.rstrip("\n").split("\t") for l in open(f"{F}/manifest.tsv")][1:]
    return [(r[0], f"{F}/{r[1]}", r[2]) for r in rows]


def cap():
    resource.setrlimit(resource.RLIMIT_AS, (8 << 30, 8 << 30))


def run_one(args, out):
    os.makedirs(os.path.dirname(out), exist_ok=True)
    t = time.time()
    p = subprocess.Popen(args, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, preexec_fn=cap, start_new_session=True)
    try:
        so, _ = p.communicate(timeout=TIMEOUT)
        status = p.returncode
    except subprocess.TimeoutExpired:
        os.killpg(p.pid, signal.SIGKILL)
        so, _ = p.communicate()
        status = "timeout"
    rec = {"status": status, "wall": round(time.time() - t, 3), "events": [json.loads(l) for l in so.decode(errors="replace").splitlines() if l.startswith("{")]}
    json.dump(rec, open(out, "w"))
    return rec


def sweep(engine, run):
    jobs = []
    for fid, path, _ in files():
        d = f"{F}/runs/{run}/{fid}"
        if os.path.exists(f"{d}/result.json"):
            continue
        args = [EXE, engine, path, d, PAGES]
        if engine == "ours":
            args += ["--against", f"{F}/runs/pdfium/{fid}"]
            # Another build of the engine with the same output (an upstream checkout's probe).
            if os.environ.get("PROBE"):
                args = [os.environ["PROBE"], path, d, PAGES, "--against", f"{F}/runs/pdfium/{fid}"]
        jobs.append((args, f"{d}/result.json"))
    print(f"{run}: {len(jobs)} files to run", flush=True)
    with cf.ThreadPoolExecutor(JOBS) as ex:
        for i, _ in enumerate(ex.map(lambda j: run_one(*j), jobs)):
            if i % 200 == 0:
                print(f"  {i}/{len(jobs)}", flush=True)


def load(run, fid):
    try:
        return json.load(open(f"{F}/runs/{run}/{fid}/result.json"))
    except (OSError, ValueError):
        return None


def classify(o, t):
    """(class, detail) for reader-core's result o against PDFium's t."""
    if t is None or t["status"] == "timeout" or (t["status"] != 0 and not any(e["ev"] == "done" for e in t["events"])):
        return "pdfium-failed", f"status {t and t['status']}"
    if o is None:
        return "missing", ""
    ev = o["events"]
    tev = t["events"]
    topen = next((e for e in tev if e["ev"] == "open"), {})
    oopen = next((e for e in ev if e["ev"] == "open"), {})
    panics = [e for e in ev if "panic" in e]
    if o["status"] == "timeout":
        return "hang", f"after {len(ev)} events"
    if panics:
        return "panic", panics[0]["panic"]
    # PDFium opens a document it can draw no page of (a broken or missing page tree): nothing to
    # compare whatever we do.
    tshown = any(e["ev"] == "page" and e.get("ok") for e in tev)
    # A file that doesn't open ends there, without "done".
    if o["status"] == 0 and oopen and not oopen.get("ok"):
        return ("both-refuse" if not topen.get("ok") or not tshown else "error"), oopen.get("error", "")
    if o["status"] != 0 or not any(e["ev"] == "done" for e in ev):
        return "crash", f"status {o['status']}"
    if not topen.get("ok"):
        return ("both-refuse" if not oopen.get("ok") else "pdfium-refuses"), topen.get("error", "")
    if not oopen.get("ok"):
        return "error", oopen.get("error", "")
    errs = [e for e in ev if e["ev"] == "page" and not e.get("ok")]
    tok = {(e["page"], e["scale"]) for e in tev if e["ev"] == "page" and e.get("ok")}
    if any((e["page"], e["scale"]) in tok for e in errs):
        return "error", errs[0].get("error", "")
    if oopen.get("pages") != topen.get("pages"):
        return "page-count", f"{oopen.get('pages')} vs {topen.get('pages')}"
    pages = [e for e in ev if e["ev"] == "page" and e.get("ok") and "theirs" in e]
    sizes = [e for e in pages if abs(e["w"] - e["theirs"][0]) > 1 or abs(e["h"] - e["theirs"][1]) > 1]
    if sizes:
        e = sizes[0]
        return "page-size", f"p{e['page'] + 1} {e['w']}x{e['h']} vs {e['theirs'][0]}x{e['theirs'][1]}"
    bad = [e for e in pages if e["diff64"] > MISMATCH]
    if bad:
        e = max(bad, key=lambda e: e["diff64"])
        return "visual", f"p{e['page'] + 1}@{e['scale']} {e['diff64'] * 100:.1f}% (>{MISMATCH * 100:.1f}%)"
    return "match", ""


def ms(r):
    return sum(e.get("ms", 0) for e in r["events"]) if r else 0


def report(run, base=None):
    classes, by = Counter(), defaultdict(list)
    rows = []
    for fid, path, src in files():
        o, t = load(run, fid), load("pdfium", fid)
        c, d = classify(o, t)
        classes[c] += 1
        by[c].append((fid, d, o))
        rows.append((fid, src, c, d, o, t))
    print(f"# {run}: {sum(classes.values())} files\n")
    for c, n in classes.most_common():
        print(f"{c:15} {n}")
    for c in ["crash", "panic", "hang", "error", "page-count", "page-size"]:
        if by[c]:
            print(f"\n## {c} ({len(by[c])})")
            for fid, d, _ in sorted(by[c])[:400]:
                print(f"  {fid}  {d}")
    vis = sorted(by["visual"], key=lambda x: -max((e.get("diff64", 0) for e in x[2]["events"] if e["ev"] == "page"), default=0))
    print(f"\n## visual ({len(vis)}), worst first")
    for fid, d, _ in vis:
        print(f"  {fid}  {d}")
    our_t = sum(ms(r[4]) for r in rows if r[2] in ("match", "visual"))
    their_t = sum(ms(r[5]) for r in rows if r[2] in ("match", "visual"))
    print(f"\ntime on files both render: ours {our_t / 1000:.1f} s, PDFium {their_t / 1000:.1f} s")
    if base:
        changed, slower, faster, moved = [], [], [], Counter()
        for fid, src, c, d, o, t in rows:
            b = load(base, fid)
            bc, _ = classify(b, t)
            if bc != c:
                moved[(bc, c)] += 1
                changed.append((fid, bc, c))
            hb = {(e["page"], e["scale"]): e.get("hash") for e in (b or {}).get("events", []) if e["ev"] == "page"}
            for e in (o or {}).get("events", []):
                if e["ev"] == "page" and hb.get((e["page"], e["scale"])) not in (None, e.get("hash")):
                    print(f"  pixels changed: {fid} p{e['page'] + 1}@{e['scale']} (diff64 now {e.get('diff64', 0) * 100:.2f}%)")
            if b and o and c in ("match", "visual") and ms(b) > 50:
                k = ms(o) / max(ms(b), 1e-3)
                (slower if k > 1.25 else faster if k < 0.8 else []).append((fid, ms(b), ms(o)))
        print(f"\n## against {base}")
        for (x, y), n in moved.most_common():
            print(f"  {x} -> {y}: {n}")
        for fid, x, y in changed[:200]:
            print(f"    {fid}: {x} -> {y}")
        tb = sum(ms(load(base, r[0])) for r in rows if r[2] in ("match", "visual"))
        print(f"  time: {tb / 1000:.1f} s -> {our_t / 1000:.1f} s; over 25% slower: {len(slower)} files, faster: {len(faster)}")
        for fid, a, b2 in sorted(slower, key=lambda x: x[1] - x[2])[:20]:
            print(f"    slower {fid}: {a:.0f} -> {b2:.0f} ms")


if __name__ == "__main__":
    cmd = sys.argv[1] if len(sys.argv) > 1 else ""
    if cmd == "theirs":
        sweep("theirs", "pdfium")
    elif cmd == "ours":
        sweep("ours", sys.argv[2])
    elif cmd == "report":
        report(sys.argv[2], sys.argv[3] if len(sys.argv) > 3 else None)
    else:
        print(__doc__)
