#!/usr/bin/env python3
"""Combine several bench/run.py result files into one (for --compare and the scoreboard): results
keyed by suite, case and metric, later files winning; discarded results are left out.
  merge.py OUT.json RUN.json [RUN.json ...]"""
import json, sys
from pathlib import Path

out, runs = sys.argv[1], sys.argv[2:]
merged, meta = {}, []
for f in runs:
    run = json.loads(Path(f).read_text())
    meta.append(dict(file=Path(f).name, started=run.get("started"), git=run.get("git"), profile=run.get("profile", "perf"),
                     build_note=run.get("build_note"), tag=run.get("tag")))
    for r in run["results"]:
        if not r.get("discarded"):
            merged[(r["suite"], r["case"], r["metric"])] = r
first = json.loads(Path(runs[0]).read_text())
Path(out).write_text(json.dumps(dict(schema="reader.bench/1", started=first.get("started"), merged_from=meta, machine=first.get("machine"),
                                     results=list(merged.values())), indent=1))
print(f"{len(merged)} results from {len(runs)} runs")
