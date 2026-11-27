#!/usr/bin/python3 -I
# Back and Forward checked from the app's trace (READER_TRACE=1): each "nav from" place is pushed
# on a model stack; each "back to" and "forward to" must land on the place the model pops, page
# and position within a point, zoom the same. Prints each step and a last line with the counts.
#   nav-check.py APP.LOG
import re, sys
rx = re.compile(r'trace: nav (from|leaving|back to|forward to) page (\d+) at \((-?[\d.]+), (-?[\d.]+)\) zoom ([\d.]+)')
back, fwd, ok, leaving = [], [], True, None
n = {'from': 0, 'back to': 0, 'forward to': 0}
def same(a, b):
    return a[0] == b[0] and abs(a[1] - b[1]) <= 1.0 and abs(a[2] - b[2]) <= 1.0 and abs(a[3] - b[3]) < 1e-3
for line in open(sys.argv[1]):
    m = rx.search(line)
    if not m:
        continue
    k, s = m.group(1), (int(m.group(2)), float(m.group(3)), float(m.group(4)), float(m.group(5)))
    if k == 'from':
        n[k] += 1
        back.append(s)
        fwd.clear()
    elif k == 'leaving':
        leaving = s
    else:
        n[k] += 1
        stack = back if k == 'back to' else fwd
        if not stack:
            ok = False
            print(f'BAD {k} page {s[0]} with nothing to go to')
            continue
        want = stack.pop()
        (fwd if k == 'back to' else back).append(leaving)
        good = same(want, s)
        ok &= good
        print(('ok  ' if good else 'BAD ') + f'{k} page {s[0]} ({s[1]}, {s[2]}) zoom {s[3]}, wanted page {want[0]} ({want[1]}, {want[2]}) zoom {want[3]}')
print('pushes', n['from'], 'backs', n['back to'], 'forwards', n['forward to'], 'all within 1 pt' if ok else 'MISMATCH')
