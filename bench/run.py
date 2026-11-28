#!/usr/bin/env python3
"""Benchmarks for the reader: real launches, opens, renders, text, search, OCR, scrolling, zoom,
memory and the CLI, with warm-up, repetitions, statistics, machine state and a quiet-window lock.
On the bench machine (macbook-m4) it runs through bench/tools/benchhost.sh under bench/tools/locked.sh,
so nothing else measures at the same time; `--compare BASE NEW` says what changed beyond noise.

  bench/run.py                                 every suite on the default documents (warm)
  bench/run.py --suite startup,scroll --reps 15
  bench/run.py --mode cold                     fresh file copies that are not in the page cache
  bench/run.py --set heavy                     the downloaded heavy corpus (bench/corpus)
  bench/run.py --compare bench/baseline.json out/bench/latest.json
  bench/run.py --list                          suites and documents

Needs: cargo build --profile perf -p reader-desktop -p reader-cli -p reader-bench, and the corpus
(scripts/fetch-corpus.sh; bench/corpus/fetch.sh for --set heavy). Python 3.11+, standard library only.
"""
import argparse, collections, ctypes, datetime, fcntl, json, math, mmap, os, random, re, shutil, signal, statistics
import subprocess, sys, tempfile, time, tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# The build measured: target/<BENCH_PROFILE> (perf by default; release when only release binaries exist).
PROFILE = os.environ.get("BENCH_PROFILE", "perf")
TARGET = ROOT / "target" / PROFILE
LOCK = Path("/tmp/reader-bench.lock")
# The lock's old name, from before the rename: treated as held while its owner lives. Remove once
# every agent has switched (27 November 2026).
OLD_LOCK = Path("/tmp/ossuary-bench.lock")
# When the lock was last released: the next hold waits for the machine to have been free this long.
LAST = Path("/tmp/reader-bench.last")
NAME = re.search(r'pub const NAME: &str = "(.*)";', (ROOT / "apps/desktop/src/brand.rs").read_text()).group(1)
ENV = re.search(r'pub const ENV_PREFIX: &str = "(.*)";', (ROOT / "apps/desktop/src/brand.rs").read_text()).group(1)  # READER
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
EXTRA_SUITES = ["readers", "engines", "memory_scenarios", "search_huge", "startup_cold", "open_cold", "diag", "pinch", "gpu_idle", "motion", "gpu_cache", "gpu_native", "gpu_ab"]
def _app(name, exe):
    """An installed app's executable, in /Applications or ~/Applications."""
    for base in (Path("/Applications"), Path.home() / "Applications"):
        if (base / name / "Contents/MacOS" / exe).exists():
            return base / name / "Contents/MacOS" / exe
    return Path("/Applications") / name / "Contents/MacOS" / exe


CHROME = _app("Google Chrome.app", "Google Chrome")
FIREFOX = _app("Firefox.app", "firefox")
BRAVE = _app("Brave Browser.app", "Brave Browser")
# The GPU renderer's build (origin/gpu with the bench hooks), for the CPU and GPU columns.
GPU_APP = Path(os.environ["BENCH_GPU_APP"]) if os.environ.get("BENCH_GPU_APP") else APP
# Extra environment for our app in the window suites (--app-env), e.g. READER_GPU=0.
APP_ENV = {}
PROFILES = Path(tempfile.gettempdir()) / "reader-bench-profiles"
FIREFOX_PREFS = """user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.aboutwelcome.enabled", false);
user_pref("startup.homepage_welcome_url", "");
user_pref("startup.homepage_welcome_url.additional", "");
user_pref("browser.startup.homepage_override.mstone", "ignore");
user_pref("browser.startup.page", 0);
user_pref("datareporting.policy.dataSubmissionEnabled", false);
user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);
user_pref("browser.tabs.warnOnClose", false);
user_pref("browser.sessionstore.resume_from_crash", false);
user_pref("app.update.auto", false);
user_pref("pdfjs.disabled", false);
"""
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
    st["gpu_util_pct"] = gpu_util()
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
    """Holds /tmp/reader-bench.lock while measuring (other agents pause heavy builds while it
    exists), for at most max_hold seconds at a time, then leaves the machine free for at least
    cooldown seconds (recorded in /tmp/reader-bench.last, so separate runs respect it too), and
    waits for an idle CPU before measuring. One hold spans as many suites as fit."""

    def __init__(self, enabled=True, min_idle=85.0, max_wait=300, max_hold=540, cooldown=600):
        self.enabled, self.min_idle, self.max_wait, self.max_hold, self.cooldown = enabled, min_idle, max_wait, max_hold, cooldown
        self.since = None
        self.windows = []

    def acquire(self, why):
        if not self.enabled or self.since is not None:
            return
        try:
            free_for = time.time() - float(LAST.read_text().strip())
        except (FileNotFoundError, ValueError):
            free_for = 1e9
        if free_for < self.cooldown:
            log(f"the machine has been free for {free_for:.0f} s; waiting {self.cooldown - free_for:.0f} s more before taking the lock")
            time.sleep(self.cooldown - free_for)
        daemons_quiet, bg, waited_bg = wait_for_daemons(self.max_wait)
        while True:
            try:
                old = json.loads(OLD_LOCK.read_text()).get("pid")
                os.kill(int(old), 0)
                log(f"old-name lock held by pid {old}; waiting")
                time.sleep(5)
                continue
            except (FileNotFoundError, ProcessLookupError, ValueError, json.JSONDecodeError, TypeError):
                pass
            try:
                fd = os.open(LOCK, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o644)
                break
            except FileExistsError:
                try:
                    owner = json.loads(LOCK.read_text()).get("pid")
                    if int(owner) == os.getpid():
                        # Ours (someone restored it under our pid): take it over, never wait on ourselves.
                        LOCK.unlink(missing_ok=True)
                        continue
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
        self.windows.append(dict(why=why, waited_s=round(time.time() - t0 + waited_bg, 1), idle_pct=idle, quiet=calm >= 2 and daemons_quiet,
                                 daemons_quiet=daemons_quiet, background=bg, load=[round(x, 2) for x in os.getloadavg()]))
        if not daemons_quiet:
            log(f"background daemons still busy after {self.max_wait} s: measuring anyway, results marked noisy")

    def release(self):
        if self.enabled and self.since is not None:
            try:
                if int(json.loads(LOCK.read_text()).get("pid", -1)) == os.getpid():
                    LOCK.unlink()
                    LAST.write_text(str(time.time()))
            except (FileNotFoundError, json.JSONDecodeError, ValueError, TypeError, AttributeError):
                pass
            self.since = None

    def checkpoint(self, why):
        """Between repetitions: hand the machine back for a while once the hold is long."""
        if self.enabled and self.since is not None and time.time() - self.since > self.max_hold:
            self.release()
            log(f"held the lock {self.max_hold}s; leaving the machine free for {self.cooldown}s")
            self.acquire(why)


QUIET = Quiet(enabled=False)

# Background daemons that skew measurements on a fresh Mac (photo analysis, Apple Intelligence
# model compilation, Spotlight): a metric is marked noisy when they used more than DAEMON_MAX %
# CPU (summed, 100 = one core) at any repetition behind it.
DAEMONS = re.compile(r"mediaanalysisd|ANECompilerService|photoanalysisd|mds_stores|mdworker|spotlightknowledged|"
                     r"softwareupdated|XProtect|backupd|corespotlightd|knowledge-agent|intelligenceplatformd|modelmanagerd")
OURS = re.compile(r"reader-desktop|reader-bench|" + re.escape(CLI_BIN) + r"|bench-tools|engine-bench|Google Chrome|firefox|plugin-container|"
                  r"Brave Browser|Preview|CGPDFService|node$|python3|/usr/bin/time|ps$|top$|vmmap|footprint")
DAEMON_MAX = 25.0
BG = []


def background():
    """The busiest processes that are not the benchmark's, and the daemons' summed CPU %."""
    top, daemons = [], 0.0
    for line in sh("ps -Ao pcpu=,comm=").splitlines():
        parts = line.strip().split(None, 1)
        if len(parts) != 2:
            continue
        try:
            pc = float(parts[0])
        except ValueError:
            continue
        name = parts[1]
        if pc < 2 or OURS.search(name):
            continue
        short = name.rsplit("/", 1)[-1]
        if DAEMONS.search(name):
            daemons += pc
        top.append((round(pc, 1), short))
    top.sort(reverse=True)
    return dict(daemons_pct=round(daemons, 1), top=top[:5])


def wait_for_daemons(max_wait):
    """Wait (without the lock) until the background daemons have been idle for two samples."""
    t0, calm, b = time.time(), 0, background()
    while time.time() - t0 < max_wait:
        b = background()
        calm = calm + 1 if b["daemons_pct"] <= DAEMON_MAX else 0
        if calm >= 2:
            return True, b, time.time() - t0
        log(f"background daemons busy: {b['daemons_pct']}% ({', '.join(f'{n} {p}%' for p, n in b['top'][:3])}); waiting")
        time.sleep(10)
    return False, b, time.time() - t0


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
    events = json_lines(out)
    spawn = next(e["at"] for e in events if e["event"] == "spawn")
    return events, spawn


def json_lines(text):
    """Every JSON object in text, also when two share a line (a writer interleaved them)."""
    dec, out = json.JSONDecoder(), []
    for line in text.splitlines():
        i = line.find("{")
        while i >= 0:
            try:
                obj, end = dec.raw_decode(line, i)
            except json.JSONDecodeError:
                break
            out.append(obj)
            i = line.find("{", end)
    return out


def app_env(dirs, frames=True):
    env = {**APP_ENV, "RUNE_DIRS_ROOT": str(dirs), f"{ENV}_TRACE": "1"}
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
        self.on_add = None
        self.bg = {}

    def add(self, suite, case, metric, samples, unit="ms", **extra):
        rec = dict(suite=suite, case=case, metric=metric, unit=unit, samples=[None if s is None else round(s, 3) for s in samples],
                   stats=summarize(samples), **{k: v for k, v in extra.items() if v is not None})
        # The background behind this metric's repetitions (since the previous metric of another case).
        key = (suite, case)
        if BG:
            self.bg[key] = list(BG)
            BG.clear()
        bg = self.bg.get(key, [])
        if bg:
            worst = max(bg, key=lambda b: b["daemons_pct"])
            rec["background"] = dict(max_daemons_pct=worst["daemons_pct"], top_at_worst=worst["top"], samples=len(bg))
            rec["noisy"] = worst["daemons_pct"] > DAEMON_MAX
        self.results.append(rec)
        s = rec["stats"]
        if s.get("n") and unit != "info":
            log(f"  {suite}/{case}/{metric}: median {s['median']} {unit} p95 {s['p95']} cv {s['cv']} (n={s['n']})")
        if self.on_add:
            self.on_add()
        return rec


def reps_loop(n, warmup, why):
    for i in range(warmup + n):
        QUIET.checkpoint(why)
        if i >= warmup:
            BG.append(background())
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
            R.add("cli", case, "wall_ms", xs, command="cli " + " ".join(c))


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
    for case in [c for c in ("paper", "map_usgs", "map_nps", "cad", "scan", "map_tisseo", "map_usgs_sim3267", "cad_hastings") if c in docs]:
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


# ---------------------------------------------------------------------------- other readers

def reader_cmd(reader, files):
    """How each reader is started on files, the window it is watched by, and the processes its
    memory and CPU are summed over (browsers: every child process; Preview: its render services)."""
    files = [str(Path(f).resolve()) for f in files]
    urls = ["file://" + f for f in files]
    if reader == "ours":
        return dict(cmd=[APP] + files, launch=[])
    if reader in ("ours_cpu", "ours_gpu") and GPU_APP.exists():
        return dict(cmd=[GPU_APP] + files, launch=[], env={f"{ENV}_GPU": "1" if reader == "ours_gpu" else "0"})
    if reader == "brave" and BRAVE.exists():
        prof = PROFILES / "brave"
        return dict(cmd=[BRAVE, f"--user-data-dir={prof}", "--no-first-run", "--no-default-browser-check", "--disable-sync",
                         "--disable-session-crashed-bubble", "--hide-crash-restore-bubble", "--window-size=1180,860", "--new-window"] + urls, launch=[])
    if reader == "preview":
        return dict(cmd=["/usr/bin/open", "-n", "-F", "-W", "-a", "Preview"] + files,
                    launch=["--window-owner", "Preview", "--also", "Preview", "--also", "CGPDFService", "--kill-also"])
    if reader == "chrome" and CHROME.exists():
        prof = PROFILES / "chrome"
        return dict(cmd=[CHROME, f"--user-data-dir={prof}", "--no-first-run", "--no-default-browser-check", "--disable-sync",
                         "--disable-session-crashed-bubble", "--hide-crash-restore-bubble", "--window-size=1180,860", "--new-window"] + urls, launch=[])
    if reader == "firefox" and FIREFOX.exists():
        # Through Launch Services, so Firefox is its own responsible process: started as our child
        # it inherits our privacy identity, which macOS 27 does not let create Firefox's data
        # folder, and it stops at a "profile missing" alert. A fresh profile per run with user.js,
        # plus the enterprise policies in the org.mozilla.firefox defaults domain
        # (bench/tools/firefox-policies.sh): no first run, welcome, default-browser check,
        # telemetry or updates.
        prof = PROFILES / f"firefox-{time.time_ns()}"
        prof.mkdir(parents=True, exist_ok=True)
        (prof / "user.js").write_text(FIREFOX_PREFS)
        app = FIREFOX.parent.parent.parent
        return dict(cmd=["/usr/bin/open", "-n", "-F", "-W", "-a", str(app), "--args", "-no-remote", "-profile", str(prof), "-width", "1180", "-height", "860"] + urls,
                    launch=["--window-owner", "Firefox", "--also", "firefox", "--also", "plugin-container", "--also", "Firefox GPU Helper", "--kill-also"])
    return None


def warm_vision(reader):
    """Vision prepares its text-recognition models on first use after the machine has been idle
    (12-25 s of CPU in our process on the M4, on either renderer): one launch of ours on the scan
    until Vision is ready, right before a measured run that recognises text (the ten tabs), so the
    preparation never lands in it."""
    path = ROOT / DOCS["scan"]["path"]
    rc = reader_cmd(reader, [path]) if reader.startswith("ours") and path.exists() else None
    if rc is None:
        return
    dirs = tempfile.mkdtemp(prefix="reader-dirs-")
    try:
        ev, spawn = launch(rc["cmd"], {**app_env(dirs, frames=False), **rc.get("env", {})}, timeout=40.0, until=["OCR: Vision ready"])
        ready = next((e["at"] - spawn for e in ev if e["event"] == "line" and "OCR: Vision ready" in e["text"]), None)
        log(f"  {reader}: Vision warmed up ({'ready at %.0f ms' % ready if ready is not None else 'not ready within 40 s'})")
    finally:
        shutil.rmtree(dirs, ignore_errors=True)


def run_reader(reader, files, seconds, env=None):
    rc = reader_cmd(reader, files)
    if rc is None:
        return None
    args = [str(LAUNCH), "--timeout", str(seconds), "--tree"] + rc["launch"] + ["--"] + [str(c) for c in rc["cmd"]]
    out = subprocess.run(args, env={**os.environ, **rc.get("env", {}), **(env or {})}, capture_output=True, text=True, timeout=seconds + 60).stdout
    ev = json_lines(out)
    spawn = next(e["at"] for e in ev if e["event"] == "spawn")
    tree = next((e for e in ev if e["event"] == "tree"), {})
    win = next((e["at"] - spawn for e in ev if e["event"] == "window"), None)
    return dict(window=win, settled=(tree.get("busy_until", spawn) - spawn) if tree else None, cpu_ms=tree.get("cpu_ms"),
                footprint=tree.get("footprint_mb"), peak=tree.get("peak_footprint_mb"), procs=sorted(set(tree.get("procs", []))),
                events=ev, spawn=spawn)


READERS = ["ours", "ours_cpu", "preview", "chrome", "firefox"]
READER_DOCS = ["paper", "book3120", "scan", "map_usgs", "map_nps", "cad", "arm_arm", "intel_sdm", "omnibus_2021", "uscode_t42",
               "map_tisseo", "map_usgs_sim3267", "cad_hastings", "codex_gigas", "cjk_whitepaper"]
TABS10 = ["arm_arm", "intel_sdm", "uscode_t42", "omnibus_2021", "map_tisseo", "map_usgs_sim3267", "cad_hastings", "britannica_32",
          "map_usgs", "scan"]


def suite_readers(R, docs, a, files):
    """App-level comparison: the same files in each reader, watched for the same time. What can be
    measured without screen recording or accessibility permissions: when the window is on screen,
    when the reader's processes stop using CPU (a proxy for "done drawing"), and physical
    footprint over all of its processes at the end and at the peak."""
    alldocs = {**DOCS, **heavy_docs()}
    readers = [r for r in (a.readers.split(",") if a.readers else READERS) if reader_cmd(r, ["/dev/null"]) is not None]
    names = [d for d in (a.docs.split(",") if a.docs else READER_DOCS) if d in alldocs and (ROOT / alldocs[d]["path"]).exists()]
    for reader in readers:
        # A first launch per reader: profiles made, caches warm (every reader gets this).
        run_reader(reader, [ROOT / alldocs[names[0]]["path"]], 8)
    # BENCH_TABS_ONLY=1: only the ten-tab scenario; BENCH_TABS=0: everything but it (runs in chunks).
    for name in ([] if os.environ.get("BENCH_TABS_ONLY") else names):
        d = alldocs[name]
        seconds = 10 if d["kind"] in ("map", "cad") or name in ("arm_arm", "codex_gigas") else 6
        for reader in readers:
            cols = {k: [] for k in ("window", "settled", "footprint", "peak")}
            procs = []
            for i, warm in reps_loop(max(3, a.reps // 3), 0, "readers"):
                dirs = tempfile.mkdtemp(prefix="reader-dirs-")
                r = run_reader(reader, [ROOT / d["path"]], seconds, env={"RUNE_DIRS_ROOT": dirs} if reader.startswith("ours") else None)
                shutil.rmtree(dirs, ignore_errors=True)
                for k in cols:
                    cols[k].append(r[k])
                procs = r["procs"]
            R.add("readers", f"{name}:{reader}", "window_on_screen_ms", cols["window"], reader=reader, doc=name)
            R.add("readers", f"{name}:{reader}", "cpu_settled_ms", cols["settled"], reader=reader, doc=name, observed_s=seconds)
            R.add("readers", f"{name}:{reader}", "footprint_end_mb", cols["footprint"], unit="MB", reader=reader, doc=name, procs=procs)
            R.add("readers", f"{name}:{reader}", "footprint_peak_mb", cols["peak"], unit="MB", reader=reader, doc=name)
    # Ten heavy documents at once.
    tabs = [ROOT / alldocs[t]["path"] for t in TABS10 if t in alldocs and (ROOT / alldocs[t]["path"]).exists()]
    if len(tabs) >= 5 and os.environ.get("BENCH_TABS", "1") != "0":
        for reader in readers:
            cols = {k: [] for k in ("footprint", "peak", "settled")}
            for i, warm in reps_loop(max(2, a.reps // 5), 0, "readers"):
                warm_vision(reader)
                dirs = tempfile.mkdtemp(prefix="reader-dirs-")
                r = run_reader(reader, tabs, 25, env={"RUNE_DIRS_ROOT": dirs} if reader.startswith("ours") else None)
                shutil.rmtree(dirs, ignore_errors=True)
                for k in cols:
                    cols[k].append(r[k])
            R.add("readers", f"tabs{len(tabs)}:{reader}", "footprint_end_mb", cols["footprint"], unit="MB", reader=reader, doc=f"tabs{len(tabs)}")
            R.add("readers", f"tabs{len(tabs)}:{reader}", "footprint_peak_mb", cols["peak"], unit="MB", reader=reader, doc=f"tabs{len(tabs)}")
            R.add("readers", f"tabs{len(tabs)}:{reader}", "cpu_settled_ms", cols["settled"], reader=reader, doc=f"tabs{len(tabs)}", observed_s=25)


# ---------------------------------------------------------------------------- memory scenarios, search on huge documents

def run_ours(files, seconds, script=None, until=(), extra_env=None):
    """Our app under the launcher with tracing and process-tree sampling: (lines with their ms since
    spawn, tree event, events)."""
    dirs = tempfile.mkdtemp(prefix="reader-dirs-")
    cmd = [APP] + (["--window-script", window_script(script, Path(dirs) / "script.json")] if script else []) + [str(f) for f in files]
    args = [str(LAUNCH), "--timeout", str(seconds), "--tree"]
    for u in until:
        args += ["--until", u]
    out = subprocess.run(args + ["--"] + [str(c) for c in cmd], env={**os.environ, **app_env(dirs, frames=False), **(extra_env or {})},
                         capture_output=True, text=True, timeout=seconds + 60).stdout
    shutil.rmtree(dirs, ignore_errors=True)
    ev = json_lines(out)
    spawn = next(e["at"] for e in ev if e["event"] == "spawn")
    lines = [(e["at"] - spawn, e["text"]) for e in ev if e["event"] == "line"]
    tree = next((e for e in ev if e["event"] == "tree"), {})
    return lines, tree, ev


def series_at(series, t):
    """Footprint (MB) at t ms since spawn, from the launcher's 100 ms series."""
    before = [f for at, f in series if at <= t]
    return before[-1] if before else None


def doc_path(name):
    d = {**DOCS, **heavy_docs()}.get(name)
    return (ROOT / d["path"]) if d and (ROOT / d["path"]).exists() else None


def page_count(path):
    j, _ = core(["open", path])
    return j.get("pages")


def suite_memory_scenarios(R, docs, a, files):
    reps = max(2, a.reps // 5)
    # Baseline: an empty window.
    empty = []
    for i, _ in reps_loop(reps, 0, "memory"):
        _, tree, _ = run_ours([], 3.0)
        empty.append(tree.get("footprint_mb"))
    R.add("memory_scenarios", "empty", "footprint_mb", empty, unit="MB")
    base = statistics.median([e for e in empty if e]) if any(empty) else 0

    # Memory against page count: open, settle, footprint at rest and the peak.
    curve = []
    for name in ["paper", "book500", "spec1310", "omnibus_2021", "book3120", "intel_sdm", "uscode_t42", "arm_arm", "gigabyte"]:
        path = doc_path(name)
        if not path:
            continue
        pages = page_count(path)
        rest, peak = [], []
        for i, _ in reps_loop(reps, 0, "memory"):
            _, tree, _ = run_ours([path], 5.0)
            rest.append(tree.get("footprint_mb"))
            peak.append(tree.get("peak_footprint_mb"))
        R.add("memory_scenarios", f"open:{name}", "footprint_rest_mb", rest, unit="MB", pages=pages)
        R.add("memory_scenarios", f"open:{name}", "footprint_peak_mb", peak, unit="MB", pages=pages)
        curve.append(dict(doc=name, pages=pages, rest=statistics.median([x for x in rest if x]), peak=statistics.median([x for x in peak if x])))

    # Scroll through long documents end to end (a wheel stream far faster than a hand, so the
    # whole document passes by in a minute), with the footprint against pages reached.
    for name in ["arm_arm", "uscode_t42", "intel_sdm"]:
        path = doc_path(name)
        if not path:
            continue
        pages = page_count(path)
        seconds = 75 if pages > 10000 else 45
        speed = pages * 1520 / (seconds - 8)  # pt/s: fit-width pages are ~1,500 pt tall here
        ev = [{"t": 3.0 + k / 120, "type": "wheel", "dx": 0, "dy": -speed / 120, "x": 600, "y": 450,
               "phase": "began" if k == 0 else "moved"} for k in range(int((seconds - 6) * 120))]
        lines, tree, _ = run_ours([path], seconds, script=ev)
        reached = [(t, int(m.group(1))) for t, l in lines for m in [re.search(r"at page (\d+)", l)] if m]
        series = tree.get("footprint_series", [])
        R.add("memory_scenarios", f"scroll:{name}", "footprint_peak_mb", [tree.get("peak_footprint_mb")], unit="MB", pages=pages,
              pages_reached=reached[-1][1] if reached else None)
        R.add("memory_scenarios", f"scroll:{name}", "footprint_end_mb", [tree.get("footprint_mb")], unit="MB")
        R.add("memory_scenarios", f"scroll:{name}", "curve", [0], unit="info",
              points=[[p, series_at(series, t)] for t, p in reached], series=series[::5])

    # Zoom in and out on the heaviest map, repeatedly.
    for name in ["map_usgs_sim3267", "map_tisseo", "map_usgs"]:
        path = doc_path(name)
        if not path:
            continue
        ev, t, ends = [], 4.0, []
        for cycle in range(3):
            for k in range(4):
                ev.append({"t": t, "type": "key", "name": "=", "cmd": True}); t += 1.5
            for k in range(4):
                ev.append({"t": t, "type": "key", "name": "-", "cmd": True}); t += 1.5
            ends.append(t * 1000)
        lines, tree, _ = run_ours([path], t + 3, script=ev)
        series = tree.get("footprint_series", [])
        at_ends = [series_at(series, e) for e in ends]
        R.add("memory_scenarios", f"zoomloop:{name}", "footprint_peak_mb", [tree.get("peak_footprint_mb")], unit="MB")
        R.add("memory_scenarios", f"zoomloop:{name}", "footprint_after_each_cycle_mb", at_ends, unit="MB")
        R.add("memory_scenarios", f"zoomloop:{name}", "growth_cycle1_to_3_mb",
              [at_ends[-1] - at_ends[0] if None not in at_ends[:1] + at_ends[-1:] else None], unit="MB")
        break

    # Ten heavy documents in tabs, switch through them, close them all.
    tabs = [doc_path(t) for t in TABS10 if doc_path(t)]
    if len(tabs) >= 5:
        n = len(tabs)
        ev = [{"t": 9.0 + 0.6 * k, "type": "key", "name": "Tab", "ctrl": True} for k in range(2 * n)]
        t_switch = 9.0 + 0.6 * 2 * n
        ev += [{"t": t_switch + 1.0 + 0.4 * k, "type": "key", "name": "w", "cmd": True} for k in range(n)]
        t_closed = t_switch + 1.0 + 0.4 * n
        cols = collections.defaultdict(list)
        for i, _ in reps_loop(reps, 0, "memory"):
            lines, tree, _ = run_ours(tabs, t_closed + 6, script=ev)
            series = tree.get("footprint_series", [])
            closed = [l for _, l in lines if "tab closed, 0 open" in l]
            cols["open"].append(series_at(series, 8800))
            cols["switching"].append(max([f for at, f in series if 9000 <= at <= t_switch * 1000] or [None]) if series else None)
            cols["closed"].append(series_at(series, (t_closed + 5) * 1000))
            cols["peak"].append(tree.get("peak_footprint_mb"))
            cols["all_closed"].append(1 if closed else 0)
        R.add("memory_scenarios", f"tabs{n}", "footprint_after_open_mb", cols["open"], unit="MB")
        R.add("memory_scenarios", f"tabs{n}", "footprint_while_switching_mb", cols["switching"], unit="MB")
        R.add("memory_scenarios", f"tabs{n}", "footprint_peak_mb", cols["peak"], unit="MB")
        R.add("memory_scenarios", f"tabs{n}", "footprint_after_close_all_mb", cols["closed"], unit="MB", closed_all=cols["all_closed"])
        R.add("memory_scenarios", f"tabs{n}", "retained_after_close_all_mb", [c - base if c else None for c in cols["closed"]], unit="MB")
    plot_memory(curve, R)


def plot_memory(curve, R):
    """docs/img/memory-vs-pages.svg: footprint at rest and at the peak against page count (log)."""
    pts = [c for c in curve if c.get("pages")]
    if len(pts) < 2:
        return
    W, H, L, B = 640, 360, 60, 40
    xs = [math.log10(c["pages"]) for c in pts]
    ymax = max(max(c["peak"] for c in pts), 100) * 1.1
    x = lambda v: L + (v - math.floor(min(xs))) / (math.ceil(max(xs)) - math.floor(min(xs))) * (W - L - 20)
    y = lambda v: H - B - v / ymax * (H - B - 20)
    svg = [f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" font-family="sans-serif" font-size="11">',
           f'<rect width="{W}" height="{H}" fill="white"/>',
           f'<text x="{W / 2}" y="14" text-anchor="middle">Physical footprint against page count (app, after opening)</text>']
    for e in range(math.floor(min(xs)), math.ceil(max(xs)) + 1):
        svg.append(f'<line x1="{x(e)}" y1="{H - B}" x2="{x(e)}" y2="20" stroke="#eee"/><text x="{x(e)}" y="{H - B + 14}" text-anchor="middle">{10 ** e:,}</text>')
    for v in range(0, int(ymax) + 1, 200):
        svg.append(f'<line x1="{L}" y1="{y(v)}" x2="{W - 20}" y2="{y(v)}" stroke="#eee"/><text x="{L - 6}" y="{y(v) + 4}" text-anchor="end">{v}</text>')
    for key, colour in (("rest", "#1f77b4"), ("peak", "#d62728")):
        path = " ".join(f"{'M' if i == 0 else 'L'}{x(math.log10(c['pages'])):.1f},{y(c[key]):.1f}" for i, c in enumerate(sorted(pts, key=lambda c: c["pages"])))
        svg.append(f'<path d="{path}" fill="none" stroke="{colour}" stroke-width="2"/>')
        for c in pts:
            svg.append(f'<circle cx="{x(math.log10(c["pages"])):.1f}" cy="{y(c[key]):.1f}" r="3" fill="{colour}"><title>{c["doc"]}: {c[key]:.0f} MB</title></circle>')
    svg += [f'<text x="{W - 150}" y="40" fill="#1f77b4">at rest</text>', f'<text x="{W - 150}" y="56" fill="#d62728">peak</text>',
            f'<text x="{W / 2}" y="{H - 8}" text-anchor="middle">pages (log scale)</text>',
            f'<text x="14" y="{H / 2}" transform="rotate(-90 14 {H / 2})" text-anchor="middle">MB</text>', "</svg>"]
    (ROOT / "docs/img").mkdir(parents=True, exist_ok=True)
    (ROOT / "docs/img/memory-vs-pages.svg").write_text("\n".join(svg))
    R.add("memory_scenarios", "curve", "points", [0], unit="info", points=pts)


SEARCH_DOCS = ["omnibus_2021", "book3120", "intel_sdm", "uscode_t42", "arm_arm"]


def suite_search_huge(R, docs, a, files):
    """Search on 2,000-17,000-page documents: core (cold file and warm), per keystroke, the CLI,
    the app (go to the middle, type the query), PDFKit and pdf.js on the same files."""
    alldocs = {**DOCS, **heavy_docs()}
    names = [d for d in SEARCH_DOCS if doc_path(d) and alldocs[d].get("query")]
    pdfjs = dict(PDFJS_DIST=str(TOOLS / "pdfjs/node_modules/pdfjs-dist"))
    reps = max(3, a.reps // 3)
    for name in names:
        d, path = alldocs[name], doc_path(name)
        q = d["query"]
        pages = page_count(path)
        mid = pages // 2
        for mode in ("cold", "warm"):
            cols = collections.defaultdict(list)
            for i, warm in reps_loop(reps, 1 if mode == "warm" else 0, "search"):
                p = cold_copy(path, files.tmp) if mode == "cold" else path
                j, _, f = timed([CORE, "find", p, q, mid + 1], timeout=600)
                if mode == "cold":
                    Path(p).unlink(missing_ok=True)
                if warm or "error" in j:
                    continue
                # The index searches outward from the start page: its first hit is the first from the middle.
                j["first_hit_from_ms"] = j.get("first_hit_ms")
                for k in ("ms", "first_hit_ms", "first_hit_from_ms", "warm_ms", "footprint_peak_mb", "pages_extracted"):
                    cols[k].append(j.get(k))
                cols["process_footprint"].append(f)
            tag = f"{name}:ours"
            R.add("search_huge", tag, f"{mode}_whole_ms", cols["ms"], pages=pages, query=q, reader="ours", doc=name)
            R.add("search_huge", tag, f"{mode}_first_hit_ms", cols["first_hit_ms"], reader="ours", doc=name)
            R.add("search_huge", tag, f"{mode}_first_hit_from_middle_ms", cols["first_hit_from_ms"], reader="ours", doc=name, from_page=mid + 1)
            R.add("search_huge", tag, f"{mode}_again_same_process_ms", cols["warm_ms"], reader="ours", doc=name)
            R.add("search_huge", tag, f"{mode}_peak_footprint_mb", cols["process_footprint"], unit="MB", reader="ours", doc=name)
        # Typing: every prefix is a new whole-document search, as the find field does.
        # Typing through the index: on a just-opened document (the first key extracts what it must)
        # and once the document is indexed.
        j, _, f = timed([CORE, "findtype", path, q, mid + 1], timeout=900)
        for phase in ("cold", "warm"):
            ks = j.get(phase, [])
            R.add("search_huge", f"{name}:ours", f"per_keystroke_{phase}_ms", [k["ms"] for k in ks], reader="ours", doc=name, prefixes=[k["query"] for k in ks])
            R.add("search_huge", f"{name}:ours", f"per_keystroke_{phase}_first_hit_ms", [k["first_hit_ms"] for k in ks], reader="ours", doc=name)
            R.add("search_huge", f"{name}:ours", f"first_keystroke_{phase}_ms", [ks[0]["ms"]] if ks else [], reader="ours", doc=name)
        R.add("search_huge", f"{name}:ours", "typing_peak_footprint_mb", [f], unit="MB", reader="ours", doc=name)
        # The CLI (parallel per page).
        xs = []
        for i, warm in reps_loop(reps, 1, "search"):
            t = time.perf_counter()
            subprocess.run([str(CLI), "search", str(path), q, "--json"], capture_output=True, timeout=600)
            if not warm:
                xs.append((time.perf_counter() - t) * 1000)
        R.add("search_huge", f"{name}:cli", "warm_whole_ms", xs, reader="cli", doc=name)
        # The app: go to the middle page, open find, type the query a key every 250 ms.
        script = [{"t": 3.0, "type": "key", "name": "g", "cmd": True, "alt": True},
                  {"t": 3.3, "type": "type", "text": str(mid + 1), "every": 0.03},
                  {"t": 3.8, "type": "key", "name": "Enter"},
                  {"t": 4.3, "type": "key", "name": "f", "cmd": True},
                  {"t": 4.6, "type": "type", "text": q, "every": 0.25}]
        budget = 8 + len(q) * 0.25 + pages * 0.0012 * 2
        cols = collections.defaultdict(list)
        for i, warm in reps_loop(max(2, reps - 1), 0, "search"):
            lines, tree, _ = run_ours([path], budget, script=script, until=[f'search done "{q}"'])
            per = parse_app_search(lines)
            series = tree.get("footprint_series", [])
            if per:
                full = [p for p in per if p["query"] == q]
                if full and full[-1].get("done") is not None:
                    cols["full_done"].append(full[-1]["done"] - full[-1]["start"])
                if full and full[-1].get("near") is not None:
                    cols["full_near"].append(full[-1]["near"] - full[-1]["start"])
                firsts = [p["first"] - p["start"] for p in per if p.get("first") is not None]
                cols["key_first"] += firsts
                t0 = per[0]["start"]
                before = series_at(series, t0)
                during = max([f for at, f in series if at >= t0] or [None]) if series else None
                cols["search_mem"].append(during - before if before and during else None)
        R.add("search_huge", f"{name}:app", "full_query_done_ms", cols["full_done"], reader="ours_app", doc=name)
        R.add("search_huge", f"{name}:app", "full_query_first_hit_from_current_ms", cols["full_near"], reader="ours_app", doc=name)
        R.add("search_huge", f"{name}:app", "keystroke_to_first_hit_ms", cols["key_first"], reader="ours_app", doc=name)
        R.add("search_huge", f"{name}:app", "search_memory_growth_mb", cols["search_mem"], unit="MB", reader="ours_app", doc=name)
        # PDFKit (Preview) and pdf.js (Firefox) on the same file and query.
        for eng, cmd, env in (("pdfkit", [TOOLS / "pdfkit", "search", path, q, mid + 1], None),
                              ("pdfjs", ["node", ROOT / "bench/tools/pdfjs.mjs", "search", path, q, mid + 1], pdfjs)):
            cols = collections.defaultdict(list)
            for i, warm in reps_loop(2, 0, "search"):
                j, _, f = timed(cmd, timeout=900, env=env)
                for k in ("ms", "first_hit_ms", "first_hit_from_ms", "warm_ms"):
                    cols[k].append(j.get(k))
                cols["fp"].append(f)
            R.add("search_huge", f"{name}:{eng}", "warm_whole_ms", cols["ms"], reader=eng, doc=name)
            R.add("search_huge", f"{name}:{eng}", "warm_first_hit_ms", cols["first_hit_ms"], reader=eng, doc=name)
            if any(cols["warm_ms"]):
                R.add("search_huge", f"{name}:{eng}", "warm_again_same_process_ms", cols["warm_ms"], reader=eng, doc=name)
            R.add("search_huge", f"{name}:{eng}", "warm_peak_footprint_mb", cols["fp"], unit="MB", reader=eng, doc=name)


def parse_app_search(lines):
    """Per query typed: started, first hit, first hit from the current page, done (process age, ms)."""
    per = []
    for _, l in lines:
        m = TRACE_RE.search(l)
        if not m:
            continue
        t, what = float(m.group(1)), m.group(2)
        if (s := re.match(r'search started "(.*)" from page (\d+)', what)):
            per.append(dict(query=s.group(1), start=t, first=None, near=None, done=None))
        elif per and what.startswith("search first hit from page"):
            per[-1]["near"] = per[-1]["near"] or t
        elif per and what.startswith("search first hit on page"):
            per[-1]["first"] = per[-1]["first"] or t
        elif per and re.match(r'search (done|stopped) "', what):
            q = re.match(r'search (?:done|stopped) "(.*)":', what)
            for p in reversed(per):
                if q and p["query"] == q.group(1) and p["done"] is None:
                    p["done"] = t if what.startswith("search done") else None
                    p["stopped"] = what.startswith("search stopped")
                    break
    return per


# ---------------------------------------------------------------------------- cold variants, diagnostics

COLD_DOCS = ["paper", "spec1310", "book3120", "map_usgs", "arm_arm", "intel_sdm"]


def _cold(suite_fn, name, R, a):
    cold = Files("cold")
    sub = {k: v for k, v in {**DOCS, **heavy_docs()}.items() if k in COLD_DOCS and (ROOT / v["path"]).exists()}
    inner = Recorder()
    try:
        suite_fn(inner, sub, a, cold)
    finally:
        shutil.rmtree(cold.tmp, ignore_errors=True)
    for r in inner.results:
        r["suite"] = name
        r["cold_resident_share"] = round(statistics.fmean(cold.residency), 4) if cold.residency else None
        R.results.append(r)
    if R.on_add:
        R.on_add()


def suite_startup_cold(R, docs, a, files):
    """Launches on fresh F_NOCACHE copies of the files (none of them in the page cache)."""
    _cold(suite_startup, "startup_cold", R, a)


def suite_open_cold(R, docs, a, files):
    _cold(suite_open, "open_cold", R, a)


def suite_diag(R, docs, a, files):
    """Evidence for the bottlenecks, kept in out/bench/diag/: frame logs of real scrolls, a Time
    Profiler trace of a launch and of the slowest core paths, and what the footprint is made of."""
    D = ROOT / "out/bench/diag"
    D.mkdir(parents=True, exist_ok=True)
    sc = window_script(scroll_events(1.5, 2.0, 4200), D / "scroll.json")
    for name in ("spec1310", "book3120"):
        dirs = tempfile.mkdtemp(prefix="reader-dirs-")
        env = app_env(dirs)
        launch([APP, "--window-script", sc, ROOT / DOCS[name]["path"]], env, timeout=6.5, until=["rune-script-done"])
        shutil.copy(Path(dirs) / "frames.jsonl", D / f"frames-{name}.jsonl")
        shutil.rmtree(dirs, ignore_errors=True)

    def profile(out, cmd, env=None, limit=None):
        trace = D / f"{out}.trace"
        shutil.rmtree(trace, ignore_errors=True)
        args = ["xcrun", "xctrace", "record", "--quiet", "--template", "Time Profiler", "--output", str(trace)]
        if limit:
            args += ["--time-limit", limit]
        subprocess.run(args + ["--launch", "--"] + [str(c) for c in cmd], capture_output=True, env={**os.environ, **(env or {})}, timeout=300)
        for extra, suffix in (([], ""), (["--thread", "main", "--to", "400"], "-main")):
            top = subprocess.run(["python3", ROOT / "bench/tools/xctrace_top.py", trace, "--top", "40"] + extra, capture_output=True, text=True).stdout
            (D / f"{out}{suffix}-top.txt").write_text(top)

    dirs = tempfile.mkdtemp(prefix="reader-dirs-")
    profile("launch", [APP, ROOT / DOCS["paper"]["path"]], {"RUNE_DIRS_ROOT": dirs}, limit="3s")
    for out, cmd in (("tisseo", [CORE, "render", doc_path("map_tisseo"), 0, 0.34]),
                     ("sim3267", [CORE, "render", doc_path("map_usgs_sim3267"), 0, 0.34]),
                     ("search", [CORE, "search", ROOT / DOCS["book3120"]["path"], "vacuum"]),
                     ("open-arm", [CORE, "open", doc_path("arm_arm")])):
        if all(c is not None for c in cmd):
            profile(out, cmd)
    for name, path in (("paper", ROOT / DOCS["paper"]["path"]), ("codex", doc_path("codex_gigas")), ("book3120", ROOT / DOCS["book3120"]["path"])):
        if not path:
            continue
        d = tempfile.mkdtemp(prefix="reader-dirs-")
        proc = subprocess.Popen([str(APP), str(path)], env={**os.environ, "RUNE_DIRS_ROOT": d}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(5)
        (D / f"vmmap-{name}.txt").write_text(sh(f"vmmap --summary {proc.pid}", 30))
        proc.terminate(); proc.wait()
    tabs = [ROOT / DOCS[c]["path"] for c in ("paper", "book500", "spec1310", "map_usgs", "scan", "cad")]
    d = tempfile.mkdtemp(prefix="reader-dirs-")
    sc = window_script([{"t": 3.0 + 0.3 * k, "type": "key", "name": "w", "cmd": True} for k in range(len(tabs))], D / "close.json")
    proc = subprocess.Popen([str(APP), "--window-script", str(sc)] + [str(t) for t in tabs], env={**os.environ, "RUNE_DIRS_ROOT": d, f"{ENV}_TRACE": "1"},
                            stdout=subprocess.DEVNULL, stderr=open(D / "close-trace.txt", "w"))
    time.sleep(2.8)
    (D / "vmmap-6tabs-open.txt").write_text(sh(f"vmmap --summary {proc.pid}", 30))
    time.sleep(5)
    (D / "vmmap-6tabs-closed.txt").write_text(sh(f"vmmap --summary {proc.pid}", 30))
    proc.terminate(); proc.wait()
    R.add("diag", "files", "written", [0], unit="info", dir=str(D))


# ---------------------------------------------------------------------------- GPU renderer: pinch, GPU use

def pinch_script(path, factor=3.0, seconds=1.5):
    """The GPU agent's pinch (crates/render-gpu/scripts/pinch.py): 120 Hz magnify about the middle."""
    n = int(seconds * 120)
    d = factor ** (1.0 / n) - 1.0
    ev = [{"t": 0.5 + i / 120.0, "type": "magnify", "delta": 0.0 if i == n else d, "x": 590, "y": 430,
           "phase": "began" if i == 0 else ("ended" if i == n else "moved")} for i in range(n + 1)]
    return window_script(ev, path)


def suite_pinch(R, docs, a, files):
    """Headless pinch zoom (Rune --script, 420 frames at 120 fps, renders not awaited): frame CPU
    as Rune reports it. Run with --app-env READER_GPU=0 and =1 for the two renderers."""
    for case in [c for c in ("paper", "map_usgs", "map_nps", "cad", "map_tisseo") if c in docs]:
        cols = collections.defaultdict(list)
        for i, warm in reps_loop(max(3, a.reps // 3), 1, "pinch"):
            dirs = tempfile.mkdtemp(prefix="reader-dirs-")
            sc = pinch_script(Path(dirs) / "pinch.json")
            env = {**os.environ, **APP_ENV, "RUNE_DIRS_ROOT": dirs, f"{ENV}_BENCH": "1"}
            p = subprocess.run([str(APP), "--script", str(sc), "--frames", "420", "--fps", "120", "--size", "1180x860", "--scale", "2",
                                str(ROOT / docs[case]["path"])], env=env, capture_output=True, text=True, timeout=180)
            shutil.rmtree(dirs, ignore_errors=True)
            m = re.search(r"frame cpu mean ([\d.]+) ms p50 ([\d.]+) p95 ([\d.]+) max ([\d.]+)", p.stdout + p.stderr)
            if warm or not m:
                if not m and not warm:
                    log(f"  pinch {case}: no frame line: {(p.stdout + p.stderr)[-200:]}")
                continue
            for k, v in zip(("mean", "p50", "p95", "max"), m.groups()):
                cols[k].append(float(v))
        for k in ("mean", "p50", "p95", "max"):
            R.add("pinch", case, f"frame_cpu_{k}_ms", cols[k])


def gpu_util():
    """The GPU's device utilisation now (%, system-wide, from IOAccelerator; no root needed)."""
    m = re.search(r'"Device Utilization %"=(\d+)', sh("ioreg -r -d 1 -w 0 -c IOAccelerator"))
    return int(m.group(1)) if m else None


def suite_gpu_idle(R, docs, a, files):
    """GPU use while our window sits idle on a document, and while it scrolls: the GPU's device
    utilisation sampled every 100 ms (system-wide; the bench machine runs nothing else)."""
    for case in [c for c in ("spec1310", "map_usgs", "paper") if c in docs]:
        idle, scroll, base = [], [], []
        for i, warm in reps_loop(max(3, a.reps // 4), 0, "gpu"):
            for _ in range(10):
                base.append(gpu_util())
                time.sleep(0.1)
            dirs = tempfile.mkdtemp(prefix="reader-dirs-")
            sc = window_script(scroll_events(6.0, 2.0, 4200), Path(dirs) / "s.json")
            proc = subprocess.Popen([str(APP), "--window-script", str(sc), str(ROOT / docs[case]["path"])],
                                    env={**os.environ, **APP_ENV, "RUNE_DIRS_ROOT": dirs}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            t0 = time.time()
            while time.time() - t0 < 8.2:
                t = time.time() - t0
                u = gpu_util()
                if 3.0 <= t < 5.8:
                    idle.append(u)
                elif 6.1 <= t < 7.9:
                    scroll.append(u)
                time.sleep(0.1)
            proc.terminate(); proc.wait()
            shutil.rmtree(dirs, ignore_errors=True)
        R.add("gpu_idle", case, "gpu_util_baseline_pct", base, unit="%")
        R.add("gpu_idle", case, "gpu_util_idle_pct", idle, unit="%")
        R.add("gpu_idle", case, "gpu_util_scroll_pct", scroll, unit="%")


# ---------------------------------------------------------------------------- scroll and zoom in other readers

MOTION_READERS = ["ours", "ours_cpu", "chrome", "firefox"]
MOTION = dict(scroll=["spec1310", "book3120", "map_usgs"], zoom=["paper", "map_usgs", "cad"])


def suite_motion(R, docs, a, files):
    """Scrolling and zoom in real windows, ours and other readers alike, observed from outside
    (bench/tools/observe.swift, ScreenCaptureKit: needs Screen Recording) and driven through each
    app's own channel (bench/tools/drive.mjs: our window script, Chrome's DevTools protocol,
    Firefox's WebDriver BiDi; no system-wide input). Preview has no such channel and is left out."""
    obs = TOOLS / "observe"
    if not obs.exists():
        log("motion: no target/bench-tools/observe (swiftc -O bench/tools/observe.swift -o target/bench-tools/observe)")
        return
    readers = [r for r in (a.readers.split(",") if a.readers else MOTION_READERS)]
    base_env = {**os.environ, "BENCH_OBSERVE": str(obs), "BENCH_CHROME": str(CHROME), "BENCH_FIREFOX_APP": str(FIREFOX.parent.parent.parent),
                "BENCH_FIREFOX_PREFS": FIREFOX_PREFS}
    for mode, names in MOTION.items():
        for name in [n for n in names if n in DOCS or n in heavy_docs()]:
            path = ROOT / {**DOCS, **heavy_docs()}[name]["path"]
            for reader in readers:
                env = dict(base_env)
                if reader == "ours":
                    env["BENCH_APP"] = str(APP)
                elif reader in ("ours_gpu", "ours_cpu"):
                    if not GPU_APP.exists():
                        continue
                    env["BENCH_APP"] = str(GPU_APP)
                    env[f"{ENV}_GPU"] = "1" if reader == "ours_gpu" else "0"
                elif reader == "chrome" and not CHROME.exists() or reader == "firefox" and not FIREFOX.exists():
                    continue
                drv = "ours" if reader.startswith("ours") else reader
                cols, unsettled, errors = collections.defaultdict(list), 0, []
                for i, warm in reps_loop(max(3, a.reps // 3), 0, "motion"):
                    p = subprocess.run(["node", str(ROOT / "bench/tools/drive.mjs"), drv, mode, str(path)], env=env, capture_output=True, text=True, timeout=180)
                    m = json.loads(subprocess.run([sys.executable, str(ROOT / "bench/tools/motion.py"), "/dev/stdin"], input=p.stdout,
                                                  capture_output=True, text=True).stdout or "{}")
                    if "error" in m or not m:
                        errors.append(m.get("error", "no output")[:120])
                        continue
                    if not m.get("settled_before_input"):
                        unsettled += 1
                        continue
                    for k, v in m.items():
                        if isinstance(v, (int, float)) and not isinstance(v, bool):
                            cols[k].append(v)
                    for k in [k for k in m if k.endswith("_settled_ms") and k.startswith("zoom")]:
                        cols["zoom_settled_ms"].append(m[k])
                    for k in [k for k in m if k.endswith("_first_change_ms") and k.startswith("zoom") and m[k] is not None]:
                        cols["zoom_first_change_ms"].append(m[k])
                extra = dict(reader=reader, doc=name, unsettled_runs=unsettled, errors=errors or None)
                if mode == "scroll":
                    R.add("motion", f"{name}:{reader}", "scroll_new_frame_share", cols["scroll_new_frame_share"], unit="share", **extra)
                    R.add("motion", f"{name}:{reader}", "scroll_missed_refreshes", cols["scroll_missed_refreshes"], unit="frames", **extra)
                    R.add("motion", f"{name}:{reader}", "scroll_longest_stall_ms", cols["scroll_longest_stall_ms"], **extra)
                    R.add("motion", f"{name}:{reader}", "scroll_settle_ms", cols["scroll_settle_ms"], **extra)
                else:
                    R.add("motion", f"{name}:{reader}", "zoom_first_change_ms", cols["zoom_first_change_ms"], **extra)
                    R.add("motion", f"{name}:{reader}", "zoom_settled_ms", cols["zoom_settled_ms"], **extra)


# ---------------------------------------------------------------------------- GPU renderer: first run against cached run

GPU_DOCS = ["paper", "spec1310", "map_usgs", "map_nps", "cad"]


def suite_gpu_cache(R, docs, a, files):
    """The app launched twice on the same fresh app folder: the first launch has no
    compiled pipelines (CPU tiles while they compile in the background, then one switch), the
    second finds them cached. Read from the app's own trace: first page visible (process age),
    when the first GPU page was drawn, the background compile, the renderer. READER_GPU=0 for
    the CPU path, the same way."""
    if not GPU_APP.exists():
        log("gpu_cache: no GPU build (BENCH_GPU_APP)")
        return
    for name in [n for n in GPU_DOCS if n in DOCS]:
        path = ROOT / DOCS[name]["path"]
        for gpu in ("1", "0"):
            cols = collections.defaultdict(list)
            info = {}
            for i, warm in reps_loop(max(3, a.reps // 3), 0, "gpu_cache"):
                d = tempfile.mkdtemp(prefix="reader-dirs-")
                for run in ("first", "cached"):
                    env = {"RUNE_DIRS_ROOT": d, f"{ENV}_GPU": gpu, f"{ENV}_TRACE": "1"}
                    ev, spawn = launch([GPU_APP, path], env, timeout=5.0, until=["first page visible"] + (["gpu: 1 page", "page(s) at"] if gpu == "1" else []))
                    text = [(e["at"] - spawn, e["text"]) for e in ev if e["event"] == "line"]
                    win = next((e["at"] - spawn for e in ev if e["event"] == "window"), None)
                    fp = next((float(m.group(1)) for _, t in text for m in [re.search(r"first page visible .* process age ([\d.]+)", t)] if m), None)
                    gp = next((float(m.group(1)) for _, t in text for m in [re.search(r"trace:\s+([\d.]+) ms gpu: \d+ page\(s\)", t)] if m), None)
                    comp = next((float(m.group(1)) for _, t in text for m in [re.search(r"compiled in the background in ([\d.]+) ms", t)] if m), None)
                    rend = next((t.split("gpu: ", 1)[1] for _, t in text if "gpu: renderer on" in t), None)
                    unavailable = any("GPU page renderer unavailable" in t for _, t in text)
                    cols[f"{run}_first_page_age_ms"].append(fp)
                    cols[f"{run}_window_on_screen_ms"].append(win)
                    if gpu == "1":
                        cols[f"{run}_first_gpu_page_age_ms"].append(gp)
                        cols[f"{run}_background_compile_ms"].append(comp)
                    info[run] = dict(renderer=rend, unavailable=unavailable)
                shutil.rmtree(d, ignore_errors=True)
            case = f"{name}:{'gpu' if gpu == '1' else 'cpu'}"
            for k, xs in cols.items():
                if any(x is not None for x in xs):
                    R.add("gpu_cache", case, k, xs, info=info)


def suite_gpu_native(R, docs, a, files):
    """The GPU agent's own measures on the bench machine: zoom frames against the CPU's time to
    sharp (gpu_bench zoom --native --view 3024x1964) and the fidelity sweep with --native. Raw
    output is kept in out/bench/gpu/."""
    exe = Path(os.environ.get("BENCH_GPU_BENCH", ROOT / "target/release-gpu/examples/gpu_bench"))
    if not exe.exists():
        log("gpu_native: no gpu_bench")
        return
    out = ROOT / "out/bench/gpu"
    out.mkdir(parents=True, exist_ok=True)
    for name in ("paper", "map_usgs", "map_nps", "cad"):
        path = ROOT / DOCS[name]["path"]
        for i, warm in reps_loop(3, 0, "gpu_native"):
            p = subprocess.run([str(exe), "zoom", "--native", "--view", "3024x1964", str(path)], capture_output=True, text=True, timeout=300)
            (out / f"zoom-{name}-{i}.txt").write_text(p.stdout + p.stderr)
    script = ROOT / "crates/render-gpu/scripts/fidelity.sh"
    if script.exists():
        rel = ROOT / "target/release"
        if not rel.exists():
            rel.symlink_to(exe.parent.parent)
        subprocess.run(["bash", str(script), str(out / "fidelity-native.jsonl")], cwd=ROOT, env={**os.environ, "GPU_BENCH_FLAGS": "--native"}, timeout=3600)
        rows = [json.loads(l) for l in (out / "fidelity-native.jsonl").read_text().splitlines() if l.strip()]
        ok = [r for r in rows if "ssim" in r]
        R.add("gpu_native", "fidelity", "ssim", [r["ssim"] for r in ok], unit="ssim", pages=len(rows), errors=len(rows) - len(ok),
              fallbacks=sum(1 for r in ok if r.get("fallback")))
        for key in ("cpu_ms", "gpu_ms", "gpu_first_ms", "list_and_encode_ms"):
            R.add("gpu_native", "fidelity", key, [r[key] for r in ok if key in r])
    R.add("gpu_native", "files", "written", [0], unit="info", dir=str(out))


# ---------------------------------------------------------------------------- GPU against CPU: the GPU agent's first-page script

def suite_gpu_ab(R, docs, a, files):
    """The GPU agent's first-page A/B (BENCH_GPU_AB, default ~/oss-gpu/ab.sh, with its own build
    beside it): per file, a first run on a fresh app folder, then five cached runs each with GPU
    pages and with CPU tiles, read from the app's trace (first image and view sharp as process
    age, the pipeline build and the switch to the GPU). The script takes no lock; this suite runs
    it inside a hold of the bench lock."""
    script = Path(os.environ.get("BENCH_GPU_AB", Path.home() / "oss-gpu" / "ab.sh"))
    # Which build the script runs (its folder's reader-desktop), kept in the case names.
    build = os.environ.get("BENCH_GPU_AB_LABEL", script.parent.name)
    if not script.exists():
        log(f"gpu_ab: no {script}")
        return
    rows = collections.defaultdict(lambda: collections.defaultdict(list))
    extra = collections.defaultdict(list)
    for i, warm in reps_loop(max(1, a.reps // 9), 0, "gpu_ab"):
        # The script takes no lock of its own; BENCH_LOCK_HOLDER tells it (and anyone checking) who holds ours.
        out = subprocess.run(["bash", str(script)], capture_output=True, text=True, timeout=1800,
                             env={**os.environ, "BENCH_LOCK_HOLDER": str(os.getpid())}).stdout
        for line in out.splitlines():
            m = re.match(r"(\S+) (first-run|cached) gpu=(\d): first image ([\d.]*), view sharp ([\d.]*)(.*)", line)
            if not m:
                continue
            name, label, gpu, fp, vs, rest = m.groups()
            case = f"{name} [{build}]:{'gpu' if gpu == '1' else 'cpu'}:{label}"
            rows[case]["first_image_age_ms"].append(float(fp) if fp else None)
            rows[case]["view_sharp_age_ms"].append(float(vs) if vs else None)
            if rest.strip():
                extra[case].append(rest.strip(" ,"))
    for case, cols in rows.items():
        for k, xs in cols.items():
            R.add("gpu_ab", case, k, xs, notes=extra.get(case)[:3] if extra.get(case) else None, script=str(script))


# ---------------------------------------------------------------------------- other engines

TOOLS = ROOT / "target" / "bench-tools"
ENGINE_DOCS = ["paper", "book3120", "scan", "map_usgs", "map_nps", "cad", "arm_arm", "intel_sdm", "uscode_t42", "omnibus_2021",
               "map_tisseo", "map_wuppertal", "map_usgs_sim3267", "cad_hastings", "codex_gigas", "britannica_32", "cjk_whitepaper",
               "gigabyte", "broken_t42", "pdfjs_paths_map"]


def timed(cmd, timeout=90, env=None):
    """Run cmd under /usr/bin/time -l: (last JSON line of stdout, wall ms, peak physical footprint MB)."""
    t = time.perf_counter()
    try:
        p = subprocess.run(["/usr/bin/time", "-l"] + [str(c) for c in cmd], capture_output=True, text=True, timeout=timeout,
                           env={**os.environ, **(env or {})})
    except subprocess.TimeoutExpired:
        return dict(error="timeout"), timeout * 1000, None
    wall = (time.perf_counter() - t) * 1000
    m = re.search(r"(\d+)\s+peak memory footprint", p.stderr)
    lines = [l for l in p.stdout.splitlines() if l.startswith("{")]
    try:
        j = json.loads(lines[-1]) if lines else dict(error=p.stderr[-300:])
    except json.JSONDecodeError:
        j = dict(error=lines[-1][:300])
    return j, wall, int(m.group(1)) / 1048576 if m else None


def engine_runs(engine, path, query=None, from_page=None):
    """One fresh process per measurement: open + first page at 2x, the first 512 px tile at 8x,
    and a search, each with its process's peak footprint."""
    pdfjs = dict(PDFJS_DIST=str(TOOLS / "pdfjs/node_modules/pdfjs-dist"))
    out = {}
    if engine == "ours":
        j, _, f = timed([CORE, "open", path])
        out["first_page_2x"] = (j.get("open_ms", 0) + j["page_2x_mt8_ms"]) if "page_2x_mt8_ms" in j else None
        out["open"], out["open_footprint"] = j.get("open_ms"), f
        j, _, _ = timed([CORE, "render", path, 0, 8])
        out["tile_8x"] = j.get("first_ms")
        if query:
            j, _, f = timed([CORE, "find", path, query, from_page or 1], timeout=300)
            out.update(search=j.get("ms"), search_warm=j.get("warm_ms"), first_hit=j.get("first_hit_ms"), first_hit_from=j.get("first_hit_ms"), search_footprint=f)
    elif engine in ("pdfium", "cg", "pdfkit", "mupdf"):
        exe = TOOLS / ("engbench-mupdf" if engine == "mupdf" else "engbench")
        j, _, f = timed([exe, "open", engine, path, "--warm", "1"])
        out["first_page_2x"], out["open"], out["open_footprint"] = j.get("ttfp_2x_ms"), j.get("open_cold_ms"), f
        if "error" in j:
            out["error"] = j["error"][:200]
        j, _, _ = timed([exe, "tile", engine, path, "--scale", "8", "--size", "512", "--reps", "1"])
        out["tile_8x"] = j.get("tile_first_ms")
        if query and engine == "pdfkit":
            j, _, f = timed([TOOLS / "pdfkit", "search", path, query, from_page or 1], timeout=300)
            out.update(search=j.get("ms"), search_warm=j.get("warm_ms"), first_hit=j.get("first_hit_ms"), search_footprint=f)
    elif engine == "pdfjs":
        j, _, f = timed(["node", ROOT / "bench/tools/pdfjs.mjs", "open", path], env=pdfjs)
        out["first_page_2x"] = (j.get("open_ms", 0) + j["first_page_2x_ms"]) if "first_page_2x_ms" in j else None
        out["open"], out["open_footprint"] = j.get("open_ms"), f
        if query:
            j, _, f = timed(["node", ROOT / "bench/tools/pdfjs.mjs", "search", path, query, from_page or 1], timeout=300, env=pdfjs)
            out.update(search=j.get("ms"), first_hit=j.get("first_hit_ms"), first_hit_from=j.get("first_hit_from_ms"), search_footprint=f)
    return out


ENGINES = ["ours", "pdfium", "cg", "pdfkit", "pdfjs", "mupdf"]
ENGINE_METRICS = dict(first_page_2x="open_first_page_2x_ms", open="open_ms", open_footprint="open_peak_footprint_mb", tile_8x="zoom_tile_8x_ms",
                      search="search_whole_ms", search_warm="search_again_ms", first_hit="search_first_hit_ms",
                      first_hit_from="search_first_hit_from_middle_ms", search_footprint="search_peak_footprint_mb")


def suite_engines(R, docs, a, files):
    """Engine-level comparison: each engine in a fresh process on the same file and page, the work
    a reader does to show a page, zoom into it and search it. PDFium is Chrome's engine,
    CoreGraphics and PDFKit are Preview's, pdf.js (under Node) is Firefox's, MuPDF is a reference."""
    alldocs = {**DOCS, **heavy_docs()}
    engines = [e for e in (a.readers.split(",") if a.readers else ENGINES)]
    names = [d for d in (a.engine_docs.split(",") if a.engine_docs else ENGINE_DOCS) if d in alldocs and (ROOT / alldocs[d]["path"]).exists()]
    for name in names:
        d = alldocs[name]
        path = ROOT / d["path"]
        for engine in engines:
            cols = collections.defaultdict(list)
            err = None
            for i, warm in reps_loop(3, 0, "engines"):
                o = engine_runs(engine, path, d.get("query"), int(re.split(r"[-,]", d.get("pages", "1"))[0]))
                err = o.pop("error", err)
                for k, v in o.items():
                    cols[k].append(v)
            for k, metric in ENGINE_METRICS.items():
                if k in cols and any(v is not None for v in cols[k]):
                    R.add("engines", f"{name}:{engine}", metric, cols[k], unit="MB" if "footprint" in metric else "ms", reader=engine, doc=name, error=err)


# ---------------------------------------------------------------------------- output

def git(*args):
    # The bench machine may have no git (BENCH_GIT_SHA, BENCH_GIT_BRANCH name the build instead).
    if os.environ.get("BENCH_GIT_SHA"):
        if args[0] == "status":
            return ""
        return os.environ.get("BENCH_GIT_BRANCH", "") if "--abbrev-ref" in args else os.environ["BENCH_GIT_SHA"]
    # Without the Command Line Tools /usr/bin/git only offers to install them.
    if not (Path("/Library/Developer/CommandLineTools/usr/bin/git").exists() or Path("/Applications/Xcode.app").exists()):
        return ""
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
        flag = " (noisy)" if r.get("noisy") else ""
        out.append(f"| {r['case']} | {r['metric']} | {s['median']:g} {r['unit']}{flag} | {s['p95']:g} | {s['ci95'][0]:g}–{s['ci95'][1]:g} | {s['cv'] if s['cv'] is not None else '–'} | {s['n']} | {len(s['outliers'])} |")
    return "\n".join(out) + "\n"


def compare(base_path, new_path, threshold=0.05):
    # BENCH_COMPARE_MAP="old-tag=new-tag": compare gpu_ab rows across builds (their case names carry the build).
    renames = [m.split("=", 1) for m in os.environ.get("BENCH_COMPARE_MAP", "").split(",") if "=" in m]
    def case(c):
        for a, b in renames:
            c = c.replace(f"[{a}]", f"[{b}]")
        return c
    base = {(r["suite"], case(r["case"]), r["metric"]): r for r in json.loads(Path(base_path).read_text())["results"]}
    new = json.loads(Path(new_path).read_text())
    rows, bad = [], 0
    for r in new["results"]:
        k = (r["suite"], r["case"], r["metric"])
        b = base.get(k)
        if not b or not b["stats"].get("n") or not r["stats"].get("n") or r["unit"] == "info" or r.get("discarded") or b.get("discarded"):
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
        bs, ns = [x for x in b["samples"] if x is not None], [x for x in r["samples"] if x is not None]
        # With three runs a side the rank test cannot reach p < 0.01 (its floor is about 0.05): there
        # every new run outside the baseline's range, by more than the noise, is the evidence there is.
        separated = bool(bs and ns) and (min(ns) > max(bs) or max(ns) < min(bs))
        if abs(change) > noise and (p is not None and p < 0.01 or separated):
            strong = p is not None and p < 0.01
            verdict = ("REGRESSION" if change > 0 else "faster") + ("" if strong else f" (n={len(ns)}, all runs outside the baseline's range)")
            bad += change > 0
        rows.append(f"| {k[0]} | {k[1]} | {k[2]} | {bm:g} | {nm:g} | {change * 100:+.1f}% | {noise * 100:.0f}% | {p if p is None else f'{p:.3g}'} | {verdict} |")
    print("| suite | case | metric | base | new | change | noise | p | verdict |\n|---|---|---|---:|---:|---:|---:|---:|---|")
    print("\n".join(rows))
    print(f"\n{bad} regression(s) beyond noise.")
    return 1 if bad else 0


# ---------------------------------------------------------------------------- main

def heavy_docs(everything=False):
    man = tomllib.loads((ROOT / "bench/corpus/manifest.toml").read_text())
    docs = {}
    for f in man["file"]:
        p = ROOT / "bench/corpus/files" / f["name"]
        if p.exists() and (everything or f.get("bench", True)):
            docs[f["id"]] = dict(path=str(p.relative_to(ROOT)), kind=f.get("kind", "text"), pages=f.get("pages", "1-3"), query=f.get("query"))
    return docs


def ensure_tools():
    missing = [p for p in (APP, CLI, CORE) if not p.exists()]
    if missing:
        sys.exit(f"missing {', '.join(map(str, missing))}: cargo build --profile perf -p reader-desktop -p reader-cli -p reader-bench")
    src = ROOT / "bench/tools/launch.swift"
    if not LAUNCH.exists() or (LAUNCH.stat().st_mtime < src.stat().st_mtime and shutil.which("swiftc")):
        LAUNCH.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run(["swiftc", "-O", str(src), "-o", str(LAUNCH)], check=True)


def main():
    global QUIET, APP, DAEMON_MAX
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--suite", default=",".join(SUITES))
    ap.add_argument("--docs", help="comma-separated document ids")
    ap.add_argument("--set", choices=["default", "heavy"], default="default")
    ap.add_argument("--mode", choices=["warm", "cold"], default="warm")
    ap.add_argument("--reps", type=int, default=11)
    ap.add_argument("--warmup", type=int, default=2)
    ap.add_argument("--quick", action="store_true", help="5 reps, 1 warm-up")
    ap.add_argument("--out", default=str(ROOT / "out/bench"))
    ap.add_argument("--no-lock", action="store_true", help="don't take the quiet-window lock (bench/tools/locked.sh holds it)")
    ap.add_argument("--wait-only", action="store_true", help="wait for idle daemons and CPU (no lock), then exit: run before taking the lock")
    ap.add_argument("--wait-quiet", action="store_true", help="with --no-lock: still wait for idle daemons and CPU before measuring")
    ap.add_argument("--min-idle", type=float, default=75.0, help="idle CPU %% to wait for before measuring")
    ap.add_argument("--max-wait", type=int, default=300, help="seconds to wait for a quiet machine")
    ap.add_argument("--daemon-max", type=float, default=25.0, help="background daemons' CPU %% above which a metric is noisy")
    ap.add_argument("--gap", type=int, default=600, help="seconds the machine stays free between two holds of the lock")
    ap.add_argument("--compare", nargs=2, metavar=("BASE", "NEW"))
    ap.add_argument("--threshold", type=float, default=0.05)
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--app", help="the app binary for the window suites (default target/perf/reader-desktop)")
    ap.add_argument("--app-env", action="append", default=[], help="KEY=VALUE for our app in the window suites (repeatable)")
    ap.add_argument("--tag", default="", help="a label for this run (e.g. gpu, cpu), kept in the results")
    ap.add_argument("--engine-docs", help="documents for --suite engines (default: ENGINE_DOCS)")
    ap.add_argument("--readers", help="readers for --suite readers (ours,preview,chrome,firefox) or engines")
    a = ap.parse_args()
    if a.compare:
        sys.exit(compare(*a.compare, a.threshold))
    if a.quick:
        a.reps, a.warmup = QUICK["reps"], QUICK["warmup"]
    if a.app:
        APP = Path(a.app).resolve()
    APP_ENV.update(kv.split("=", 1) for kv in a.app_env)
    DAEMON_MAX = a.daemon_max
    docs = heavy_docs() if a.set == "heavy" else DOCS
    if a.list:
        print("suites:", ", ".join(SUITES + EXTRA_SUITES))
        for k, d in {**DOCS, **heavy_docs()}.items():
            print(f"  {k:18} {d['kind']:5} {d['path']}{'' if (ROOT / d['path']).exists() else '  (missing)'}")
        return
    if a.docs:
        docs = {k: v for k, v in {**DOCS, **heavy_docs(everything=True)}.items() if k in a.docs.split(",")}
    docs = {k: v for k, v in docs.items() if (ROOT / v["path"]).exists()}
    if not docs and not any(x in EXTRA_SUITES for x in a.suite.split(",")):
        sys.exit("no documents")
    ensure_tools()
    QUIET = Quiet(enabled=not a.no_lock, min_idle=a.min_idle, max_wait=a.max_wait, cooldown=a.gap)
    for s in (signal.SIGINT, signal.SIGTERM):
        signal.signal(s, lambda *_: (QUIET.release(), sys.exit(130)))
    if a.wait_only:
        quiet, bg, waited = wait_for_daemons(a.max_wait)
        t0, calm = time.time(), 0
        while time.time() - t0 < a.max_wait and calm < 2:
            idle = cpu_idle()
            calm = calm + 1 if idle is not None and idle >= a.min_idle else 0
        log(f"quiet: daemons {'idle' if quiet else 'busy'}, CPU {'idle' if calm >= 2 else 'busy'} after {waited + time.time() - t0:.0f} s")
        return
    if a.no_lock and a.wait_quiet:
        # The lock is held outside (bench/tools/locked.sh); still measure only on a quiet machine.
        quiet, bg, waited = wait_for_daemons(a.max_wait)
        t0, calm, idle = time.time(), 0, None
        while time.time() - t0 < a.max_wait and calm < 2:
            idle = cpu_idle()
            calm = calm + 1 if idle is not None and idle >= a.min_idle else 0
        QUIET.windows.append(dict(why="locked.sh", waited_s=round(waited + time.time() - t0, 1), idle_pct=idle, quiet=quiet and calm >= 2,
                                  daemons_quiet=quiet, background=bg, load=[round(x, 2) for x in os.getloadavg()],
                                  holder=os.environ.get("BENCH_LOCK_HOLDER")))
    R, files = Recorder(), Files(a.mode)
    run = dict(schema="reader.bench/1", started=datetime.datetime.now().isoformat(timespec="seconds"), mode=a.mode, reps=a.reps, warmup=a.warmup,
               tag=a.tag, app=str(APP), app_env=APP_ENV, profile=PROFILE, build_note=os.environ.get("BENCH_BUILD_NOTE"),
               seed=SEED, set=a.set, git=dict(sha=git("rev-parse", "HEAD"), branch=git("rev-parse", "--abbrev-ref", "HEAD"), dirty=bool(git("status", "--porcelain", "--untracked-files=no"))),
               machine=machine_info(), docs=docs, states=[])
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    stem = out / f"{run['started'].replace(':', '').replace('-', '')}-{a.set}-{a.mode}{'-' + a.tag if a.tag else ''}-{a.suite.replace(',', '+')[:40]}"

    saved = [0.0]

    def save(force=True):
        # As results come in, so an interrupted run keeps what it measured.
        if not force and time.time() - saved[0] < 20:
            return
        saved[0] = time.time()
        run.update(results=R.results, quiet_windows=QUIET.windows, cold_residency=files.residency, finished=datetime.datetime.now().isoformat(timespec="seconds"))
        stem.with_suffix(".json").write_text(json.dumps(run, indent=1))
        stem.with_suffix(".md").write_text(markdown(run))
        shutil.copy(stem.with_suffix(".json"), out / "latest.json")

    R.on_add = lambda: save(False)
    try:
        for suite in a.suite.split(","):
            # One hold covers as many suites as fit in it; checkpoint() hands the machine back.
            QUIET.checkpoint(suite)
            QUIET.acquire(suite)
            before = machine_state()
            log(f"{suite}: load {before['load']}, idle {before.get('cpu_idle_pct')}%, {before['thermal']}, {before['power']}")
            globals()[f"suite_{suite}"](R, docs, a, files)
            run["states"].append(dict(suite=suite, before=before, after=machine_state(quick=True)))
            save()
    finally:
        QUIET.release()
        shutil.rmtree(files.tmp, ignore_errors=True)
    save()
    print(markdown(run))


if __name__ == "__main__":
    main()
