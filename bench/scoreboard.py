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
APP_READERS = ["ours", "ours_cpu", "ours_gpu", "preview", "chrome", "firefox"]
ENGINES = ["ours", "pdfium", "cg", "pdfkit", "pdfjs", "mupdf"]
NAMES = dict(ours="Ours", ours_cpu="Ours, GPU branch, CPU", ours_gpu="Ours, GPU branch, GPU", brave="Brave", preview="Preview", chrome="Chrome", firefox="Firefox", pdfium="PDFium (Chrome)", cg="CoreGraphics (Preview)",
             pdfkit="PDFKit (Preview)", pdfjs="pdf.js (Firefox)", mupdf="MuPDF (ref.)")


def fmt(v):
    return "–" if v is None else (f"{v:,.0f}" if v >= 100 else f"{v:.1f}" if v >= 10 else f"{v:.2f}")


def cell(ours, other, tally):
    if other is None:
        return "–"
    if ours is None or ours == 0 or other == 0:
        return fmt(other)
    r = other / ours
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
            if r["suite"] in ("readers", "engines") and (r["stats"].get("n") or r["samples"]):
                res[(r["suite"], r.get("doc"), r.get("reader"), r["metric"])] = r
            elif r["suite"] in VARIANT_METRICS and r["stats"].get("n") and r["unit"] != "info":
                res[("variant", r["suite"], r["case"], r["metric"], tag)] = r
    return res


VARIANT_METRICS = {"startup": ["first_page_on_screen", "view_sharp_on_screen", "window_on_screen"],
                   "scroll": ["present_interval_ms", "frame_cpu_ms", "dropped_frames_per_run"],
                   "zoom": ["step1_to_sharp_on_screen_ms", "step2_to_sharp_on_screen_ms", "step3_to_sharp_on_screen_ms"],
                   "memory": ["footprint_at_rest_mb", "footprint_peak_mb"],
                   "pinch": ["frame_cpu_p95_ms", "frame_cpu_max_ms", "frame_cpu_mean_ms"],
                   "gpu_idle": ["gpu_util_idle_pct", "gpu_util_scroll_pct"]}


def variants(res, tally):
    """Our app: main, and the GPU branch with the GPU renderer off and on."""
    keys = sorted({k[1:4] for k in res if k[0] == "variant"})
    if not any(("variant",) + k + ("gpu",) in res for k in keys):
        return []
    bt = chr(96)
    out = ["### Our app: CPU renderer against the GPU renderer", "",
           f"The GPU branch built with the bench hooks, {bt}OSSUARY_GPU=0{bt} (CPU) and {bt}=1{bt} (GPU), against current {bt}main{bt}.",
           "The last column says whether the GPU path is better than the CPU path of the same build (lower is better).", "",
           "| suite | case | metric | main | GPU branch, CPU | GPU branch, GPU | GPU vs CPU |", "|---|---|---|---:|---:|---:|---|"]
    for suite, case, metric in keys:
        if metric not in VARIANT_METRICS.get(suite, []):
            continue
        get = lambda t: res.get(("variant", suite, case, metric, t), {}).get("stats", {}).get("median")
        m, c, g = get("main"), get("cpu"), get("gpu")
        if c is None and g is None:
            continue
        verdict = cell(c, g, tally) if c is not None and g is not None else "–"
        out.append(f"| {suite} | {case} | {metric} | {fmt(m)} | {fmt(c)} | {fmt(g)} | {verdict} |")
    return out + [""]


def table(res, suite, metric, title, readers, tally, over_gb):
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
            row.append(cell(ours, get(c), tally))
        if metric.endswith("_mb"):
            for c in cols:
                v = get(c)
                if v is not None and v > 1024:
                    over_gb.append((c, d, v, "peak" if "peak" in metric else "at rest"))
        noisy = any(res.get((suite, d, c, metric), {}).get("noisy") for c in cols)
        out.append(f"| {d}{' (noisy)' if noisy else ''} | " + " | ".join(row) + " |")
    return out + [""]


def build(files):
    res = load(files)
    tally = dict(better=0, worse=0, tie=0)
    over_gb = []
    out = [START, "", f"Generated by {chr(96)}bench/scoreboard.py{chr(96)} from " + ", ".join(f"{chr(96)}{Path(f).name}{chr(96)}" for f in files) + ".",
           "Each cell shows the other reader's median, then whether **we** are better or worse and by what factor (theirs ÷ ours for",
           "times and memory; lower is better). Within 5% counts as the same.", ""]
    body = ["### App level: real launches, same files, same observation window", ""]
    for m, t in APP_METRICS:
        body += table(res, "readers", m, t, APP_READERS, tally, over_gb)
    body += variants(res, dict(better=0, worse=0, tie=0))
    body += ["### Engine level: each engine in a fresh process, same file, page and scale", ""]
    for m, t in ENGINE_METRICS:
        body += table(res, "engines", m, t, ENGINES, tally, over_gb)
    total = sum(tally.values())
    out += [f"**Tally: better in {tally['better']}, worse in {tally['worse']}, the same in {tally['tie']} of {total} comparisons.**", ""]
    if over_gb:
        ours = [f"{d} {v:,.0f} MB {k}" for c, d, v, k in over_gb if c == "ours"]
        others = {}
        for c, d, v, k in over_gb:
            if c != "ours":
                others.setdefault(NAMES[c], set()).add(d)
        out += ["**Over 1 GB, ours:** " + ("; ".join(ours) if ours else "none") + ".",
                "**Over 1 GB, others** (documents): " + "; ".join(f"{n} {len(s)} ({', '.join(sorted(s))})" for n, s in others.items()) + ".", ""]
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
