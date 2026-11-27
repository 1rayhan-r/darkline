#!/usr/bin/env python3
"""Benchmarks for the reader: real launches, opens, renders, text, search, OCR, scrolling, zoom,
memory and the CLI, with warm-up, repetitions, statistics, machine state and a quiet-window lock.
See docs/benchmarks.md.

  bench/run.py                                 every suite on the default documents (warm)
  bench/run.py --suite startup,scroll --reps 15
  bench/run.py --mode cold                     fresh file copies that are not in the page cache
  bench/run.py --set heavy                     the downloaded heavy corpus (bench/corpus)
  bench/run.py --compare bench/baseline.json out/bench/latest.json
  bench/run.py --list                          suites and documents

Needs: cargo build --profile perf -p reader-desktop -p reader-cli -p reader-bench, and the corpus
(scripts/fetch-corpus.sh; bench/corpus/fetch.sh for --set heavy). Python 3.11+, standard library only.
"""
import argparse, ctypes, datetime, fcntl, json, math, mmap, os, random, re, shutil, signal, statistics
import subprocess, sys, tempfile, time, tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = ROOT / "target" / "perf"
LOCK = Path("/tmp/ossuary-bench.lock")
NAME = re.search(r'pub const NAME: &str = "(.*)";', (ROOT / "apps/desktop/src/brand.rs").read_text()).group(1)
ENV = NAME.upper()
CLI_BIN = re.search(r'\[\[bin\]\]\s*name\s*=\s*"([^"]+)"', (ROOT / "apps/cli/Cargo.toml").read_text()).group(1)
APP = TARGET / "reader-desktop"
CLI = TARGET / CLI_BIN
CORE = TARGET / "reader-bench"
LAUNCH = ROOT / "target" / "bench-tools" / "launch"
SEED = 20261127
BT = chr(96)

# The default documents (scripts/fetch-corpus.sh, plus the engine benchmark's files in corpus/bench).
DOCS = {
    "paper":    dict(path="corpus/attention.pdf", kind="text", pages="1-15", query="attention"),
    "book500":  dict(path="corpus/progit.pdf", kind="text", pages="1-20", query="repository"),
    "spec1310": dict(path="corpus/pdf_reference_1-7.pdf", kind="text", pages="100-119", query="cross-reference"),
    "book3120": dict(path="corpus/bench/book_postgresql17_A4.pdf", kind="text", pages="100-119", query="vacuum"),
    "scan":     dict(path="corpus/scan_harryallen.pdf", kind="scan", pages="4-8", query="union"),
    "scan300":  dict(path="corpus/bench/scan_300dpi_imageonly.pdf", kind="scan", pages="12-15", ocr="12-15"),
    "map_usgs": dict(path="corpus/map_sf_north.pdf", kind="map", pages="1"),
    "map_nps":  dict(path="corpus/bench/map_nps_yosemite.pdf", kind="map", pages="1"),
    "cad":      dict(path="corpus/bench/cad_dod_421-80-08_drawings.pdf", kind="cad", pages="1-4"),
}
SUITES = ["startup", "open", "render", "text", "search", "ocr", "cli", "scroll", "zoom", "memory"]
QUICK = dict(reps=5, warmup=1)


# ---------------------------------------------------------------------------- statistics

def pct(xs, p):
    """Linear-interpolated percentile of sorted xs."""
    if not xs:
        return None
    k = (len(xs) - 1) * p
    f, c = math.floor(k), math.ceil(k)
    return xs[f] if f == c else xs[f] + (xs[c] - xs[f]) * (k - f)


def summarize(samples, seed=SEED):
    xs = sorted(x for x in samples if x is not None)
    if not xs:
        return dict(n=0)
    med = statistics.median(xs)
    mean = statistics.fmean(xs)
    sd = statistics.stdev(xs) if len(xs) > 1 else 0.0
    mad = statistics.median([abs(x - med) for x in xs])
    # Modified z-score above 3.5 (Iglewicz and Hoaglin): flagged, not dropped.
    outliers = [x for x in xs if mad > 0 and abs(x - med) / (1.4826 * mad) > 3.5]
    rng = random.Random(seed)
    boots = sorted(statistics.median(rng.choices(xs, k=len(xs))) for _ in range(2000)) if len(xs) > 2 else [med]
    r = lambda v: None if v is None else round(v, 3)
    return dict(n=len(xs), median=r(med), p95=r(pct(xs, 0.95)), p99=r(pct(xs, 0.99)), mean=r(mean), sd=r(sd),
                cv=r(sd / mean) if mean else None, min=r(xs[0]), max=r(xs[-1]),
                ci95=[r(pct(boots, 0.025)), r(pct(boots, 0.975))], outliers=[r(x) for x in outliers])


def mann_whitney_p(a, b):
    """Two-sided Mann-Whitney U p-value (normal approximation, tie-corrected)."""
    n1, n2 = len(a), len(b)
    if n1 < 3 or n2 < 3:
        return None
    allv = sorted([(v, 0) for v in a] + [(v, 1) for v in b])
    ranks, i, ties = [0.0] * len(allv), 0, 0.0
    while i < len(allv):
        j = i
        while j + 1 < len(allv) and allv[j + 1][0] == allv[i][0]:
            j += 1
        for k in range(i, j + 1):
            ranks[k] = (i + j) / 2 + 1
        t = j - i + 1
        ties += t ** 3 - t
        i = j + 1
    r1 = sum(r for r, (_, g) in zip(ranks, allv) if g == 0)
    u = r1 - n1 * (n1 + 1) / 2
    n = n1 + n2
    sigma = math.sqrt(n1 * n2 / 12 * ((n + 1) - ties / (n * (n - 1))))
    if sigma == 0:
        return 1.0
    z = (u - n1 * n2 / 2) / sigma
    return math.erfc(abs(z) / math.sqrt(2))


# ---------------------------------------------------------------------------- machine state

def sh(cmd, timeout=10):
    try:
        return subprocess.run(cmd, shell=True, capture_output=True, text=True, timeout=timeout).stdout
    except subprocess.TimeoutExpired:
        return ""


def cpu_idle(seconds=1):
    """Idle CPU % over the next second (top's second sample)."""
    out = sh(f"top -l 2 -n 0 -s {seconds}", timeout=seconds + 8)
    m = re.findall(r"CPU usage: ([\d.]+)% user, ([\d.]+)% sys, ([\d.]+)% idle", out)
    return float(m[-1][2]) if m else None


def machine_state(quick=False):
    therm = sh("pmset -g therm")
    limit = re.search(r"CPU_Speed_Limit\s*=\s*(\d+)", therm)
    batt = sh("pmset -g batt").splitlines()
    mp = re.search(r"free percentage: (\d+)%", sh("memory_pressure -Q"))
    st = dict(
        at=datetime.datetime.now().isoformat(timespec="seconds"),
        load=[round(x, 2) for x in os.getloadavg()],
        thermal=("speed limit %s%%" % limit.group(1)) if limit else ("nominal" if "No thermal warning" in therm else therm.strip()[:120]),
        power=batt[0].replace("Now drawing from ", "").strip("'") if batt else None,
        low_power_mode=(re.search(r"lowpowermode\s+(\d)", sh("pmset -g")) or [None, None])[1],
        mem_free_pct=int(mp.group(1)) if mp else None,
        cpu_freq="unavailable (powermetrics needs root)",
    )
    if not quick:
        st["cpu_idle_pct"] = cpu_idle()
        st["top"] = [l.strip() for l in sh("ps -Ao pcpu,comm -r").splitlines()[1:6]]
    return st


def machine_info():
    g = lambda k: sh(f"sysctl -n {k}").strip()
    return dict(cpu=g("machdep.cpu.brand_string"), cores=int(g("hw.ncpu")), p_cores=int(g("hw.perflevel0.physicalcpu") or 0),
                e_cores=int(g("hw.perflevel1.physicalcpu") or 0), mem_gb=round(int(g("hw.memsize")) / 2**30),
                os=sh("sw_vers -productVersion").strip() + " " + sh("sw_vers -buildVersion").strip(),
                displays=[l.strip() for l in sh("system_profiler SPDisplaysDataType", 20).splitlines() if "Resolution" in l or "Refresh" in l or "Display Type" in l][:6])


# ---------------------------------------------------------------------------- quiet window

class Quiet:
    """Holds /tmp/ossuary-bench.lock while measuring (other agents pause heavy builds while it
    exists), for at most max_hold seconds at a time, and waits for an idle CPU before measuring."""

    def __init__(self, enabled=True, min_idle=85.0, max_wait=300, max_hold=540, cooldown=45):
        self.enabled, self.min_idle, self.max_wait, self.max_hold, self.cooldown = enabled, min_idle, max_wait, max_hold, cooldown
        self.since = None
        self.windows = []

    def acquire(self, why):
        if not self.enabled:
            return
        while True:
            try:
                fd = os.open(LOCK, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o644)
                break
            except FileExistsError:
                try:
                    owner = json.loads(LOCK.read_text()).get("pid")
                    os.kill(int(owner), 0)
                    log(f"lock held by pid {owner}; waiting")
                    time.sleep(5)
                except (ProcessLookupError, ValueError, json.JSONDecodeError, TypeError):
                    LOCK.unlink(missing_ok=True)  # stale
        os.write(fd, json.dumps(dict(pid=os.getpid(), started=datetime.datetime.now().isoformat(timespec="seconds"),
                                     what=f"benchmarks ({why})", max_hold_s=self.max_hold)).encode())
        os.close(fd)
        self.since = time.time()
        t0, idle, calm = time.time(), None, 0
        while time.time() - t0 < self.max_wait:
            idle = cpu_idle()
            calm = calm + 1 if idle is not None and idle >= self.min_idle else 0
            if calm >= 2:
                break
            log(f"waiting for a quiet machine: idle {idle}% (want {self.min_idle}%), load {os.getloadavg()[0]:.1f}")
        self.windows.append(dict(why=why, waited_s=round(time.time() - t0, 1), idle_pct=idle, quiet=calm >= 2,
                                 load=[round(x, 2) for x in os.getloadavg()]))

    def release(self):
        if self.enabled and self.since is not None:
            try:
                if json.loads(LOCK.read_text()).get("pid") == os.getpid():
                    LOCK.unlink()
            except (FileNotFoundError, json.JSONDecodeError):
                pass
            self.since = None

    def checkpoint(self, why):
        """Between repetitions: hand the machine back for a while once the hold is long."""
        if self.enabled and self.since is not None and time.time() - self.since > self.max_hold:
            self.release()
            log(f"held the lock {self.max_hold}s; releasing for {self.cooldown}s")
            time.sleep(self.cooldown)
            self.acquire(why)


QUIET = Quiet(enabled=False)


def log(msg):
    print(f"[{time.strftime('%H:%M:%S')}] {msg}", file=sys.stderr, flush=True)


# ---------------------------------------------------------------------------- cold files

F_NOCACHE = 48


def resident_fraction(path):
    """Share of a file's pages in the page cache (mincore on a private mapping)."""
    size = os.path.getsize(path)
    if size == 0:
        return 0.0
    libc = ctypes.CDLL(None, use_errno=True)
    with open(path, "rb") as f:
        mm = mmap.mmap(f.fileno(), size, access=mmap.ACCESS_COPY)
        try:
            buf = (ctypes.c_char * size).from_buffer(mm)
            page = os.sysconf("SC_PAGE_SIZE")
            n = (size + page - 1) // page
            vec = (ctypes.c_char * n)()
            libc.mincore(ctypes.c_void_p(ctypes.addressof(buf)), ctypes.c_size_t(size), vec)
            res = sum(1 for b in vec.raw if b & 1)
            del buf
        finally:
            mm.close()
    return res / n


def cold_copy(src, tmpdir):
    """A copy at a new path written with F_NOCACHE, so its pages are not in the page cache: the
    closest thing to a purge without root."""
    dst = Path(tmpdir) / f"cold-{time.time_ns()}-{Path(src).name}"
    fi = os.open(src, os.O_RDONLY)
    fo = os.open(dst, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o644)
    fcntl.fcntl(fi, F_NOCACHE, 1)
    fcntl.fcntl(fo, F_NOCACHE, 1)
    while chunk := os.read(fi, 8 << 20):
        os.write(fo, chunk)
    os.fsync(fo)
    os.close(fi)
    os.close(fo)
    return dst


class Files:
    def __init__(self, mode):
        self.mode = mode
        self.tmp = Path(tempfile.mkdtemp(prefix="reader-bench-"))
        self.residency = []

    def get(self, path):
        if self.mode != "cold":
            return Path(path)
        p = cold_copy(path, self.tmp)
        self.residency.append(resident_fraction(p))
        return p

    def done(self, p):
        if self.mode == "cold":
            Path(p).unlink(missing_ok=True)


# ---------------------------------------------------------------------------- launches

TRACE_RE = re.compile(r"trace:\s+([\d.]+) ms (.*)")


def launch(cmd, env=None, timeout=5.0, until=()):
    """Run cmd under the external launcher: returns (events, spawn_epoch_ms)."""
    args = [str(LAUNCH), "--timeout", str(timeout)]
    for u in until:
        args += ["--until", u]
    out = subprocess.run(args + ["--"] + [str(c) for c in cmd], env={**os.environ, **(env or {})},
                         capture_output=True, text=True, timeout=timeout + 30).stdout
    events = [json.loads(l) for l in out.splitlines() if l.startswith("{")]
    spawn = next(e["at"] for e in events if e["event"] == "spawn")
    return events, spawn


def app_env(dirs, frames=True):
    env = {"RUNE_DIRS_ROOT": str(dirs), f"{ENV}_TRACE": "1"}
    if frames:
        env[f"{ENV}_FRAMES"] = str(Path(dirs) / "frames.jsonl")
    return env


def read_frames(dirs):
    p = Path(dirs) / "frames.jsonl"
    return [json.loads(l) for l in p.read_text().splitlines() if l.strip()] if p.exists() else []


def parse_launch(events, spawn, frames):
    """Everything one windowed launch tells: Rune's and the app's steps (process age, ms), the
    window server's first on-screen window (external clock) and when each marked frame reached
    the screen."""
    r = dict(marks={}, lines=[], offsets=[])
    for e in events:
        if e["event"] == "window" and "window" not in r:
            r["window"] = e["at"] - spawn
        if e["event"] != "line":
            continue
        text = e["text"]
        r["lines"].append((e["at"] - spawn, text))
        m = TRACE_RE.search(text)
        if m:
            age, what = float(m.group(1)), m.group(2)
            if what.startswith("rune "):
                r["marks"].setdefault(what[5:], age)
                continue
            # Printed when it happened: arrival minus process age is the clock offset plus pipe delay.
            if not what.startswith("presented "):
                r["offsets"].append(e["at"] - spawn - age)
            if what == "init":
                r["init"] = age
            elif what.startswith("view sharp"):
                r.setdefault("sharp_ready", age)
        m = re.search(r"first page visible ([\d.]+) ms after open .* process age ([\d.]+)", text)
        if m:
            r["first_page_ready"] = float(m.group(2))
    for f in frames:
        for ev in f.get("events", []):
            r.setdefault("frame:" + ev, f)
    return r


def on_screen(r, event):
    """When the frame showing event reached the screen: Metal's presented time, or, for a frame
    drawn while the window was not yet on screen (Metal reports no time), the later of the frame's
    encode and the window server's first sight of the window."""
    f = r.get("frame:" + event)
    if not f:
        return None, None
    if f.get("presented") is not None:
        return f["presented"], "presented"
    if r.get("window") is not None:
        return max(f["encoded"], r["window"]), "window"
    return None, None


# ---------------------------------------------------------------------------- suites

class Recorder:
    def __init__(self):
        self.results = []

    def add(self, suite, case, metric, samples, unit="ms", **extra):
        rec = dict(suite=suite, case=case, metric=metric, unit=unit, samples=[None if s is None else round(s, 3) for s in samples],
                   stats=summarize(samples), **{k: v for k, v in extra.items() if v is not None})
        self.results.append(rec)
        s = rec["stats"]
        if s.get("n") and unit != "info":
            log(f"  {suite}/{case}/{metric}: median {s['median']} {unit} p95 {s['p95']} cv {s['cv']} (n={s['n']})")
        return rec


def reps_loop(n, warmup, why):
    for i in range(warmup + n):
        QUIET.checkpoint(why)
        yield i, i < warmup


def suite_startup(R, docs, a, files):
    cases = [("empty", None)] + [(k, d) for k, d in docs.items()]
    for case, d in cases:
        heavy = d and d["kind"] in ("map", "cad")
        data = {k: [] for k in ("init", "first_frame_encoded", "window_on_screen", "first_page_ready", "first_page_on_screen",
                                "view_sharp_on_screen", "open_to_first_page_on_screen", "trace_clock_offset")}
        how = []
        for i, warm in reps_loop(a.reps, a.warmup, "startup"):
            dirs = tempfile.mkdtemp(prefix="reader-dirs-")
            path = files.get(ROOT / d["path"]) if d else None
            until = ["rune window.uncovered"] + (["view sharp at"] if d else [])
            ev, spawn = launch([APP] + ([path] if path else []), app_env(dirs), timeout=4.0 if heavy else 2.5, until=until)
            r = parse_launch(ev, spawn, read_frames(dirs))
            if path:
                files.done(path)
            shutil.rmtree(dirs, ignore_errors=True)
            if warm:
                continue
            fp, fp_how = on_screen(r, "first page")
            vs, _ = on_screen(r, "view sharp")
            how.append(fp_how)
            data["init"].append(r.get("init"))
            data["first_frame_encoded"].append(r["marks"].get("frame.first.encoded"))
            data["window_on_screen"].append(r.get("window"))
            data["first_page_ready"].append(r.get("first_page_ready"))
            data["first_page_on_screen"].append(fp)
            data["view_sharp_on_screen"].append(vs)
            data["open_to_first_page_on_screen"].append(fp - r["init"] if fp is not None and r.get("init") is not None else None)
            data["trace_clock_offset"].append(statistics.median(r["offsets"]) if r["offsets"] else None)
            if i == a.warmup:
                R.add("startup", case, "rune_marks_first_run", [0], unit="info", marks=r["marks"])
        for m, xs in data.items():
            if any(x is not None for x in xs):
                R.add("startup", case, m, xs, first_page_method=sorted(set(h for h in how if h)) if m == "first_page_on_screen" else None)


def core(args, timeout=120):
    t = time.perf_counter()
    p = subprocess.run([str(CORE)] + [str(x) for x in args], capture_output=True, text=True, timeout=timeout)
    wall = (time.perf_counter() - t) * 1000
    try:
        return json.loads(p.stdout.strip().splitlines()[-1]), wall
    except (IndexError, json.JSONDecodeError):
        return dict(error=p.stdout[-300:] + p.stderr[-300:]), wall


def suite_open(R, docs, a, files):
    for case, d in docs.items():
        cols = {k: [] for k in ("open_ms", "sizes_ms", "preview_ms", "first_tile_2x_ms", "page_2x_mt8_ms", "process_wall_ms")}
        for i, warm in reps_loop(a.reps, a.warmup, "open"):
            path = files.get(ROOT / d["path"])
            j, wall = core(["open", path])
            files.done(path)
            if warm or "error" in j:
                if "error" in j:
                    log(f"  {case}: {j['error'][:200]}")
                continue
            for k in cols:
                cols[k].append(wall if k == "process_wall_ms" else j[k])
        for k, xs in cols.items():
            R.add("open", case, k, xs)


def page_list(spec, limit=3):
    out = []
    for part in spec.split(","):
        lo, _, hi = part.partition("-")
        out += list(range(int(lo), int(hi or lo) + 1))
    return out[:limit]


def suite_render(R, docs, a, files):
    for case, d in docs.items():
        for scale in (1, 2, 4, 8):
            first, again, tile = [], [], []
            for page in page_list(d.get("pages", "1"), 2 if scale > 2 else 3):
                for i, warm in reps_loop(max(3, a.reps // 2), a.warmup, "render"):
                    j, _ = core(["render", ROOT / d["path"], page - 1, scale])
                    if warm or "error" in j:
                        continue
                    first.append(j["first_ms"])
                    again.append(j.get("again_ms") or j.get("list_tile_ms"))
                    if "direct_tile_ms" in j:
                        tile.append(j["direct_tile_ms"])
            if scale <= 2:
                R.add("render", case, f"page_{scale}x_first_ms", first)
                R.add("render", case, f"page_{scale}x_again_ms", again)
            else:
                R.add("render", case, f"tile_{scale}x_first_ms", first)
                R.add("render", case, f"tile_{scale}x_from_list_ms", again)
                R.add("render", case, f"tile_{scale}x_direct_ms", tile)


def suite_text(R, docs, a, files):
    for case, d in docs.items():
        if d["kind"] not in ("text", "scan"):
            continue
        per_page, worst = [], []
        for i, warm in reps_loop(a.reps, a.warmup, "text"):
            j, _ = core(["text", ROOT / d["path"], d.get("pages", "1-10")])
            if warm or "error" in j:
                continue
            ms = [p["ms"] for p in j["pages"]]
            per_page += ms
            worst.append(max(ms))
        R.add("text", case, "text_layer_per_page_ms", per_page)
        R.add("text", case, "text_layer_worst_page_ms", worst)


def suite_search(R, docs, a, files):
    for case, d in docs.items():
        if not d.get("query"):
            continue
        whole, first, pages = [], [], None
        for i, warm in reps_loop(a.reps, a.warmup, "search"):
            j, _ = core(["search", ROOT / d["path"], d["query"]], timeout=600)
            if warm or "error" in j:
                continue
            whole.append(j["ms"])
            first.append(j["first_hit_ms"])
            pages = j["pages"]
        R.add("search", case, "whole_document_ms", whole, pages=pages, query=d["query"])
        R.add("search", case, "first_hit_ms", first)


def suite_ocr(R, docs, a, files):
    for case, d in docs.items():
        if not d.get("ocr"):
            continue
        for variant, extra in (("vision", []), ("vision_fast", ["--fast"])):
            ms, wall = [], []
            for page in page_list(d["ocr"], 4):
                for i, warm in reps_loop(max(3, a.reps // 2), 1, "ocr"):
                    t = time.perf_counter()
                    p = subprocess.run([str(CLI), "ocr", str(ROOT / d["path"]), "-p", str(page), "--json"] + extra, capture_output=True, text=True, timeout=120)
                    w = (time.perf_counter() - t) * 1000
                    if warm or p.returncode != 0:
                        continue
                    m = re.search(r'"ms"\s*:\s*([\d.]+)', p.stdout)
                    ms.append(float(m.group(1)) if m else None)
                    wall.append(w)
            R.add("ocr", case, f"{variant}_page_ms", ms)
            R.add("ocr", case, f"{variant}_process_wall_ms", wall)


def suite_cli(R, docs, a, files):
    with tempfile.TemporaryDirectory() as t:
        cmds = [("version", ["--version"])]
        for case in ("paper", "spec1310", "book3120", "map_usgs"):
            if case not in docs:
                continue
            p = str(ROOT / docs[case]["path"])
            cmds.append((f"info_{case}", ["info", p, "--json"]))
            if docs[case]["kind"] == "text":
                cmds.append((f"text50_{case}", ["text", p, "-p", "1-50", "--json"]))
                cmds.append((f"search_{case}", ["search", p, docs[case]["query"], "--json"]))
            else:
                cmds.append((f"render1x_{case}", ["render", p, "--scale", "1", "-o", f"{t}/r.png", "--json"]))
        for case, c in cmds:
            xs = []
            for i, warm in reps_loop(a.reps, a.warmup, "cli"):
                t0 = time.perf_counter()
                subprocess.run([str(CLI)] + c, capture_output=True, timeout=600)
                if not warm:
                    xs.append((time.perf_counter() - t0) * 1000)
            R.add("cli", case, "wall_ms", xs, command=f"{CLI_BIN} " + " ".join(c))


def window_script(events, path):
    Path(path).write_text(json.dumps({"events": events}))
    return path


def scroll_events(start, seconds, speed, hz=120, x=600, y=450):
    dy = speed / hz
    ev = [{"t": start - 0.05, "type": "mark", "name": "scroll-start"}]
    n = int(seconds * hz)
    for k in range(n):
        ev.append({"t": round(start + k / hz, 6), "type": "wheel", "dx": 0, "dy": -dy, "x": x, "y": y,
                   "phase": "began" if k == 0 else ("ended" if k == n - 1 else "moved")})
    ev.append({"t": start + seconds + 0.05, "type": "mark", "name": "scroll-end"})
    return ev


def frame_stats(frames, lo, hi):
    """Present-to-present intervals of frames encoded inside [lo, hi] (process age, ms)."""
    fr = [f for f in frames if f["outcome"] == "drawn" and lo <= f["encoded"] <= hi]
    pres = [f["presented"] for f in fr if f.get("presented") is not None]
    dts = [b - a for a, b in zip(pres, pres[1:])]
    hz = statistics.median([f["hz"] for f in fr if f.get("hz")]) if fr else None
    period = 1000 / hz if hz else 8.333
    dropped = sum(max(0, round(dt / period) - 1) for dt in dts)
    cpu = [(f.get("update_ms") or 0) + (f.get("encode_ms") or 0) for f in fr]
    skipped = sum(1 for f in fr if f.get("presented") is None) + sum(1 for f in frames if f["outcome"] == "skipped" and lo <= f["encoded"] <= hi)
    return dict(dts=dts, cpu=cpu, hz=hz, dropped=dropped, frames=len(fr), skipped=skipped,
                expected=round((hi - lo) / period))


def suite_scroll(R, docs, a, files):
    for case in [c for c in ("spec1310", "book3120", "map_usgs", "scan") if c in docs]:
        d = docs[case]
        agg = dict(dt=[], cpu=[], dropped=[], p99=[], skipped=[])
        meta = {}
        for i, warm in reps_loop(max(3, a.reps // 2), a.warmup, "scroll"):
            dirs = tempfile.mkdtemp(prefix="reader-dirs-")
            sc = window_script(scroll_events(1.5, 2.0, 4200 if d["kind"] == "text" else 2400), Path(dirs) / "scroll.json")
            ev, spawn = launch([APP, "--window-script", sc, ROOT / d["path"]], app_env(dirs), timeout=6.5, until=["rune-script-done"])
            frames = read_frames(dirs)
            marks = {}
            for e in ev:
                if e["event"] == "line" and e["text"].startswith("rune-mark "):
                    marks[e["text"].split()[1]] = e["at"] - spawn
            shutil.rmtree(dirs, ignore_errors=True)
            if warm or "scroll-start" not in marks or "scroll-end" not in marks:
                if not warm:
                    log(f"  {case}: no scroll marks ({len(frames)} frames)")
                continue
            s = frame_stats(frames, marks["scroll-start"], marks["scroll-end"])
            meta = dict(hz=s["hz"], frames=s["frames"], expected_frames=s["expected"])
            agg["dt"] += s["dts"]
            agg["cpu"] += s["cpu"]
            agg["dropped"].append(s["dropped"])
            agg["skipped"].append(s["skipped"])
            agg["p99"].append(pct(sorted(s["dts"]), 0.99) if s["dts"] else None)
        R.add("scroll", case, "present_interval_ms", agg["dt"], **meta)
        R.add("scroll", case, "frame_cpu_ms", agg["cpu"])
        R.add("scroll", case, "dropped_frames_per_run", agg["dropped"], unit="frames")
        R.add("scroll", case, "skipped_frames_per_run", agg["skipped"], unit="frames")
        R.add("scroll", case, "run_p99_interval_ms", agg["p99"])


def suite_zoom(R, docs, a, files):
    for case in [c for c in ("paper", "map_usgs", "map_nps", "cad", "scan") if c in docs]:
        d = docs[case]
        steps = 3
        gap = 2.0 if d["kind"] in ("map", "cad") else 1.0
        sharp = {k: [] for k in range(steps)}
        zooms = {}
        for i, warm in reps_loop(max(3, a.reps // 2), a.warmup, "zoom"):
            dirs = tempfile.mkdtemp(prefix="reader-dirs-")
            ev_ = [{"t": 1.5 + k * gap, "type": "key", "name": "=", "cmd": True} for k in range(steps)]
            sc = window_script(ev_, Path(dirs) / "zoom.json")
            ev, spawn = launch([APP, "--window-script", sc, ROOT / d["path"]], app_env(dirs), timeout=2.0 + steps * gap + 1.5, until=["rune-script-done"])
            frames = read_frames(dirs)
            shutil.rmtree(dirs, ignore_errors=True)
            changed = [(float(m.group(1)), m.group(2)) for e in ev if e["event"] == "line" for m in [re.search(r"trace:\s+([\d.]+) ms scale changed to (\d+)%", e["text"])] if m]
            sharp_frames = [f for f in frames if "view sharp" in f.get("events", [])]
            if warm:
                continue
            # The first change is the open; each later one a zoom step.
            for k, (t, z) in enumerate(changed[1:steps + 1]):
                after = [f for f in sharp_frames if f["encoded"] >= t]
                if after:
                    f = after[0]
                    sharp[k].append((f["presented"] if f.get("presented") is not None else f["encoded"]) - t)
                    zooms[k] = z
        for k in range(steps):
            R.add("zoom", case, f"step{k + 1}_to_sharp_on_screen_ms", sharp[k], zoom_pct=zooms.get(k))


def footprint(pid):
    out = sh(f"vmmap --summary {pid}", timeout=20)
    m = re.search(r"Physical footprint:\s+([\d.]+)([KMG])", out)
    mp = re.search(r"Physical footprint \(peak\):\s+([\d.]+)([KMG])", out)
    conv = lambda m: float(m.group(1)) * {"K": 1 / 1024, "M": 1, "G": 1024}[m.group(2)] if m else None
    return conv(m), conv(mp)


def run_app_sampling(cmd, env, seconds, actions=()):
    """Launch the app, sample RSS every 50 ms, and footprints at the given times."""
    p = subprocess.Popen([str(c) for c in cmd], env={**os.environ, **env}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    t0, rss, foot = time.time(), [], {}
    pending = sorted(actions)
    while time.time() - t0 < seconds:
        out = sh(f"ps -o rss= -p {p.pid}").strip()
        if out:
            rss.append(int(out) / 1024)
        if pending and time.time() - t0 >= pending[0][0]:
            foot[pending.pop(0)[1]] = footprint(p.pid)
        time.sleep(0.05)
    p.terminate()
    p.wait()
    return rss, foot


def suite_memory(R, docs, a, files):
    reps = max(3, a.reps // 3)
    for case in [c for c in ("paper", "spec1310", "book3120", "map_usgs", "map_nps", "scan") if c in docs]:
        peak, steady, fpeak = [], [], []
        for i, warm in reps_loop(reps, 0, "memory"):
            dirs = tempfile.mkdtemp(prefix="reader-dirs-")
            rss, foot = run_app_sampling([APP, ROOT / docs[case]["path"]], {"RUNE_DIRS_ROOT": dirs}, 4.0, [(3.5, "rest")])
            shutil.rmtree(dirs, ignore_errors=True)
            peak.append(max(rss) if rss else None)
            steady.append(foot.get("rest", (None, None))[0])
            fpeak.append(foot.get("rest", (None, None))[1])
        R.add("memory", case, "peak_rss_mb", peak, unit="MB")
        R.add("memory", case, "footprint_at_rest_mb", steady, unit="MB")
        R.add("memory", case, "footprint_peak_mb", fpeak, unit="MB")
    # Tabs: open six documents, close them all, compare with an empty window.
    tabs = [ROOT / docs[c]["path"] for c in ("paper", "book500", "spec1310", "map_usgs", "scan", "cad") if c in docs]
    empty, opened, closed = [], [], []
    for i, warm in reps_loop(reps, 0, "memory"):
        dirs = tempfile.mkdtemp(prefix="reader-dirs-")
        _, f = run_app_sampling([APP], {"RUNE_DIRS_ROOT": dirs}, 3.0, [(2.5, "empty")])
        empty.append(f.get("empty", (None,))[0])
        sc = window_script([{"t": 3.0 + 0.3 * k, "type": "key", "name": "w", "cmd": True} for k in range(len(tabs))], Path(dirs) / "close.json")
        _, f = run_app_sampling([APP, "--window-script", sc] + tabs, {"RUNE_DIRS_ROOT": dirs}, 8.0, [(2.8, "open"), (7.5, "closed")])
        shutil.rmtree(dirs, ignore_errors=True)
        opened.append(f.get("open", (None,))[0])
        closed.append(f.get("closed", (None,))[0])
    R.add("memory", "tabs", "empty_window_footprint_mb", empty, unit="MB")
    R.add("memory", "tabs", f"{len(tabs)}_tabs_open_footprint_mb", opened, unit="MB")
    R.add("memory", "tabs", "after_closing_all_footprint_mb", closed, unit="MB")
    R.add("memory", "tabs", "retained_after_close_mb", [c - e if c is not None and e is not None else None for c, e in zip(closed, empty)], unit="MB")


# ---------------------------------------------------------------------------- output

def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True).stdout.strip()


def markdown(run):
    qw = "; ".join(f"{w['why']}: idle {w['idle_pct']}%, load {w['load'][0]}, waited {w['waited_s']} s{'' if w['quiet'] else ' (NOT quiet)'}" for w in run["quiet_windows"])
    out = [f"# Benchmark run {run['started']}", "",
           f"Commit {BT}{run['git']['sha'][:10]}{BT}{' (dirty)' if run['git']['dirty'] else ''}, mode **{run['mode']}**, {run['machine']['cpu']}, macOS {run['machine']['os']}.",
           "Quiet windows: " + (qw or "lock off"), ""]
    if run.get("cold_residency"):
        out.append(f"Cold copies: {statistics.fmean(run['cold_residency']) * 100:.1f}% of their pages resident when opened (mean).")
        out.append("")
    suite = None
    for r in run["results"]:
        if r["unit"] == "info":
            continue
        if r["suite"] != suite:
            suite = r["suite"]
            out += ["", f"## {suite}", "", "| case | metric | median | p95 | 95% CI of median | CV | n | outliers |", "|---|---|---:|---:|---|---:|---:|---:|"]
        s = r["stats"]
        if not s.get("n"):
            out.append(f"| {r['case']} | {r['metric']} | – | – | – | – | 0 | |")
            continue
        out.append(f"| {r['case']} | {r['metric']} | {s['median']:g} {r['unit']} | {s['p95']:g} | {s['ci95'][0]:g}–{s['ci95'][1]:g} | {s['cv'] if s['cv'] is not None else '–'} | {s['n']} | {len(s['outliers'])} |")
    return "\n".join(out) + "\n"


def compare(base_path, new_path, threshold=0.05):
    base = {(r["suite"], r["case"], r["metric"]): r for r in json.loads(Path(base_path).read_text())["results"]}
    new = json.loads(Path(new_path).read_text())
    rows, bad = [], 0
    for r in new["results"]:
        k = (r["suite"], r["case"], r["metric"])
        b = base.get(k)
        if not b or not b["stats"].get("n") or not r["stats"].get("n") or r["unit"] == "info":
            continue
        bm, nm = b["stats"]["median"], r["stats"]["median"]
        if not bm:
            continue
        change = (nm - bm) / bm
        p = mann_whitney_p([x for x in b["samples"] if x is not None], [x for x in r["samples"] if x is not None])
        # Beyond noise: a change larger than the threshold and twice the baseline's CV, that the
        # rank test also says is unlikely to be chance.
        noise = max(threshold, 2 * (b["stats"]["cv"] or 0))
        verdict = "same"
        if p is not None and p < 0.01 and abs(change) > noise:
            verdict = "REGRESSION" if change > 0 else "faster"
            bad += change > 0
        rows.append(f"| {k[0]} | {k[1]} | {k[2]} | {bm:g} | {nm:g} | {change * 100:+.1f}% | {noise * 100:.0f}% | {p if p is None else f'{p:.3g}'} | {verdict} |")
    print("| suite | case | metric | base | new | change | noise | p | verdict |\n|---|---|---|---:|---:|---:|---:|---:|---|")
    print("\n".join(rows))
    print(f"\n{bad} regression(s) beyond noise.")
    return 1 if bad else 0


# ---------------------------------------------------------------------------- main

def heavy_docs():
    man = tomllib.loads((ROOT / "bench/corpus/manifest.toml").read_text())
    docs = {}
    for f in man["file"]:
        p = ROOT / "bench/corpus/files" / f["name"]
        if p.exists() and f.get("bench", True):
            docs[f["id"]] = dict(path=str(p.relative_to(ROOT)), kind=f.get("kind", "text"), pages=f.get("pages", "1-3"), query=f.get("query"))
    return docs


def ensure_tools():
    missing = [p for p in (APP, CLI, CORE) if not p.exists()]
    if missing:
        sys.exit(f"missing {', '.join(map(str, missing))}: cargo build --profile perf -p reader-desktop -p reader-cli -p reader-bench")
    src = ROOT / "bench/tools/launch.swift"
    if not LAUNCH.exists() or LAUNCH.stat().st_mtime < src.stat().st_mtime:
        LAUNCH.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run(["swiftc", "-O", str(src), "-o", str(LAUNCH)], check=True)


def main():
    global QUIET
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--suite", default=",".join(SUITES))
    ap.add_argument("--docs", help="comma-separated document ids")
    ap.add_argument("--set", choices=["default", "heavy"], default="default")
    ap.add_argument("--mode", choices=["warm", "cold"], default="warm")
    ap.add_argument("--reps", type=int, default=11)
    ap.add_argument("--warmup", type=int, default=2)
    ap.add_argument("--quick", action="store_true", help="5 reps, 1 warm-up")
    ap.add_argument("--out", default=str(ROOT / "out/bench"))
    ap.add_argument("--no-lock", action="store_true", help="don't take the quiet-window lock")
    ap.add_argument("--min-idle", type=float, default=85.0, help="idle CPU %% to wait for before measuring")
    ap.add_argument("--max-wait", type=int, default=300, help="seconds to wait for a quiet machine")
    ap.add_argument("--compare", nargs=2, metavar=("BASE", "NEW"))
    ap.add_argument("--threshold", type=float, default=0.05)
    ap.add_argument("--list", action="store_true")
    a = ap.parse_args()
    if a.compare:
        sys.exit(compare(*a.compare, a.threshold))
    if a.quick:
        a.reps, a.warmup = QUICK["reps"], QUICK["warmup"]
    docs = heavy_docs() if a.set == "heavy" else DOCS
    if a.list:
        print("suites:", ", ".join(SUITES))
        for k, d in docs.items():
            print(f"  {k:12} {d['kind']:5} {d['path']}{'' if (ROOT / d['path']).exists() else '  (missing)'}")
        return
    if a.docs:
        docs = {k: v for k, v in docs.items() if k in a.docs.split(",")}
    docs = {k: v for k, v in docs.items() if (ROOT / v["path"]).exists()}
    ensure_tools()
    QUIET = Quiet(enabled=not a.no_lock, min_idle=a.min_idle, max_wait=a.max_wait)
    for s in (signal.SIGINT, signal.SIGTERM):
        signal.signal(s, lambda *_: (QUIET.release(), sys.exit(130)))
    R, files = Recorder(), Files(a.mode)
    run = dict(schema="reader.bench/1", started=datetime.datetime.now().isoformat(timespec="seconds"), mode=a.mode, reps=a.reps, warmup=a.warmup,
               seed=SEED, set=a.set, git=dict(sha=git("rev-parse", "HEAD"), branch=git("rev-parse", "--abbrev-ref", "HEAD"), dirty=bool(git("status", "--porcelain", "--untracked-files=no"))),
               machine=machine_info(), docs=docs, states=[])
    try:
        for suite in a.suite.split(","):
            QUIET.acquire(suite)
            before = machine_state()
            log(f"{suite}: load {before['load']}, idle {before.get('cpu_idle_pct')}%, {before['thermal']}, {before['power']}")
            globals()[f"suite_{suite}"](R, docs, a, files)
            run["states"].append(dict(suite=suite, before=before, after=machine_state(quick=True)))
            QUIET.release()
    finally:
        QUIET.release()
        shutil.rmtree(files.tmp, ignore_errors=True)
    run.update(results=R.results, quiet_windows=QUIET.windows, cold_residency=files.residency, finished=datetime.datetime.now().isoformat(timespec="seconds"))
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    stamp = run["started"].replace(":", "").replace("-", "")
    (out / f"{stamp}-{a.set}-{a.mode}.json").write_text(json.dumps(run, indent=1))
    (out / f"{stamp}-{a.set}-{a.mode}.md").write_text(markdown(run))
    shutil.copy(out / f"{stamp}-{a.set}-{a.mode}.json", out / "latest.json")
    print(markdown(run))


if __name__ == "__main__":
    main()
