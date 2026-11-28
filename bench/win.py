#!/usr/bin/env python3
"""Windows benchmarks: our app, with the GPU on and off, against SumatraPDF, Edge's PDF viewer and
Acrobat Reader on the same files, as bench/run.py's suites do on macOS. Run
from WSL on the Windows checkout; every reader is started and watched from outside by
bench/tools/watch.ps1 (its first visible window, and its process tree's private working set,
commit and CPU every 100 ms). Our app is driven only through --window-script; the others only
open their file. Standard library only.

  bench/win.py                                  every suite, every document, 3 repetitions
  bench/win.py --suite launch --docs paper,arm --readers ours_gpu,sumatra --reps 5

Needs: cargo build --profile perf -p reader-desktop, copied with the Windows SDK's
dxcompiler.dll into --app-dir (a release's layout); the documents (scripts/fetch-corpus.sh,
bench/corpus/fetch.sh); SumatraPDF and Acrobat Reader (winget), Edge.
"""
import argparse, datetime, json, os, re, shutil, statistics, subprocess, sys, time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WATCH = ROOT / "bench/tools/watch.ps1"
TMP = Path("/mnt/c/Users") / os.environ.get("WIN_USER", "rootk") / "src/tmp/winbench"
# "ours", as shipped: its cache folder (the GPU's verdict, pipelines) carries over from run to run.
SEED = TMP.parent / "winbench-cache"
LOCAL = Path("/mnt/c/Users") / os.environ.get("WIN_USER", "rootk") / "AppData/Local"

# name: (path, search query, seconds watched)
DOCS = {
    "paper": ("corpus/attention.pdf", "attention", 6),
    "arm": ("bench/corpus/files/arm_ddi0487_md.pdf", "translation table", 12),
    "map_usgs": ("corpus/map_sf_north.pdf", "Sausalito", 10),
    # Its lettering is outlines: no text to search.
    "tisseo": ("bench/corpus/files/tisseo_plan_general_reseau.pdf", None, 10),
    "codex": ("bench/corpus/files/codex_gigas.pdf", None, 15),
}
TRACE_RE = re.compile(r"trace:\s+([\d.]+) ms (.*)")


def win(p):
    return subprocess.run(["wslpath", "-w", str(p)], capture_output=True, text=True).stdout.strip()


def watch(exe, args, seconds, log=None, env=None, cwd=None):
    cmd = ["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", win(WATCH), "-Exe", exe,
           "-Arguments", args, "-Seconds", str(seconds)]
    if log:
        cmd += ["-Log", win(log)]
    if env:
        cmd += ["-Env", ";".join(f"{k}={v}" for k, v in env.items())]
    if cwd:
        cmd += ["-Cwd", cwd]
    for attempt in range(3):
        out = subprocess.run(cmd, capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=seconds + 120).stdout
        line = next((l for l in out.splitlines() if l.startswith("{")), None)
        r = json.loads(line) if line else None
        if r and r.get("series"):
            return r
        print(f"    watch gave no samples (attempt {attempt + 1})", file=sys.stderr)
    return r


def fresh(name):
    d = TMP / f"{name}-{time.time_ns()}"
    d.mkdir(parents=True)
    return d


class Readers:
    def __init__(self, a):
        self.app = a.app_dir.rstrip("\\") + "\\reader-desktop.exe"
        self.sumatra = win(LOCAL / "SumatraPDF/SumatraPDF.exe")
        self.edge = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"
        self.acrobat = r"C:\Program Files\Adobe\Acrobat DC\Acrobat\Acrobat.exe"
        self.edge_profile = win(TMP / "edge-profile")

    def available(self, r):
        if r.startswith("ours"):
            return True
        p = {"sumatra": self.sumatra, "edge": self.edge, "acrobat": self.acrobat}[r]
        return Path(subprocess.run(["wslpath", "-u", p], capture_output=True, text=True).stdout.strip()).exists()

    def launch(self, r, doc_win, d, script=None):
        """(exe, args, env, log) to open doc_win in reader r; d is a fresh folder of this run's."""
        if r.startswith("ours"):
            env = {"READER_TRACE": "1", "READER_FRAMES": win(d / "frames.jsonl"), "RUNE_DIRS_ROOT": win(d / "dirs")}
            if r != "ours":
                env["READER_GPU"] = "1" if r == "ours_gpu" else "0"
            elif SEED.exists():
                shutil.copytree(SEED, d / "dirs/cache")
            args = (f'--window-script "{win(script)}" ' if script else "") + (f'"{doc_win}"' if doc_win else "")
            return self.app, args, env, d / "log.txt"
        if r == "sumatra":
            return self.sumatra, f'-appdata "{win(d)}" "{doc_win}"', None, None
        if r == "edge":
            return self.edge, (f"--user-data-dir={self.edge_profile} --no-first-run --no-default-browser-check --disable-sync "
                               f"--hide-crash-restore-bubble --window-size=1180,860 --new-window file:///{doc_win.replace(chr(92), '/')}"), None, None
        if r == "acrobat":
            return self.acrobat, f'"{doc_win}"', None, None


def keep_cache(r, d):
    """After a run of "ours": its cache folder is the next run's."""
    if r == "ours" and (d / "dirs/cache").exists():
        shutil.rmtree(SEED, ignore_errors=True)
        shutil.copytree(d / "dirs/cache", SEED)


def trace(log):
    out = []
    if log and Path(log).exists():
        for l in Path(log).read_text(encoding="utf-8-sig", errors="replace").splitlines():
            m = TRACE_RE.search(l)
            if m:
                out.append((float(m.group(1)), m.group(2)))
            elif l.startswith("trace: first page visible"):
                out.append((None, l[7:]))
    return out


def first(lines, prefix):
    return next((t for t, w in lines if t is not None and w.startswith(prefix)), None)


def first_page(log):
    for l in Path(log).read_text(encoding="utf-8-sig", errors="replace").splitlines() if log and Path(log).exists() else []:
        m = re.search(r"first page visible [\d.]+ ms after open .* process age ([\d.]+)", l)
        if m:
            return float(m.group(1))
    return None


def frames(d):
    p = d / "frames.jsonl"
    return [json.loads(l) for l in p.read_text().splitlines() if l.strip()] if p.exists() else []


def med(xs):
    xs = [x for x in xs if x is not None]
    return round(statistics.median(xs), 1) if xs else None


def pct(xs, q):
    xs = sorted(x for x in xs if x is not None)
    return round(xs[min(len(xs) - 1, int(q * len(xs)))], 1) if xs else None


def script(d, events):
    p = d / "script.json"
    p.write_text(json.dumps({"events": events}))
    return p


# ---------------------------------------------------------------------------- suites

def suite_launch(R, rd, docs, readers, reps):
    for name in docs:
        path, _, seconds = DOCS[name]
        doc_win = win(ROOT / path)
        for r in readers:
            rows = []
            for i in range(reps + 1):
                d = fresh(f"launch-{r}")
                exe, args, env, log = rd.launch(r, doc_win, d)
                w = watch(exe, args, seconds, log=log, env=env)
                keep_cache(r, d)
                lines = trace(log)
                if i == 0:  # warm-up: caches, profiles
                    continue
                rows.append(dict(window=w and w["window"], settled=w and w["settled"], pws_end=w and w["pws_end"], pws_peak=w and w["pws_peak"],
                                 commit_peak=w and w["commit_peak"], first_page=first_page(log), sharp=first(lines, "view sharp"),
                                 sharp_gpu=next((t for t, x in lines if t is not None and x.startswith("view sharp") and "(GPU)" in x), None)))
            R[("launch", name, r)] = {k: med([x[k] for x in rows]) for k in rows[0]} if rows else {}
            print(f"  launch {name} {r}: {R[('launch', name, r)]}", flush=True)


def suite_scroll(R, rd, docs, readers, reps):
    for name in docs:
        path, _, _ = DOCS[name]
        for r in [x for x in readers if x.startswith("ours")]:
            # Page Down four times, twice per run: early (1.5 s after the first frame, as run.py),
            # while the GPU's pipelines may still be building, and settled (7 s), after. Its
            # scroll animation is paced by the app's own frames; a scripted wheel isn't on Windows,
            # where the script's replay wakes the loop every 50 ms.
            phases = {"early": 1.5, "settled": 7.0}
            agg = {ph: dict(dts=[], cpu=[], worst=[]) for ph in phases}
            secs = 2.0
            for i in range(reps):
                d = fresh(f"scroll-{r}")
                ev = [{"t": 1.0, "type": "move", "x": 600, "y": 450}]
                for ph, start in phases.items():
                    ev += [{"t": start + 0.5 * k, "type": "key", "name": "PageDown"} for k in range(4)]
                exe, args, env, log = rd.launch(r, win(ROOT / path), d, script(d, ev))
                watch(exe, args, 10.5, log=log, env=env)
                keep_cache(r, d)
                drawn = [f for f in frames(d) if f["outcome"] == "drawn"]
                if not drawn:
                    continue
                t0 = drawn[0]["encoded"]  # the script's clock starts at the first drawn frame
                for ph, start in phases.items():
                    lo, hi = t0 + start * 1000, t0 + (start + secs) * 1000
                    enc = [f["encoded"] for f in drawn if lo <= f["encoded"] <= hi]
                    # Between key presses the view rests: those gaps aren't frames of a scroll.
                    d_ = [b - a for a, b in zip(enc, enc[1:]) if b - a < 250]
                    agg[ph]["dts"] += d_
                    agg[ph]["worst"].append(max(d_) if d_ else None)
                    agg[ph]["cpu"] += [(f.get("update_ms") or 0) + (f.get("encode_ms") or 0) for f in drawn if lo <= f["encoded"] <= hi]
            for ph, x in agg.items():
                R[(f"scroll_{ph}", name, r)] = dict(interval_p50=med(x["dts"]), interval_p95=pct(x["dts"], 0.95), worst=med(x["worst"]),
                                                   frame_cpu_p50=med(x["cpu"]), frame_cpu_p95=pct(x["cpu"], 0.95), frames=len(x["dts"]))
                print(f"  scroll_{ph} {name} {r}: {R[(f'scroll_{ph}', name, r)]}", flush=True)


def suite_zoom(R, rd, docs, readers, reps):
    for name in docs:
        path, _, seconds = DOCS[name]
        gap = 2.5 if name in ("map_usgs", "tisseo", "codex") else 1.2
        for r in [x for x in readers if x.startswith("ours")]:
            steps = {0: [], 1: [], 2: []}
            for i in range(reps):
                d = fresh(f"zoom-{r}")
                ev = [{"t": 2.0 + k * gap, "type": "key", "name": "=", "cmd": True} for k in range(3)]
                exe, args, env, log = rd.launch(r, win(ROOT / path), d, script(d, ev))
                watch(exe, args, 3.0 + 3 * gap + 1.5, log=log, env=env)
                keep_cache(r, d)
                lines = trace(log)
                changed = [t for t, w in lines if t is not None and w.startswith("scale changed to")]
                sharp = [t for t, w in lines if t is not None and w.startswith("view sharp")]
                for k, t in enumerate(changed[1:4]):
                    after = [s for s in sharp if s >= t]
                    steps[k].append(after[0] - t if after else None)
            R[("zoom", name, r)] = {f"step{k + 1}": med(v) for k, v in steps.items()}
            print(f"  zoom {name} {r}: {R[('zoom', name, r)]}", flush=True)


def suite_search(R, rd, docs, readers, reps):
    for name in [n for n in docs if DOCS[n][1]]:
        path, q, _ = DOCS[name]
        for r in [x for x in readers if x.startswith("ours")]:
            rows = []
            for i in range(reps):
                d = fresh(f"search-{r}")
                ev = [{"t": 1.5, "type": "key", "name": "f", "cmd": True}, {"t": 1.9, "type": "type", "text": q}]
                exe, args, env, log = rd.launch(r, win(ROOT / path), d, script(d, ev))
                watch(exe, args, 25 if name == "arm" else 8, log=log, env=env)
                lines = trace(log)
                # The last query typed (each keystroke starts one): its first hit and when it was done.
                starts = [(t, w) for t, w in lines if t is not None and w.startswith(f'search started "{q}"')]
                if not starts:
                    continue
                t0 = starts[-1][0]
                hit = next((t for t, w in lines if t is not None and t >= t0 and w.startswith("search first hit")), None)
                done = next((t for t, w in lines if t is not None and t >= t0 and w.startswith(f'search done "{q}"')), None)
                rows.append((hit - t0 if hit else None, done - t0 if done else None))
            R[("search", name, r)] = dict(first_hit=med([x[0] for x in rows]), done=med([x[1] for x in rows]))
            print(f"  search {name} {r}: {R[('search', name, r)]}", flush=True)


def suite_close(R, rd, docs, readers, reps):
    for r in [x for x in readers if x.startswith("ours")]:
        empty = []
        for i in range(reps):
            d = fresh(f"empty-{r}")
            exe, args, env, log = rd.launch(r, None, d)
            w = watch(exe, args, 4, log=log, env=env)
            empty.append(w and w["pws_end"])
        R[("close", "empty", r)] = dict(pws_end=med(empty))
        for name in docs:
            path, _, seconds = DOCS[name]
            rest, closed = [], []
            for i in range(reps):
                d = fresh(f"close-{r}")
                ev = [{"t": seconds - 1.0, "type": "key", "name": "w", "cmd": True}]
                exe, args, env, log = rd.launch(r, win(ROOT / path), d, script(d, ev))
                w = watch(exe, args, seconds + 3.0, log=log, env=env)
                keep_cache(r, d)
                if not w:
                    continue
                s = w["series"]
                # The script starts at the first frame (about when the window shows): rest is just before Ctrl+W.
                t_close = (w["window"] or 0) + (seconds - 1.0) * 1000
                before = [x[1] for x in s if x[0] <= t_close - 100]
                rest.append(before[-1] if before else None)
                closed.append(w["pws_end"])
            R[("close", name, r)] = dict(rest=med(rest), after_close=med(closed), empty=R[("close", "empty", r)]["pws_end"])
            print(f"  close {name} {r}: {R[('close', name, r)]}", flush=True)


SUITES = dict(launch=suite_launch, scroll=suite_scroll, zoom=suite_zoom, search=suite_search, close=suite_close)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--suite", default=",".join(SUITES))
    ap.add_argument("--docs", default=",".join(DOCS))
    ap.add_argument("--readers", default="ours,ours_gpu,ours_cpu,sumatra,edge,acrobat")
    ap.add_argument("--reps", type=int, default=3)
    ap.add_argument("--app-dir", default=r"C:\Users\rootk\src\app\perf")
    ap.add_argument("--out", default=str(ROOT / "out/bench"))
    a = ap.parse_args()
    rd = Readers(a)
    readers = [r for r in a.readers.split(",") if rd.available(r)]
    print(f"readers: {readers}", flush=True)
    TMP.mkdir(parents=True, exist_ok=True)
    shutil.rmtree(SEED, ignore_errors=True)
    R = {}
    for s in a.suite.split(","):
        print(f"suite {s}", flush=True)
        SUITES[s](R, rd, a.docs.split(","), readers, a.reps)
        shutil.rmtree(TMP, ignore_errors=True)
        TMP.mkdir(parents=True, exist_ok=True)
    Path(a.out).mkdir(parents=True, exist_ok=True)
    out = Path(a.out) / f"windows-{datetime.datetime.now():%Y%m%d-%H%M}.json"
    out.write_text(json.dumps([dict(suite=k[0], doc=k[1], reader=k[2], **v) for k, v in R.items()], indent=1))
    print(f"wrote {out}")


if __name__ == "__main__":
    main()
