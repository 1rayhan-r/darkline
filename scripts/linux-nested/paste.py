#!/usr/bin/python3 -I
# Print the Wayland clipboard's text. Wayland gives the selection only to the focused client, so
# this shows a small GTK 4 window, reads once it has focus, and exits.
import os, sys
# Synthetic input and screenshots stay inside scripts/linux-nested/start.sh's session, never the
# desktop you're logged into.
if os.environ.get("READER_NESTED") != "1" or os.environ.get("DBUS_SESSION_BUS_ADDRESS", "").startswith(f"unix:path=/run/user/{os.getuid()}/"):
    sys.exit("refusing: not inside the nested GNOME session (source $NESTED_ROOT/env from start.sh)")
import gi
gi.require_version("Gdk", "4.0"); gi.require_version("Gtk", "4.0")
from gi.repository import Gdk, Gtk, GLib
Gtk.init()
loop = GLib.MainLoop()
win = Gtk.Window(title="paste-probe", default_width=200, default_height=100)
out = {}
def done(c, res):
    try: out["t"] = c.read_text_finish(res)
    except Exception as e: out["e"] = str(e)
    loop.quit()
def read():
    cb = win.get_clipboard()
    print("formats:", cb.get_formats().to_string(), "local:", cb.is_local())
    cb.read_text_async(None, done)
    return False
win.present()
GLib.timeout_add(700, read)
GLib.timeout_add_seconds(6, loop.quit)
loop.run()
print(repr(out.get("t")) if "t" in out else "ERR " + out.get("e", "timeout"))
