#!/usr/bin/env python3
"""Hottest functions in an xctrace Time Profiler trace: self and inclusive time, optionally for
one thread and a time window (ms from the trace's start).
  xctrace_top.py OUT.trace [--thread main] [--top 30] [--from MS] [--to MS] [--json]"""
import argparse, collections, json, subprocess, sys
import xml.etree.ElementTree as ET


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("trace")
    ap.add_argument("--thread")
    ap.add_argument("--top", type=int, default=30)
    ap.add_argument("--from", dest="t0", type=float, default=0)
    ap.add_argument("--to", dest="t1", type=float, default=1e12)
    ap.add_argument("--json", action="store_true")
    a = ap.parse_args()
    xml = subprocess.run(["xcrun", "xctrace", "export", "--input", a.trace, "--xpath",
                          '/trace-toc/run[@number="1"]/data/table[@schema="time-profile"]'],
                         capture_output=True, text=True).stdout
    root = ET.fromstring(xml)
    ids = {}

    def resolve(e):
        if e is None:
            return None
        if "ref" in e.attrib:
            return ids.get(e.attrib["ref"], e)
        if "id" in e.attrib:
            ids[e.attrib["id"]] = e
        return e

    # Register every element with an id first (refs may point forward within a row).
    for e in root.iter():
        if "id" in e.attrib:
            ids[e.attrib["id"]] = e
    selfw, incl = collections.Counter(), collections.Counter()
    threads = collections.Counter()
    total = 0
    for row in root.iter("row"):
        t = resolve(row.find("sample-time"))
        tms = int(t.text) / 1e6 if t is not None and t.text else 0
        if not (a.t0 <= tms <= a.t1):
            continue
        th = resolve(row.find("thread"))
        tname = th.attrib.get("fmt", "") if th is not None else ""
        threads[tname.split(" ")[0] if tname else "?"] += 1
        if a.thread and a.thread.lower() not in tname.lower():
            continue
        w = resolve(row.find("weight"))
        weight = int(w.text) / 1e6 if w is not None and w.text else 1.0
        bt = resolve(row.find("backtrace"))
        if bt is None:
            bt = resolve(row.find("tagged-backtrace"))
        if bt is None:
            continue
        frames = []
        for f in bt.findall("frame"):
            f = resolve(f)
            frames.append(f.attrib.get("name", "?"))
        if not frames:
            continue
        total += weight
        selfw[frames[0]] += weight
        for n in set(frames):
            incl[n] += weight
    if a.json:
        print(json.dumps(dict(total_ms=total, self=selfw.most_common(a.top), inclusive=incl.most_common(a.top))))
        return
    print(f"total {total:.0f} ms of samples{' on ' + a.thread if a.thread else ''}; threads: {dict(threads.most_common(8))}")
    print(f"\n{'self ms':>9} {'%':>5}  function")
    for n, v in selfw.most_common(a.top):
        print(f"{v:9.1f} {v / total * 100:5.1f}  {n[:140]}")
    print(f"\n{'incl ms':>9} {'%':>5}  function")
    for n, v in incl.most_common(a.top):
        print(f"{v:9.1f} {v / total * 100:5.1f}  {n[:140]}")


if __name__ == "__main__":
    main()
