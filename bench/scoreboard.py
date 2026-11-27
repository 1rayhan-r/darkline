#!/usr/bin/env python3
"""The scoreboard: us against the other readers, every cell saying better or worse and by how
much. Reads bench/run.py results (the readers and engines suites; later files win) and writes the
tables between the scoreboard markers in docs/benchmarks.md, or prints them.
  bench/scoreboard.py out/bench/A.json [B.json ...] [--write]"""
import argparse, json, re, statistics
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
START, END = "<!-- scoreboard:start -->", "<!-- scoreboard:end -->"
APP_METRICS = [("window_on_screen_ms", "Launch to window on screen (ms)"),
               ("cpu_settled_ms", "Launch to CPU settled, the 'done drawing' proxy (ms)"),
               ("footprint_end_mb", "Physical footprint at the end of the window (MB, all processes)"),
               ("footprint_peak_mb", "Peak physical footprint (MB, all processes)")]
ENGINE_METRICS = [("open_first_page_2x_ms", "Open + first page at 2x, fresh process (ms)"),
                  ("zoom_tile_8x_ms", "First 512 px tile at 8x, the zoom (ms)"),
                  ("open_peak_footprint_mb", "Peak footprint of that process (MB)"),
                  ("search_whole_ms", "Search the whole document (ms)"),
                  ("search_again_ms", "Same search again in the same process (ms)"),
                  ("search_first_hit_ms", "Time to the first hit (ms)"),
                  ("search_peak_footprint_mb", "Peak footprint while searching (MB)")]
# Brave is left out while another Brave instance runs on the bench machine (a second one exits at once).
MOTION_METRICS = [("scroll_new_frame_share", "Scrolling: share of refreshes that show new content (higher is better)"),
                  ("scroll_missed_refreshes", "Scrolling: refreshes without new content during a 2 s fling"),
                  ("scroll_longest_stall_ms", "Scrolling: longest stall (ms)"),
                  ("scroll_settle_ms", "Scrolling: time for the view to stop changing after the fling (ms)"),
                  ("zoom_first_change_ms", "Zoom: first visible change after a step (ms)"),
                  ("zoom_settled_ms", "Zoom: time until the view stops changing, i.e. sharp (ms)")]
MOTION_READERS = ["ours", "ours_cpu", "ours_gpu", "chrome", "firefox"]
APP_READERS = ["ours", "ours_cpu", "ours_gpu", "preview", "chrome", "firefox"]
ENGINES = ["ours", "pdfium", "cg", "pdfkit", "pdfjs", "mupdf"]
NAMES = dict(ours="Ours", ours_cpu="Ours, CPU tiles", ours_gpu="Ours, GPU pages", brave="Brave", preview="Preview", chrome="Chrome", firefox="Firefox", pdfium="PDFium (Chrome)", cg="CoreGraphics (Preview)",
             pdfkit="PDFKit (Preview)", pdfjs="pdf.js (Firefox)", mupdf="MuPDF (ref.)")


def fmt(v):
    return "–" if v is None else (f"{v:,.0f}" if v >= 100 else f"{v:.1f}" if v >= 10 else f"{v:.2f}")


# Metrics where more is better (everything else: less is better).
HIGHER_BETTER = {"scroll_new_frame_share"}


def cell(ours, other, tally, higher=False):
    if other is None:
        return "–"
    if ours is None or ours == 0 or other == 0:
        return fmt(other)
    r = ours / other if higher else other / ours
    if 0.95 <= r <= 1.05:
        tally["tie"] += 1
        return f"{fmt(other)} · same"
    if r > 1:
        tally["better"] += 1
        return f"{fmt(other)} · better ×{r:.1f}"
    tally["worse"] += 1
    return f"{fmt(other)} · **worse ×{1 / r:.1f}**"


def load(files):
    res = {}
    for f in files:
        run = json.loads(Path(f).read_text())
        tag = run.get("tag") or "main"
        for r in run["results"]:
            if r.get("discarded"):
                continue
            if r["suite"] in ("readers", "engines", "motion") and (r["stats"].get("n") or r["samples"]):
                res[(r["suite"], r.get("doc"), r.get("reader"), r["metric"])] = r
            elif r["suite"] == "gpu_ab" and r["stats"].get("n"):
                name, renderer, label = r["case"].split(":")
                res[("variant", "gpu_ab", f"{name} ({label})", r["metric"], renderer)] = r
            elif r["suite"] in VARIANT_METRICS and r["stats"].get("n") and r["unit"] != "info":
                res[("variant", r["suite"], r["case"], r["metric"], tag)] = r
    return res


VARIANT_METRICS = {"startup": ["first_page_on_screen", "view_sharp_on_screen", "window_on_screen"],
                   "scroll": ["present_interval_ms", "frame_cpu_ms", "dropped_frames_per_run"],
                   "zoom": ["step1_to_sharp_on_screen_ms", "step2_to_sharp_on_screen_ms", "step3_to_sharp_on_screen_ms"],
                   "memory": ["footprint_at_rest_mb", "footprint_peak_mb"],
                   "pinch": ["frame_cpu_p95_ms", "frame_cpu_max_ms", "frame_cpu_mean_ms"],
                   "gpu_idle": ["gpu_util_idle_pct", "gpu_util_scroll_pct"],
                   "gpu_ab": ["first_image_age_ms", "view_sharp_age_ms"]}


def variants(res, tally):
    """Our app: main, and the GPU branch with the GPU renderer off and on."""
    keys = sorted({k[1:4] for k in res if k[0] == "variant"})
    if not any(("variant",) + k + ("gpu",) in res for k in keys):
        return []
    bt = chr(96)
    out = ["### Our app: CPU renderer against the GPU renderer", "",
           f"The app with {bt}READER_GPU=0{bt} (CPU tiles) and {bt}=1{bt} (GPU pages, the default).",
           "The last column says whether the GPU path is better than the CPU path (lower is better).", "",
           "| suite | case | metric | default | CPU tiles | GPU pages | GPU vs CPU |", "|---|---|---|---:|---:|---:|---|"]
    for suite, case, metric in keys:
        if metric not in VARIANT_METRICS.get(suite, []):
            continue
        get = lambda t: res.get(("variant", suite, case, metric, t), {}).get("stats", {}).get("median")
        m, c, g = get("main"), get("cpu"), get("gpu")
        if c is None and g is None:
            continue
        # cell(ours, other) says whether its first argument wins: the GPU path, against the CPU tiles.
        verdict = cell(g, c, tally).split(" · ", 1)[-1] if c is not None and g is not None else "–"
        out.append(f"| {suite} | {case} | {metric} | {fmt(m)} | {fmt(c)} | {fmt(g)} | {verdict} |")
    return out + [""]


def table(res, suite, metric, title, readers, tally):
    docs = sorted({k[1] for k in res if k[0] == suite and k[3] == metric}, key=lambda d: (d.startswith("tabs"), d))
    if not docs:
        return []
    cols = [r for r in readers if any((suite, d, r, metric) in res for d in docs)]
    out = [f"**{title}**", "", "| document | " + " | ".join(NAMES[c] for c in cols) + " |", "|---|" + "---:|" * len(cols)]
    for d in docs:
        get = lambda r: res.get((suite, d, r, metric), {}).get("stats", {}).get("median")
        ours = get("ours")
        row = [fmt(ours) if ours is not None else "–"]
        for c in cols[1:]:
            rec = res.get((suite, d, c, metric))
            if rec and not rec["stats"].get("n") and rec["samples"] and ours is not None:
                # Measured, but it never happened within the observation window.
                tally["better"] += 1
                row.append("none within the window · better")
                continue
            # Our own CPU path is shown for reference; the tally counts only the other readers and engines.
            t = tally if not c.startswith("ours") else dict(better=0, worse=0, tie=0)
            row.append(cell(ours, get(c), t, metric in HIGHER_BETTER))
        noisy = any(res.get((suite, d, c, metric), {}).get("noisy") for c in cols)
        out.append(f"| {d}{' (noisy)' if noisy else ''} | " + " | ".join(row) + " |")
    return out + [""]


def build(files):
    res = load(files)
    tally = dict(better=0, worse=0, tie=0)
    out = [START, "", f"Generated by {chr(96)}bench/scoreboard.py{chr(96)} from " + ", ".join(f"{chr(96)}{Path(f).name}{chr(96)}" for f in files) + ".",
           "Each cell shows the other reader's median, then whether **we** are better or worse and by what factor (theirs ÷ ours for",
           "times and memory; lower is better). Within 5% counts as the same. The tally counts the other readers and engines",
           "only, not our CPU path against our GPU path.", ""]
    body = ["### App level: real launches, same files, same observation window", ""]
    for m, t in APP_METRICS:
        body += table(res, "readers", m, t, APP_READERS, tally)
    motion = []
    for m, t in MOTION_METRICS:
        motion += table(res, "motion", m, t, MOTION_READERS, tally)
    if motion:
        body += ["### Scrolling and zoom in real windows (captured from outside, driven through each app's own channel)", ""] + motion
    body += variants(res, dict(better=0, worse=0, tie=0))
    body += ["### Engine level: each engine in a fresh process, same file, page and scale", ""]
    for m, t in ENGINE_METRICS:
        body += table(res, "engines", m, t, ENGINES, tally)
    total = sum(tally.values())
    out += [f"**Tally: better in {tally['better']}, worse in {tally['worse']}, the same in {tally['tie']} of {total} comparisons.**", ""]
    return "\n".join(out + body + [END])


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("files", nargs="+")
    ap.add_argument("--write", action="store_true", help="replace the scoreboard in docs/benchmarks.md")
    a = ap.parse_args()
    text = build(a.files)
    if not a.write:
        print(text)
        return
    doc = ROOT / "docs/benchmarks.md"
    cur = doc.read_text() if doc.exists() else f"# Benchmarks\n\n{START}\n{END}\n"
    if START not in cur:
        cur += f"\n{START}\n{END}\n"
    doc.write_text(re.sub(re.escape(START) + r".*?" + re.escape(END), lambda _: text, cur, flags=re.S))
    print(f"wrote {doc}")


if __name__ == "__main__":
    main()
