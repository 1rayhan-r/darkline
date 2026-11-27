#!/usr/bin/env python3
"""Scroll and zoom figures from a drive.mjs log (frames captured from outside the app).
  motion.py LOG.jsonl  ->  one JSON object
Content changes are frames whose pixel signature differs from the frame before. Scroll: the
intervals between content changes from the first input to 250 ms after the last, missed refreshes
(an interval of n refresh periods misses n-1), the longest stall, and settle (the last change
within 2 s of the end: tiles filling in). Zoom, per press: first change after it and settle (the
last change before the next press or 1 s without change)."""
import json, statistics, sys


def analyse(lines):
    ev = [json.loads(l) for l in lines if l.startswith("{")]
    err = [e for e in ev if e.get("event") == "error"]
    fr = [e for e in ev if e.get("event") == "frame" and e.get("status") == "complete"]
    inp = [e for e in ev if e.get("event") == "input"]
    if err or len(fr) < 10 or not inp:
        return dict(error=(err[0]["text"] if err else f"{len(fr)} frames, {len(inp)} input marks"))
    dts = sorted(b["at"] - a["at"] for a, b in zip(fr, fr[1:]) if b["at"] > a["at"])
    period = statistics.median(dts)
    changes = [fr[0]["at"]] + [b["at"] for a, b in zip(fr, fr[1:]) if b["sig"] != a["sig"]]
    out = dict(refresh_ms=round(period, 3), frames=len(fr), changes=len(changes))
    first_input = min(e["at"] for e in inp if e["name"] != "quiet")
    before = [c for c in changes if c < first_input]
    out["quiet_before_input_ms"] = round(first_input - before[-1], 1) if before else None
    # Still drawing when the input came: the run measures the open, not the scroll or zoom.
    out["settled_before_input"] = bool(before) and first_input - before[-1] >= 300
    starts = [e["at"] for e in inp if e["name"] == "scroll-start"]
    ends = [e["at"] for e in inp if e["name"] == "scroll-end"]
    if starts and ends:
        lo, hi = starts[0], ends[0]
        during = [c for c in changes if lo <= c <= hi + 250]
        iv = [b - a for a, b in zip(during, during[1:])]
        missed = sum(max(0, round(d / period) - 1) for d in iv)
        expected = max(1, round((hi + 250 - lo) / period))
        after = [c for c in changes if hi < c <= hi + 2000]
        first = next((c for c in changes if c >= lo), None)
        out.update(scroll_new_frames=len(during), scroll_expected_frames=expected,
                   scroll_new_frame_share=round(len(during) / expected, 3),
                   scroll_interval_p50_ms=round(statistics.median(iv), 2) if iv else None,
                   scroll_interval_p95_ms=round(sorted(iv)[int(0.95 * (len(iv) - 1))], 2) if iv else None,
                   scroll_longest_stall_ms=round(max(iv), 2) if iv else None,
                   scroll_missed_refreshes=missed,
                   scroll_first_response_ms=round(first - lo, 2) if first else None,
                   scroll_settle_ms=round(after[-1] - hi, 1) if after else 0.0)
    zooms = sorted((e["at"], e.get("step")) for e in inp if e["name"] == "zoom")
    for i, (t, step) in enumerate(zooms):
        nxt = zooms[i + 1][0] if i + 1 < len(zooms) else float("inf")
        cs = [c for c in changes if t < c < nxt]
        if not cs:
            out[f"zoom{step}_first_change_ms"] = None
            continue
        settled = cs[0]
        for c in cs[1:]:
            if c - settled > 1000:
                break
            settled = c
        out[f"zoom{step}_first_change_ms"] = round(cs[0] - t, 1)
        out[f"zoom{step}_settled_ms"] = round(settled - t, 1)
    return out


if __name__ == "__main__":
    print(json.dumps(analyse(open(sys.argv[1]).read().splitlines())))
