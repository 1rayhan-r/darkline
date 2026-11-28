#!/bin/bash
# Scanning in real Wayland windows in a nested GNOME Shell (start.sh), against the fake eSCL
# scanner over HTTP (crates/scan/examples/escl_fake.rs): Insert from Scanner opens the row, a
# two-sided feeder run lands page by page (shot mid-run and done), the options popover; a jam
# mid-batch with its warning; and the scanner held by an agent's \`derringer scan\` (in use by
# another session). Input is the app's own replay (--window-script), as in document.sh.
# Screenshots go to out/scan/; each check prints ok or FAIL.
#   scripts/linux-nested/scan.sh [SCALE] [PAGES]   (PAGES: a folder of JPEG pages; default drawn ones)
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
SCALE=${1:-1.5}
PAGES=${2:-}
APP=${APP:-target/release/reader-desktop}
CLI=${CLI:-target/release/derringer}
FAKE=${FAKE:-target/release/examples/escl_fake}
OUT=out/scan; mkdir -p "$OUT"
ROOT=${NESTED_ROOT:-/tmp/reader-nested}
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
shot() { python3 -I $HERE/shot.py "$OUT/$1.png" >/dev/null; }
# fake NAME ARGS...: a fake scanner of its own; its address in $URL.
fake() {
  local name=$1; shift
  "$FAKE" ${PAGES:+--pages "$PAGES"} "$@" > "$W/$name.url" 2>&1 &
  FAKE_PID=$!
  for _ in $(seq 50); do [ -s "$W/$name.url" ] && break; sleep 0.1; done
  URL=$(head -1 "$W/$name.url")
}
# dirs NAME: app folders whose prefs open the row with Ctrl+Alt+J and know the fake scanner.
dirs() {
  mkdir -p "$W/$1/config/dev.kommander.derringer"
  echo "{\"shortcuts.linux\":{\"scan\":\"mod+alt+j\"},\"scan\":{\"last\":[\"escl:$URL\",\"Fake MFP-9000\"],\"addresses\":[\"$URL\"]}}" > "$W/$1/config/dev.kommander.derringer/prefs.json"
}
open='{"t":1.5,"type":"key","name":"j","cmd":true,"ctrl":true,"alt":true}'

# A two-sided feeder run of 4 sheets, a page every 0.8 s.
fake run --sheets 4 --ms 800
dirs run
cp corpus/attention.pdf "$W/doc.pdf"
echo "{\"events\":[$open,{\"t\":3.0,\"type\":\"tap\",\"key\":\"scan-go\"},{\"t\":28.0,\"type\":\"tap\",\"key\":\"scan-options\"},{\"t\":31.0,\"type\":\"move\",\"x\":500,\"y\":400}]}" > "$W/run.json"
env RUNE_DIRS_ROOT="$W/run" READER_TRACE=1 timeout 32 "$APP" --window-script "$W/run.json" "$W/doc.pdf" > "$W/app-run.log" 2>&1 &
APP_PID=$!
sleep 2.8; shot idle
sleep 5; shot scanning
sleep 19; shot done
sleep 2.5; shot options
wait $APP_PID; kill $FAKE_PID 2>/dev/null
grep -q 'rune-script-error' "$W/app-run.log" && fail "run: $(grep rune-script-error "$W/app-run.log")"
n=$(grep -c 'OCR page' "$W/app-run.log")
[ "$n" -ge 1 ] && ok "a two-sided run, page by page, text read ($n pages; $OUT/scanning.png, $OUT/done.png, $OUT/options.png)" || fail "run ($n pages read)"

# A jam after 3 pages.
fake jam --sheets 5 --jam 3 --ms 300
dirs jam
cp corpus/attention.pdf "$W/doc-jam.pdf"
echo "{\"events\":[$open,{\"t\":3.0,\"type\":\"tap\",\"key\":\"scan-go\"},{\"t\":16.0,\"type\":\"move\",\"x\":500,\"y\":400}]}" > "$W/jam.json"
env RUNE_DIRS_ROOT="$W/jam" READER_TRACE=1 timeout 17 "$APP" --window-script "$W/jam.json" "$W/doc-jam.pdf" > "$W/app-jam.log" 2>&1 &
APP_PID=$!
sleep 14; shot jam
wait $APP_PID; kill $FAKE_PID 2>/dev/null
grep -rq 'scan ended after 3 side(s): Some(Jam)' "$W/jam/logs" && ok "a jam after page 3, the pages before it kept ($OUT/jam.png)" || fail "jam (none reported)"

# An agent scanning with the CLI holds the scanner: the row says so.
fake agent --sheets 8 --ms 1000
dirs agent
cp corpus/attention.pdf "$W/doc-agent.pdf"
env RUNE_DIRS_ROOT="$W/agent" timeout 60 "$CLI" scan "$URL" --source feeder --no-ocr -o "$W/agent.pdf" > "$W/cli.log" 2>&1 &
CLI_PID=$!
sleep 1.5
echo "{\"events\":[$open,{\"t\":3.0,\"type\":\"tap\",\"key\":\"scan-go\"},{\"t\":6.0,\"type\":\"move\",\"x\":500,\"y\":400}]}" > "$W/agent.json"
env RUNE_DIRS_ROOT="$W/agent" READER_TRACE=1 timeout 7 "$APP" --window-script "$W/agent.json" "$W/doc-agent.pdf" > "$W/app-agent.log" 2>&1 &
APP_PID=$!
sleep 5; shot in-use
wait $APP_PID
# The agent's scan goes on untouched by the row asking after the scanner.
wait $CLI_PID; code=$?
kill $FAKE_PID 2>/dev/null
[ $code = 0 ] && ok "the scanner in use by an agent's scan, which finished ($OUT/in-use.png)" || fail "the agent's scan ended $code: $(tail -2 "$W/cli.log")"

$HERE/stop.sh
cp "$W"/app*.log "$W"/cli.log "$OUT"/ 2>/dev/null; rm -rf "$W"
