#!/usr/bin/python3 -I
"""Time a Wayland app from exec to its first frame and to the end of its first burst of drawing.

    scripts/settle.py [--quiet S] [--timeout S] -- COMMAND ARGS...

Runs COMMAND with WAYLAND_DEBUG=client and reads libwayland's request log for the window's own
surface (the one given to xdg_wm_base.get_xdg_surface; decoration subsurfaces don't count):
"first" is its first commit after a buffer is attached (the first frame on screen), "settled" is the last commit before the app stops committing for --quiet
seconds (default 0.6), which for a reader is when its first view is fully drawn. Prints one JSON
line. Works for any toolkit that uses libwayland (Rune, GTK, Qt), so readers compare on one clock.
"""
import json, os, subprocess, sys, time, re, select, signal

args = sys.argv[1:]
quiet, timeout = 0.6, 10.0
while args and args[0] != "--":
    flag = args.pop(0)
    if flag == "--quiet": quiet = float(args.pop(0))
    elif flag == "--timeout": timeout = float(args.pop(0))
    else: sys.exit(f"unknown flag {flag}")
cmd = args[1:]
env = dict(os.environ, WAYLAND_DEBUG="client")
WRAP = 1 << 32  # libwayland prints CLOCK_REALTIME microseconds modulo 2^32, as ms.us
stamp = re.compile(rb"^\[\s*(\d+)\.(\d{3})\]")
t0_wall = time.time()
proc = subprocess.Popen(cmd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, start_new_session=True)
t0 = int(t0_wall * 1e6) % WRAP
commits = []
attached = False
main = None  # b"wl_surface#N" of the first toplevel
xdg = re.compile(rb"get_xdg_surface\(new id xdg_surface#\d+, (wl_surface#\d+)\)")
buf = b""
deadline = time.monotonic() + timeout
last_seen = None
while time.monotonic() < deadline:
    r, _, _ = select.select([proc.stderr], [], [], 0.05)
    if r:
        chunk = os.read(proc.stderr.fileno(), 1 << 16)
        if not chunk: break
        buf += chunk
        *lines, buf = buf.split(b"\n")
        for line in lines:
            if b" -> " not in line or b"wl_surface#" not in line:
                continue
            if main is None:
                m = xdg.search(line)
                if m:
                    main = m.group(1)
                continue
            if (main + b".") not in line:
                continue
            if b".attach(wl_buffer#" in line:
                attached = True
            elif b".commit()" in line and attached:
                m = stamp.match(line)
                if m:
                    us = int(m.group(1)) * 1000 + int(m.group(2))
                    commits.append(((us - t0) % WRAP) / 1000.0)
                    last_seen = time.monotonic()
    if last_seen is not None and time.monotonic() - last_seen > quiet:
        break
os.killpg(proc.pid, signal.SIGTERM)
try: proc.wait(2)
except subprocess.TimeoutExpired: os.killpg(proc.pid, signal.SIGKILL)
print(json.dumps({"cmd": os.path.basename(cmd[0]), "file": cmd[-1], "commits": len(commits),
                  "first_ms": commits[0] if commits else None, "settled_ms": commits[-1] if commits else None}))
