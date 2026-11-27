#!/bin/bash
# Dropping images, in real Wayland windows in a nested GNOME Shell (start.sh), dragged from a
# GTK window: on a document's page sidebar (new pages between pages, saved as an update), on an
# empty window (a new untitled document, saved through the portal's dialog), and on a page (the
# image added to it). Screenshots go to out/image-drop/; each check prints ok or FAIL.
#   scripts/linux-nested/image-drop.sh [SCALE]
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
SCALE=${1:-1.5}
APP=${APP:-target/release/reader-desktop}
CLI=${CLI:-target/release/$(sed -n 's/^name = "\(.*\)"$/\1/p' apps/cli/Cargo.toml | tail -1)}
OUT=out/image-drop; mkdir -p "$OUT"
# A nested session of its own: other agents run theirs, and start.sh or stop.sh on a shared root
# would end another's shell.
export NESTED_ROOT=${NESTED_ROOT:-/tmp/reader-nested-image-drop}
ROOT=$NESTED_ROOT
$HERE/start.sh "$SCALE" >/dev/null || exit 1
. "$ROOT/env" || exit 1
# Everything below must reach the nested shell, not the desktop you're logged into.
if [ "${READER_NESTED:-}" != 1 ] || [ "$WAYLAND_DISPLAY" != nested-0 ] || [ "$XDG_RUNTIME_DIR" != "$ROOT/rt" ]; then
  echo "not inside the nested session; stopping" >&2
  exit 1
fi
W=$(mktemp -d)
ok() { echo "ok    $1"; }
fail() { echo "FAIL  $1"; }
shot() { python3 -I $HERE/shot.py "$1" >/dev/null; }
px() { python3 -c "print(round($1 * $SCALE))"; }
M="python3 -I $HERE/mouse.py $SCALE"
export READER_GPU=${READER_GPU:-0}
# Test images: a 150 dpi JPEG, a PNG with transparency, a JPEG with no recorded resolution.
python3 -I - "$W" <<'EOF'
import sys
from PIL import Image, ImageDraw
out = sys.argv[1]
im = Image.new("RGB", (1200, 900), (40, 110, 200)); d = ImageDraw.Draw(im)
for i in range(0, 1200, 60): d.rectangle([i, 0, i + 30, 900], fill=(230, 180, 40))
d.ellipse([300, 200, 900, 700], fill=(200, 30, 60)); im.save(f"{out}/photo.jpg", quality=88, dpi=(150, 150))
im = Image.new("RGBA", (600, 300), (0, 0, 0, 0)); d = ImageDraw.Draw(im)
d.rounded_rectangle([20, 20, 580, 280], radius=60, fill=(240, 120, 20, 255)); d.ellipse([220, 70, 380, 230], fill=(255, 255, 255, 0)); im.save(f"{out}/badge.png")
im = Image.new("RGB", (500, 800), (30, 160, 90)); ImageDraw.Draw(im).rectangle([50, 50, 450, 750], outline=(255, 255, 255), width=20); im.save(f"{out}/tall.jpg", quality=90)
EOF
# The magenta drag source's middle, in screenshot pixels.
source_at() {
  python3 -I -c "
from PIL import Image
im = Image.open('$1').convert('RGB'); px = im.load(); w, h = im.size
pts = [(x, y) for y in range(0, h, 4) for x in range(0, w, 4) if px[x, y] == (255, 0, 255)]
xs = [p[0] for p in pts] or [w // 2]; ys = [p[1] for p in pts] or [h // 2]
print((min(xs) + max(xs)) // 2, (min(ys) + max(ys)) // 2)"
}
# drag FROM_SHOT X Y: drag the source's files to window point (X, Y) (points; the window is
# maximised under the 32-point top bar), holding ${HOLD:-0.6} s before letting go.
drag() {
  read -r SX SY < <(source_at "$1")
  POINTER_HOLD=${HOLD:-0.6} python3 -I $HERE/pointer.py "$SCALE" "$SX" "$SY" "$(px "$2")" "$(px "$(python3 -c "print($3 + 32)")")" >/dev/null
}
# Each case its own state, so no session is restored into the next (the empty window stays empty).
run() { name=$1; shift; env RUNE_DIRS_ROOT="$W/dirs-$name" READER_TRACE=1 "$APP" "$@" > "$W/$name.log" 2>&1 & pid=$!; sleep 4; }
stop() { kill $pid 2>/dev/null; wait $pid 2>/dev/null; }
src() { python3 -I $HERE/dragsrc.py "$@" > "$W/src.log" 2>&1 & spid=$!; sleep 2; }
unsrc() { kill $spid 2>/dev/null; wait $spid 2>/dev/null; }

# 1. In the sidebar, the top half of page 2's row: two pages before page 2, one edit, saved as an update.
cp corpus/attention.pdf "$W/doc.pdf"
run sidebar "$W/doc.pdf"
$M at "$(px 640)" "$(px 400)" click ctrl '\' sleep 1
src "$W/photo.jpg" "$W/badge.png"
shot "$W/before.png"
HOLD=3 drag "$W/before.png" 130 330 & dpid=$!
sleep 4.2; shot "$OUT/sidebar-hover.png"; wait $dpid
sleep 3; shot "$OUT/sidebar-dropped.png"
unsrc
$M at "$(px 900)" "$(px 500)" click ctrl s sleep 2
stop
n=$(wc -c < corpus/attention.pdf)
grep -q '2 image pages inserted at page 2' "$W/sidebar.log" && ok "dropped in the sidebar: 2 pages at page 2 ($OUT/sidebar-hover.png, sidebar-dropped.png)" || fail "sidebar drop"
grep -q 'saved .*doc.pdf (incremental' "$W/sidebar.log" && cmp -s -n "$n" corpus/attention.pdf "$W/doc.pdf" && ok "saved as an incremental update (the original bytes unchanged)" || fail "incremental save"
qpdf --check "$W/doc.pdf" >/dev/null 2>&1 && ok "qpdf --check" || fail "qpdf: $(qpdf --check "$W/doc.pdf" 2>&1 | tail -1)"
sizes=$("$CLI" info "$W/doc.pdf" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print(d['page_count'], *[f\"{p['width']:g}x{p['height']:g}\" for p in d['pages'][:4]])")
[ "$sizes" = "17 612x792 576x432 600x300 612x792" ] && ok "pages and sizes: $sizes" || fail "pages and sizes: $sizes"

# 2. On an empty window: a new untitled document, saved where the portal's dialog says.
run empty
src "$W/tall.jpg" "$W/photo.jpg" "$W/badge.png"
shot "$W/before2.png"
drag "$W/before2.png" 300 600
sleep 1.5; shot "$OUT/empty-dropped.png"
unsrc
$M at "$(px 900)" "$(px 500)" click ctrl s sleep 1.5
shot "$OUT/empty-save-dialog.png"
# GTK's save dialog takes no folders in its name field: go to the folder (location bar), then
# Enter saves under the name the app suggested.
mkdir -p "$W/saved"
python3 -I $HERE/rd.py ctrl l sleep 0.5 type "$W/saved/" sleep 0.3 key Return sleep 1.2 key Return sleep 2 >/dev/null 2>&1
shot "$OUT/empty-saved.png"
stop
grep -q 'new document from 3 images' "$W/empty.log" && ok "dropped on an empty window: a new document ($OUT/empty-dropped.png)" || fail "empty-window drop"
sizes=$([ -f "$W/saved/Untitled.pdf" ] && "$CLI" info "$W/saved/Untitled.pdf" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print(d['page_count'], *[f\"{p['width']:g}x{p['height']:g}\" for p in d['pages']])")
[ "$sizes" = "3 500x800 576x432 600x300" ] && ok "Save asked where (suggesting Untitled.pdf); saved with its pages in order: $sizes ($OUT/empty-save-dialog.png)" || fail "untitled save: ${sizes:-no file}"
[ -f "$W/saved/Untitled.pdf" ] && qpdf --check "$W/saved/Untitled.pdf" >/dev/null 2>&1 && ok "qpdf --check" || fail "qpdf (new document)"
python3 -c "import sys; d=open('$W/saved/Untitled.pdf','rb').read(); sys.exit(0 if open('$W/photo.jpg','rb').read() in d and open('$W/tall.jpg','rb').read() in d else 1)" && ok "the JPEGs went in byte for byte" || fail "JPEG bytes"
[ -d "$W/dirs-empty/cache" ] && [ -z "$(ls "$W/dirs-empty"/cache/*/untitled 2>/dev/null)" ] && ok "the untitled file under the cache is gone once saved" || fail "untitled file: $(ls "$W/dirs-empty"/cache/*/untitled 2>&1)"

# 3. On a page: the image added to that page, as before.
cp corpus/attention.pdf "$W/doc3.pdf"
run page "$W/doc3.pdf"
src "$W/badge.png"
shot "$W/before3.png"
drag "$W/before3.png" 950 620
sleep 1.5; shot "$OUT/page-dropped.png"
unsrc; stop
grep -q 'image badge.png added to page' "$W/page.log" && ok "dropped on a page: added to it ($OUT/page-dropped.png)" || fail "page drop"

$HERE/stop.sh
cp "$W"/*.log "$OUT"/ 2>/dev/null; rm -rf "$W"
