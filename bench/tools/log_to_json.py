#!/usr/bin/env python3
"""Rebuild a results file from a run's log (stderr) when the run was stopped before it saved:
medians, p95, CV and n per metric, no samples.
  log_to_json.py run.err OUT.json"""
import json, re, sys

rows = []
for line in open(sys.argv[1]):
    m = re.search(r"\]\s+(\w+)/([^/]+)/(\w+): median ([\d.]+) (\w+) p95 ([\d.]+) cv ([\d.]+|None) \(n=(\d+)\)", line)
    if not m:
        continue
    suite, case, metric, med, unit, p95, cv, n = m.groups()
    doc, _, reader = case.partition(":")
    rows.append(dict(suite=suite, case=case, metric=metric, unit=unit, samples=[], doc=doc, reader=reader or None,
                     stats=dict(n=int(n), median=float(med), p95=float(p95), cv=None if cv == "None" else float(cv)), from_log=True))
json.dump(dict(schema="reader.bench/1", started="from log " + sys.argv[1], results=rows), open(sys.argv[2], "w"), indent=1)
print(len(rows), "metrics")
