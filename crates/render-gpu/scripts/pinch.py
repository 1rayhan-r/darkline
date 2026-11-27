#!/usr/bin/env python3
"""Write a headless Rune script: a trackpad pinch at 120 Hz about the view's middle, zooming
by FACTOR over SECONDS, then nothing (the app settles). Usage: pinch.py [FACTOR] [SECONDS] [START] > s.json"""
import json, sys
factor = float(sys.argv[1]) if len(sys.argv) > 1 else 3.0
seconds = float(sys.argv[2]) if len(sys.argv) > 2 else 1.5
start = float(sys.argv[3]) if len(sys.argv) > 3 else 0.5
n = int(seconds * 120)
d = factor ** (1.0 / n) - 1.0
ev = []
for i in range(n + 1):
    phase = "began" if i == 0 else ("ended" if i == n else "moved")
    ev.append({"t": start + i / 120.0, "type": "magnify", "delta": 0.0 if i == n else d, "x": 590, "y": 430, "phase": phase})
json.dump({"events": ev}, sys.stdout)
