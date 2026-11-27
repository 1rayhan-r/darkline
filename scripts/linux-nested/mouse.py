#!/usr/bin/python3 -I
# Pointer and keys in the nested shell through Mutter's RemoteDesktop API, in screenshot pixels
# (divided by SCALE into logical points). Positions are reached by parking the pointer in the
# top-left corner and moving relatively, so no ScreenCast stream is needed. Keys go to the window
# with keyboard focus, and the headless shell doesn't focus a newly opened window: click into it
# first (`at X Y click`), or keys reach nothing.
#   mouse.py SCALE at X Y | click | dbl | right | middle | down | up | drag DX DY | wheel N | hwheel N | shiftwheel N | key NAME | super NAME | sleep S ...
import os, sys
# Synthetic input and screenshots stay inside scripts/linux-nested/start.sh's session, never the
# desktop you're logged into.
if os.environ.get("READER_NESTED") != "1" or os.environ.get("DBUS_SESSION_BUS_ADDRESS", "").startswith(f"unix:path=/run/user/{os.getuid()}/"):
    sys.exit("refusing: not inside the nested GNOME session (source $NESTED_ROOT/env from start.sh)")
import time, gi
gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib
args = sys.argv[1:]
scale = float(args.pop(0))
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
RD = "org.gnome.Mutter.RemoteDesktop"
S = RD + ".Session"
def call(path, iface, method, a=None, rtype=None):
    return bus.call_sync(RD, path, iface, method, a, GLib.VariantType(rtype) if rtype else None, Gio.DBusCallFlags.NONE, 5000, None)
(rd,) = call("/org/gnome/Mutter/RemoteDesktop", RD, "CreateSession", None, "(o)").unpack()
call(rd, S, "Start")
def rel(dx, dy): call(rd, S, "NotifyPointerMotionRelative", GLib.Variant("(dd)", (dx, dy)))
def button(b, down): call(rd, S, "NotifyPointerButton", GLib.Variant("(ib)", (b, down)))
def keysym(k, down): call(rd, S, "NotifyKeyboardKeysym", GLib.Variant("(ub)", (k, down)))
LEFT, RIGHT, MIDDLE = 0x110, 0x111, 0x112
NAMED = {"Up": 0xff52, "Down": 0xff54, "f": 0x66, "F11": 0xffc8, "Escape": 0xff1b, "End": 0xff57, "Home": 0xff50, "Return": 0xff0d}
while args:
    op = args.pop(0)
    if op == "at":
        x, y = float(args.pop(0)) / scale, float(args.pop(0)) / scale
        for _ in range(10): rel(-1000, -1000)
        time.sleep(0.1)
        for _ in range(20): rel(x / 20, y / 20); time.sleep(0.01)
        time.sleep(0.25)
    elif op == "click":
        button(LEFT, True); time.sleep(0.05); button(LEFT, False); time.sleep(0.2)
    elif op == "dbl":
        for _ in range(2): button(LEFT, True); time.sleep(0.04); button(LEFT, False); time.sleep(0.08)
        time.sleep(0.3)
    elif op == "right":
        button(RIGHT, True); time.sleep(0.05); button(RIGHT, False); time.sleep(0.4)
    elif op == "middle":
        button(MIDDLE, True); time.sleep(0.05); button(MIDDLE, False); time.sleep(0.2)
    elif op == "down":
        button(LEFT, True); time.sleep(0.15)
    elif op == "up":
        button(LEFT, False); time.sleep(0.3)
    elif op == "drag":
        dx, dy = float(args.pop(0)) / scale, float(args.pop(0)) / scale
        button(LEFT, True); time.sleep(0.2)
        for _ in range(30): rel(dx / 30, dy / 30); time.sleep(0.03)
        time.sleep(0.3); button(LEFT, False); time.sleep(0.4)
    elif op == "wheel":
        steps = int(args.pop(0))
        for _ in range(abs(steps)):
            call(rd, S, "NotifyPointerAxisDiscrete", GLib.Variant("(ui)", (0, 1 if steps > 0 else -1))); time.sleep(0.03)
        time.sleep(0.3)
    elif op == "hwheel":
        steps = int(args.pop(0))
        for _ in range(abs(steps)):
            call(rd, S, "NotifyPointerAxisDiscrete", GLib.Variant("(ui)", (1, 1 if steps > 0 else -1))); time.sleep(0.03)
        time.sleep(0.3)
    elif op == "shiftwheel":
        steps = int(args.pop(0))
        keysym(0xffe1, True)
        for _ in range(abs(steps)):
            call(rd, S, "NotifyPointerAxisDiscrete", GLib.Variant("(ui)", (0, 1 if steps > 0 else -1))); time.sleep(0.03)
        keysym(0xffe1, False); time.sleep(0.3)
    elif op == "super":
        k = NAMED[args.pop(0)]
        keysym(0xffeb, True); keysym(k, True); time.sleep(0.05); keysym(k, False); keysym(0xffeb, False); time.sleep(0.5)
    elif op == "key":
        k = NAMED[args.pop(0)]
        keysym(k, True); time.sleep(0.05); keysym(k, False); time.sleep(0.3)
    elif op == "sleep":
        time.sleep(float(args.pop(0)))
    else:
        sys.exit(f"unknown op {op}")
call(rd, S, "Stop")
