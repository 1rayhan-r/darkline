#!/usr/bin/python3 -I
# Screenshot of the nested shell through the XDG Screenshot portal: shot.py OUT.png
import os, sys
# Synthetic input and screenshots stay inside scripts/linux-nested/start.sh's session, never the
# desktop you're logged into.
if os.environ.get("READER_NESTED") != "1" or os.environ.get("DBUS_SESSION_BUS_ADDRESS", "").startswith(f"unix:path=/run/user/{os.getuid()}/"):
    sys.exit("refusing: not inside the nested GNOME session (source $NESTED_ROOT/env from start.sh)")
import sys, shutil, urllib.parse, gi
gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
loop = GLib.MainLoop()
token = "oslshot"
sender = bus.get_unique_name()[1:].replace(".", "_")
handle = f"/org/freedesktop/portal/desktop/request/{sender}/{token}"
result = {}
def on_response(conn, sender_name, path, iface, signal, params):
    code, res = params.unpack()
    result["code"], result["res"] = code, res
    loop.quit()
bus.signal_subscribe("org.freedesktop.portal.Desktop", "org.freedesktop.portal.Request", "Response", handle, None, Gio.DBusSignalFlags.NONE, on_response)
bus.call_sync("org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Screenshot", "Screenshot",
              GLib.Variant("(sa{sv})", ("", {"handle_token": GLib.Variant("s", token), "interactive": GLib.Variant("b", False)})), None, Gio.DBusCallFlags.NONE, 10000, None)
GLib.timeout_add_seconds(15, loop.quit)
loop.run()
if result.get("code") != 0:
    sys.exit(f"portal said {result}")
src = urllib.parse.unquote(urllib.parse.urlparse(result["res"]["uri"]).path)
shutil.move(src, sys.argv[1])
print(sys.argv[1])
