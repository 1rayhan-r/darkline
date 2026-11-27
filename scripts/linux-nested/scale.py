#!/usr/bin/python3 -I
# Set the nested shell's virtual monitor scale: scale.py 1.5
import os, sys
# Synthetic input and screenshots stay inside scripts/linux-nested/start.sh's session, never the
# desktop you're logged into.
if os.environ.get("READER_NESTED") != "1" or os.environ.get("DBUS_SESSION_BUS_ADDRESS", "").startswith(f"unix:path=/run/user/{os.getuid()}/"):
    sys.exit("refusing: not inside the nested GNOME session (source $NESTED_ROOT/env from start.sh)")
import sys, gi
gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib
scale = float(sys.argv[1])
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
def call(method, args, rtype):
    return bus.call_sync("org.gnome.Mutter.DisplayConfig", "/org/gnome/Mutter/DisplayConfig", "org.gnome.Mutter.DisplayConfig", method, args, GLib.VariantType(rtype) if rtype else None, Gio.DBusCallFlags.NONE, -1, None)
serial, monitors, logical, props = call("GetCurrentState", None, "(ua((ssss)a(siiddada{sv})a{sv})a(iiduba(ssss)a{sv})a{sv})").unpack()
(conn, vendor, product, ser), modes, mprops = monitors[0]
cur = next(m for m in modes if m[6].get("is-current"))
print("monitor", conn, "mode", cur[0], "supported scales", [round(s, 3) for s in cur[5]])
best = min(cur[5], key=lambda s: abs(s - scale))
cfg = GLib.Variant("(uua(iiduba(ssa{sv}))a{sv})", (serial, 1, [(0, 0, best, 0, True, [(conn, cur[0], {})])], {}))
bus.call_sync("org.gnome.Mutter.DisplayConfig", "/org/gnome/Mutter/DisplayConfig", "org.gnome.Mutter.DisplayConfig", "ApplyMonitorsConfig", cfg, None, Gio.DBusCallFlags.NONE, -1, None)
print("applied scale", best)
