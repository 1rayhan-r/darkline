#!/usr/bin/python3 -I
# Pointer and keys in the nested shell through Mutter's RemoteDesktop API, in screenshot pixels
# (divided by SCALE into logical points). Positions are reached by parking the pointer in the
# top-left corner and moving relatively, so no ScreenCast stream is needed. Keys go to the window
# with keyboard focus, and the headless shell doesn't focus a newly opened window: click into it
# first (`at X Y click`), or keys reach nothing. Each run's input session blurs the window when it
# stops, which ends an input method's composition: screenshot a preedit before the run exits.
#   mouse.py SCALE at X Y | click | dbl | right | middle | back | forward | down | up | drag DX DY | wheel N | hwheel N
#                  | shiftwheel N | altwheel N | type TEXT | key NAME | shift NAME | ctrl NAME | alt NAME | super NAME
#                  | chord MODS NAME (MODS like shift+alt) | rel DX DY (from where it is) | sleep S ...
# `type` holds Shift for capitals and the shifted symbols of a US layout; `key` takes the names in
# NAMED (Tab, BackSpace, Return, arrows...) or one character. `shift Tab` is Shift+Tab.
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
# Mutter drops the first key event of a new session typing into a window an earlier session
# typed into (GTK and Rune alike: "Ada Lovelace" arrived as "da Lovelace"). A Shift tap and a
# short pause take that loss, so the first real key arrives.
keysym(0xffe1, True); keysym(0xffe1, False); time.sleep(0.1)
LEFT, RIGHT, MIDDLE, BACK, FORWARD = 0x110, 0x111, 0x112, 0x113, 0x114
NAMED = {
    "Up": 0xff52, "Down": 0xff54, "Left": 0xff51, "Right": 0xff53, "Home": 0xff50, "End": 0xff57,
    "PageUp": 0xff55, "PageDown": 0xff56, "Return": 0xff0d, "Enter": 0xff0d, "Escape": 0xff1b,
    "Tab": 0xff09, "BackSpace": 0xff08, "Delete": 0xffff, "space": 0x20, "F7": 0xffc4, "F11": 0xffc8,
}
SHIFT, CTRL, ALT, SUPER = 0xffe1, 0xffe3, 0xffe9, 0xffeb
# Characters a US layout types with Shift.
SHIFTED = set('~!@#$%^&*()_+{}|:"<>?')
def sym(name):
    """A key name from NAMED, or a single character (its keysym: Latin-1 as is, else 0x01000000 + code point)."""
    if name in NAMED: return NAMED[name]
    if len(name) != 1: sys.exit(f"unknown key {name!r}")
    c = ord(name)
    return c if c < 0x100 else 0x01000000 + c
def tap(k):
    keysym(k, True); time.sleep(0.03); keysym(k, False); time.sleep(0.03)
def chord(mod, k):
    keysym(mod, True); time.sleep(0.02); tap(k); keysym(mod, False); time.sleep(0.05)
def type_text(text):
    for ch in text:
        k = sym("Return" if ch == "\n" else "Tab" if ch == "\t" else ch)
        if ch.isupper() or ch in SHIFTED: chord(SHIFT, k)
        else: tap(k)
while args:
    op = args.pop(0)
    if op == "at":
        x, y = float(args.pop(0)) / scale, float(args.pop(0)) / scale
        for _ in range(10): rel(-1000, -1000)
        time.sleep(0.1)
        for _ in range(20): rel(x / 20, y / 20); time.sleep(0.01)
        time.sleep(0.25)
    elif op == "rel":
        # Relative to where the pointer is, without parking it (a menu stays open).
        dx, dy = float(args.pop(0)) / scale, float(args.pop(0)) / scale
        for _ in range(10): rel(dx / 10, dy / 10); time.sleep(0.01)
        time.sleep(0.2)
    elif op == "click":
        button(LEFT, True); time.sleep(0.05); button(LEFT, False); time.sleep(0.2)
    elif op == "dbl":
        for _ in range(2): button(LEFT, True); time.sleep(0.04); button(LEFT, False); time.sleep(0.08)
        time.sleep(0.3)
    elif op == "right":
        button(RIGHT, True); time.sleep(0.05); button(RIGHT, False); time.sleep(0.4)
    elif op == "middle":
        button(MIDDLE, True); time.sleep(0.05); button(MIDDLE, False); time.sleep(0.2)
    elif op in ("back", "forward"):
        b = BACK if op == "back" else FORWARD
        button(b, True); time.sleep(0.05); button(b, False); time.sleep(0.3)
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
    elif op == "altwheel":
        steps = int(args.pop(0))
        keysym(ALT, True); time.sleep(0.1)
        for _ in range(abs(steps)):
            call(rd, S, "NotifyPointerAxisDiscrete", GLib.Variant("(ui)", (0, 1 if steps > 0 else -1))); time.sleep(0.03)
        time.sleep(0.2); keysym(ALT, False); time.sleep(0.3)
    elif op == "chord":
        mods = [{"shift": SHIFT, "ctrl": CTRL, "alt": ALT, "super": SUPER}[m] for m in args.pop(0).split("+")]
        k = sym(args.pop(0))
        for m in mods: keysym(m, True); time.sleep(0.02)
        tap(k)
        for m in reversed(mods): keysym(m, False); time.sleep(0.02)
        time.sleep(0.3)
    elif op == "type":
        type_text(args.pop(0)); time.sleep(0.2)
    elif op in ("shift", "ctrl", "alt", "super"):
        chord({"shift": SHIFT, "ctrl": CTRL, "alt": ALT, "super": SUPER}[op], sym(args.pop(0))); time.sleep(0.3)
    elif op == "key":
        tap(sym(args.pop(0))); time.sleep(0.25)
    elif op == "sleep":
        time.sleep(float(args.pop(0)))
    else:
        sys.exit(f"unknown op {op}")
call(rd, S, "Stop")
