#!/usr/bin/env python3
"""Mark results measured while the machine was disturbed as discarded (kept, but skipped by the
scoreboard and --compare), with the reason.
  discard.py RUN.json --cases CASE[,CASE...] --reason TEXT      cases: exact names or a doc prefix (doc:)"""
import argparse, json
from pathlib import Path

ap = argparse.ArgumentParser()
ap.add_argument("run")
ap.add_argument("--cases", required=True)
ap.add_argument("--reason", required=True)
a = ap.parse_args()
run = json.loads(Path(a.run).read_text())
want = a.cases.split(",")
n = 0
for r in run["results"]:
    if any(r["case"] == w or (w.endswith(":") and r["case"].startswith(w)) for w in want):
        r["discarded"] = a.reason
        n += 1
Path(a.run).write_text(json.dumps(run, indent=1))
print(f"{n} results marked discarded")
