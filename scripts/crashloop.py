#!/usr/bin/env python3
"""Kill an editing session with SIGKILL at random moments, mid-edit and mid-save (incremental and
rewrite), and check what's left every time (docs/decisions.md, "Never losing work"): the file is
the old version or the new one, never torn (qpdf --check, and it opens with every page), and a
journal left behind reads back whole and replays its edits.
  python3 -I scripts/crashloop.py KILLS FILE.pdf [FILE.pdf ...]
Each file gets KILLS kills, its copy carried from one to the next. Needs the crashloop example
(cargo build --release -p reader-ops --example crashloop) and qpdf."""
import os, random, shutil, signal, subprocess, sys, tempfile, time
from collections import Counter

root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
harness = os.path.join(root, "target", "release", "examples", "crashloop")
kills, files = int(sys.argv[1]), sys.argv[2:]
random.seed(20261127)
total = Counter()
bad = 0
for src in files:
    work = tempfile.mkdtemp(prefix="crashloop-")
    doc = os.path.join(work, "doc.pdf")
    shutil.copy(src, doc)
    jdir = os.path.join(work, "journal")
    os.makedirs(jdir)
    base_q = subprocess.run(["qpdf", "--check", doc], capture_output=True).returncode
    size = os.path.getsize(src)
    seen = Counter()
    for i in range(kills):
        p = subprocess.Popen([harness, doc, jdir, str(random.randrange(1 << 30))], stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        # Long enough to reach saves of a big file, short enough to land inside them.
        time.sleep(random.uniform(0.005, 0.25 + size / 40e6))
        p.send_signal(signal.SIGKILL)
        _, err = p.communicate()
        if p.returncode != -signal.SIGKILL:
            print(f"FAIL {src} #{i}: the harness ended by itself ({p.returncode}): {err.decode()[-300:]}")
            bad += 1
            break
        c = subprocess.run([harness, "--check", doc, jdir], capture_output=True, text=True)
        q = subprocess.run(["qpdf", "--check", doc], capture_output=True, text=True)
        if c.returncode != 0 or q.returncode not in (0, base_q, 3 if base_q == 3 else 0):
            print(f"FAIL {src} #{i}: check {c.returncode}: {c.stdout.strip()} {c.stderr.strip()[-400:]} | qpdf {q.returncode}: {q.stdout.strip()[-300:]}")
            bad += 1
            break
        state = c.stdout.split()[1]
        journal = c.stdout.split("journal=")[1].strip()
        seen[state] += 1
        seen["journal " + journal.split()[0]] += 1
        # As a person would: a journal that no longer fits is discarded; one that fits stays and the
        # next session goes on from the file (its own journal replaces it).
        if journal.startswith("stale"):
            for f in os.listdir(jdir):
                if f.endswith(".journal"):
                    os.remove(os.path.join(jdir, f))
        # A kill before the harness had started leaves no log.
        if os.path.exists(os.path.join(jdir, "steps.log")):
            os.remove(os.path.join(jdir, "steps.log"))
    temps = [f for f in os.listdir(work) if f.endswith(".tmp")]
    seen["temps left"] = len(temps)
    print(f"{os.path.basename(src)} ({size >> 10} KiB): {dict(seen)}")
    total.update(seen)
    shutil.rmtree(work)
print(f"{'FAIL' if bad else 'ok'}: {sum(total[k] for k in ('edit', 'save-old', 'save-new'))} kills, {dict(total)}")
sys.exit(1 if bad else 0)
