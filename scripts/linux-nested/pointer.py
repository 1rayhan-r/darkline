#!/usr/bin/python3 -I
# Drag with Mutter's RemoteDesktop pointer from (x0,y0) to (x1,y1), in screenshot pixels, using
# relative motion from the top-left corner (no ScreenCast stream needed).
#   pointer.py SCALE x0 y0 x1 y1 [right]
# POINTER_HOLD=s holds the button at the end for s seconds before letting go (default 0.5).
import os, sys
# Synthetic input and screenshots stay inside scripts/linux-nested/start.sh's session, never the
# desktop you're logged into.
if os.environ.get("READER_NESTED") != "1" or os.environ.get("DBUS_SESSION_BUS_ADDRESS", "").startswith(f"unix:path=/run/user/{os.getuid()}/"):
    sys.exit("refusing: not inside the nested GNOME session (source $NESTED_ROOT/env from start.sh)")
import sys, time, gi
gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib
scale, x0, y0, x1, y1 = map(float, sys.argv[1:6])
x0, y0, x1, y1 = x0 / scale, y0 / scale, x1 / scale, y1 / scale
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
def call(path, iface, method, args=None, rtype=None):
    return bus.call_sync("org.gnome.Mutter.RemoteDesktop", path, iface, method, args, GLib.VariantType(rtype) if rtype else None, Gio.DBusCallFlags.NONE, 5000, None)
RD = "org.gnome.Mutter.RemoteDesktop"
(rd,) = call("/org/gnome/Mutter/RemoteDesktop", RD, "CreateSession", None, "(o)").unpack()
S = RD + ".Session"
call(rd, S, "Start")
def rel(dx, dy): call(rd, S, "NotifyPointerMotionRelative", GLib.Variant("(dd)", (dx, dy)))
BTN = 0x111 if sys.argv[6:7] == ["right"] else 0x110
def button(down): call(rd, S, "NotifyPointerButton", GLib.Variant("(ib)", (BTN, down)))
for _ in range(10): rel(-1000, -1000)
time.sleep(0.2)
steps = 20
for i in range(steps): rel(x0 / steps, y0 / steps); time.sleep(0.01)
time.sleep(0.3)
button(True); time.sleep(0.2)
for i in range(40):
    rel((x1 - x0) / 40, (y1 - y0) / 40); time.sleep(0.05)
time.sleep(float(os.environ.get("POINTER_HOLD", "0.5")))
button(False); time.sleep(1.0)
call(rd, S, "Stop")
print("dragged")
