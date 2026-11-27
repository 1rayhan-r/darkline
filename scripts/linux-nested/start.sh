#!/bin/bash
# A headless GNOME Shell on its own D-Bus session, settings and runtime dir, at a fractional
# scale: real Wayland windows, the XDG portals, screenshots and synthetic input, without touching
# the desktop you're logged into. Needs gnome-shell (and Xwayland for X11 apps).
#   scripts/linux-nested/start.sh [SCALE] [WxH]    # default 1.5 1920x1200; writes $ROOT/env
#   scripts/linux-nested/stop.sh
set -eu
SCALE=${1:-1.5}
SIZE=${2:-1920x1200}
ROOT=${NESTED_ROOT:-/tmp/reader-nested}
HERE=$(cd "$(dirname "$0")" && pwd)
"$HERE/stop.sh" 2>/dev/null || true
rm -rf "$ROOT"; mkdir -p "$ROOT/cfg/glib-2.0/settings" "$ROOT/rt"
chmod 700 "$ROOT/rt"
cat > "$ROOT/cfg/glib-2.0/settings/keyfile" <<EOF
[org/gnome/mutter]
experimental-features=['scale-monitor-framebuffer']

[org/gnome/desktop/notifications]
show-banners=false

[org/gnome/desktop/interface]
enable-hot-corners=false
EOF
export XDG_CONFIG_HOME=$ROOT/cfg XDG_RUNTIME_DIR=$ROOT/rt GSETTINGS_BACKEND=keyfile
unset WAYLAND_DISPLAY DISPLAY
dbus-daemon --session --fork --print-address=3 --print-pid=4 3>"$ROOT/bus" 4>"$ROOT/buspid"
export DBUS_SESSION_BUS_ADDRESS=$(cat "$ROOT/bus")
nohup gnome-shell --headless --wayland --virtual-monitor "$SIZE" --wayland-display nested-0 > "$ROOT/shell.log" 2>&1 &
echo $! > "$ROOT/shellpid"
for _ in $(seq 50); do [ -S "$ROOT/rt/nested-0" ] && break; sleep 0.2; done
sleep 2
if [ ! -S "$ROOT/rt/nested-0" ] || ! gdbus call --session --dest org.gnome.Shell --object-path /org/gnome/Shell --method org.freedesktop.DBus.Peer.Ping >/dev/null 2>&1; then
  echo "the nested GNOME Shell didn't start (see $ROOT/shell.log)" >&2
  exit 1
fi
X=$(sed -n 's/.*Using public X11 display \(:[0-9]*\).*/\1/p' "$ROOT/shell.log" | head -1)
A=$(ls "$ROOT"/rt/.mutter-Xwaylandauth.* 2>/dev/null | head -1 || true)
cat > "$ROOT/env" <<EOF
export XDG_CONFIG_HOME=$ROOT/cfg XDG_RUNTIME_DIR=$ROOT/rt GSETTINGS_BACKEND=keyfile
export DBUS_SESSION_BUS_ADDRESS=$DBUS_SESSION_BUS_ADDRESS WAYLAND_DISPLAY=nested-0 READER_NESTED=1
export DISPLAY=${X:-:99} XAUTHORITY=${A:-/dev/null}
EOF
. "$ROOT/env"
python3 -I "$HERE/scale.py" "$SCALE"
echo "$ROOT/env"
