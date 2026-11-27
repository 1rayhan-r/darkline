#!/usr/bin/python3 -I
# Type into the nested shell's focused window through Mutter's RemoteDesktop API.
#   rd.py type "text"   rd.py key Return   rd.py ctrl l
import os, sys
# Synthetic input and screenshots stay inside scripts/linux-nested/start.sh's session, never the
# desktop you're logged into.
if os.environ.get("READER_NESTED") != "1" or os.environ.get("DBUS_SESSION_BUS_ADDRESS", "").startswith(f"unix:path=/run/user/{os.getuid()}/"):
    sys.exit("refusing: not inside the nested GNOME session (source $NESTED_ROOT/env from start.sh)")
import sys, time, gi
gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
def call(path, iface, method, args=None, rtype=None):
    return bus.call_sync("org.gnome.Mutter.RemoteDesktop", path, iface, method, args, GLib.VariantType(rtype) if rtype else None, Gio.DBusCallFlags.NONE, 5000, None)
(session,) = call("/org/gnome/Mutter/RemoteDesktop", "org.gnome.Mutter.RemoteDesktop", "CreateSession", None, "(o)").unpack()
S = "org.gnome.Mutter.RemoteDesktop.Session"
call(session, S, "Start")
# Mutter drops the first key event of a new session typing into a window an earlier session typed
# into ("Ada Lovelace" arrived as "da Lovelace"): a Shift tap and a short pause take that loss.
call(session, S, "NotifyKeyboardKeysym", GLib.Variant("(ub)", (0xffe1, True)))
call(session, S, "NotifyKeyboardKeysym", GLib.Variant("(ub)", (0xffe1, False)))
time.sleep(0.1)
KEYSYMS = {"Return": 0xff0d, "Escape": 0xff1b, "ctrl": 0xffe3, "slash": 0x2f, "Tab": 0xff09, "F4": 0xffc1, "BackSpace": 0xff08}
def sym(ch): return KEYSYMS.get(ch) or ord(ch)
def tap(k, delay=0.02):
    call(session, S, "NotifyKeyboardKeysym", GLib.Variant("(ub)", (k, True))); time.sleep(delay)
    call(session, S, "NotifyKeyboardKeysym", GLib.Variant("(ub)", (k, False))); time.sleep(delay)
args = sys.argv[1:]
while args:
    op = args.pop(0)
    if op == "type":
        for ch in args.pop(0): tap(sym(ch))
    elif op == "key":
        tap(sym(args.pop(0)))
    elif op == "ctrl":
        k = sym(args.pop(0))
        call(session, S, "NotifyKeyboardKeysym", GLib.Variant("(ub)", (0xffe3, True)))
        tap(k)
        call(session, S, "NotifyKeyboardKeysym", GLib.Variant("(ub)", (0xffe3, False)))
    elif op == "alt":
        k = sym(args.pop(0))
        call(session, S, "NotifyKeyboardKeysym", GLib.Variant("(ub)", (0xffe9, True)))
        tap(k)
        call(session, S, "NotifyKeyboardKeysym", GLib.Variant("(ub)", (0xffe9, False)))
    elif op == "sleep":
        time.sleep(float(args.pop(0)))
call(session, S, "Stop")
