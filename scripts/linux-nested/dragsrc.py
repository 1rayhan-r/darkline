#!/usr/bin/python3 -I
# A magenta GTK 4 window that offers FILEs (text/uri-list, in order) when dragged: dragsrc.py FILE...
import os, sys
# Synthetic input and screenshots stay inside scripts/linux-nested/start.sh's session, never the
# desktop you're logged into.
if os.environ.get("READER_NESTED") != "1" or os.environ.get("DBUS_SESSION_BUS_ADDRESS", "").startswith(f"unix:path=/run/user/{os.getuid()}/"):
    sys.exit("refusing: not inside the nested GNOME session (source $NESTED_ROOT/env from start.sh)")
import sys, gi
gi.require_version("Gtk", "4.0"); gi.require_version("Gdk", "4.0")
from gi.repository import Gtk, Gdk, Gio, GLib
uris = "".join(Gio.File.new_for_path(p).get_uri() + "\r\n" for p in sys.argv[1:])
app = Gtk.Application(application_id="dev.test.dragsrc", flags=Gio.ApplicationFlags.NON_UNIQUE)
def activate(app):
    win = Gtk.ApplicationWindow(application=app, title="drag-source", default_width=240, default_height=160)
    area = Gtk.Box(hexpand=True, vexpand=True)
    css = Gtk.CssProvider()
    css.load_from_string("box { background: #ff00ff; }")
    Gtk.StyleContext.add_provider_for_display(Gdk.Display.get_default(), css, Gtk.STYLE_PROVIDER_PRIORITY_USER)
    src = Gtk.DragSource(actions=Gdk.DragAction.COPY)
    src.connect("prepare", lambda s, x, y: Gdk.ContentProvider.new_for_bytes("text/uri-list", GLib.Bytes.new(uris.encode())))
    src.connect("drag-end", lambda s, d, deleted: print("drag-end", flush=True))
    area.add_controller(src)
    win.set_child(area)
    win.present()
app.connect("activate", activate)
app.run([])
