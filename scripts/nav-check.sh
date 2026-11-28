#!/bin/bash
# Back and Forward, headless (the app's --script): in the paper, Go to Page 2, a citation link to
# the references, a zoom step, an outline entry; three Backs (keys), one more with mouse button 4
# (nothing left: nothing happens), mouse button 5 and two Forwards. Then a search run: "Table"
# found from a scrolled view and ⌘G through hits on other pages is one place, Back lands where the
# search started. Each place must come back within a point (nav-check.py on the trace).
# Alt+Left/Right are the keys off macOS; on macOS the script sends ⌘[ and ⌘].
#   scripts/nav-check.sh
set -u
cd "$(dirname "$0")/.."
APP=${APP:-target/release/reader-desktop}
W=$(mktemp -d)
mac() { [ "$(uname)" = Darwin ]; }
# Windows: Git Bash, or WSL running the .exe.
win() { case "$(uname)" in MINGW* | MSYS*) true ;; *) [[ $APP == *.exe ]] ;; esac; }
# Back and Forward keys on this platform.
# The scripts are written with Linux's (menu.rs: Go to Page Ctrl+L, Toggle Sidebar F9, Outline
# Ctrl+Alt+3, Find Next Ctrl+G); Windows has Acrobat's (Ctrl+Shift+N, F4, F12, F3).
keys() {
  if mac; then sed 's/"name":"Left","alt":true/"name":"[","cmd":true/g; s/"name":"Right","alt":true/"name":"]","cmd":true/g; s/"name":"l","cmd":true/"name":"g","cmd":true,"alt":true/g; s/"name":"F9"/"name":"1","cmd":true,"alt":true/g'
  elif win; then sed 's/"name":"l","cmd":true/"name":"n","cmd":true,"shift":true/g; s/"name":"F9"/"name":"F4"/g; s/"name":"3","cmd":true,"alt":true/"name":"F12"/g; s/"name":"g","cmd":true,"shift":true/"name":"F3","shift":true/g; s/"name":"g","cmd":true/"name":"F3"/g'
  else cat; fi
}
keys > "$W/jumps.json" <<'EOF'
{"events":[{"t":0.5,"type":"move","x":600,"y":500},{"t":0.8,"type":"key","name":"l","cmd":true},{"t":1.1,"type":"type","text":"2"},{"t":1.3,"type":"key","name":"Enter"},{"t":1.9,"type":"move","x":LX,"y":LY},{"t":2.1,"type":"tap","x":LX,"y":LY},{"t":2.5,"type":"key","name":"=","cmd":true},{"t":2.8,"type":"key","name":"3","cmd":true,"alt":true},{"t":3.4,"type":"tap","key":"o4"},{"t":3.8,"type":"key","name":"F9"},{"t":4.2,"type":"key","name":"Left","alt":true},{"t":4.5,"type":"key","name":"Left","alt":true},{"t":4.8,"type":"key","name":"Left","alt":true},{"t":5.1,"type":"tap","x":900,"y":500,"button":"back"},{"t":5.4,"type":"tap","x":900,"y":500,"button":"forward"},{"t":5.7,"type":"key","name":"Right","alt":true},{"t":6,"type":"key","name":"Right","alt":true},{"t":6.4,"type":"move","x":900,"y":501}]}
EOF
keys > "$W/search.json" <<'EOF'
{"events":[{"t":0.5,"type":"move","x":600,"y":500},{"t":0.7,"type":"wheel","x":600,"y":500,"dx":0,"dy":-300},{"t":1,"type":"key","name":"f","cmd":true},{"t":1.3,"type":"type","text":"Table"},{"t":2.3,"type":"key","name":"g","cmd":true},{"t":2.6,"type":"key","name":"g","cmd":true},{"t":2.9,"type":"key","name":"g","cmd":true},{"t":3.2,"type":"key","name":"g","cmd":true,"shift":true},{"t":3.4,"type":"key","name":"Escape"},{"t":3.7,"type":"key","name":"Left","alt":true},{"t":4,"type":"key","name":"Right","alt":true},{"t":4.3,"type":"move","x":600,"y":501}]}
EOF
run() { env RUNE_DIRS_ROOT="$W/dirs-$1" READER_GPU=0 READER_TRACE=1 timeout 60 "$APP" --realtime --size 1180x860 --scale 1 --script "$W/$1.json" --snap "$W/$1.png" --at "$2" corpus/attention.pdf > "$W/$1.log" 2>&1; }
fail=0
# Where page 2's first citation ([326, 99, 338, 108], to the references on page 11) is once Go to
# Page has shown it, from the window's own layout (the toolbar's height differs by platform).
head -c 200 "$W/jumps.json" | sed 's/{"t":1.9.*//; s/,$/]}/' > "$W/probe.json"
env RUNE_DIRS_ROOT="$W/dirs-probe" READER_GPU=0 timeout 60 "$APP" --realtime --size 1180x860 --scale 1 --script "$W/probe.json" --tree "$W/tree.json" --at 1.8 corpus/attention.pdf > /dev/null 2>&1
read -r LX LY < <(python3 -I -c "
import json
def find(n):
    if isinstance(n, dict):
        if n.get('key') == 'page-1' and 'bounds' in n: return n['bounds']
        n = list(n.values())
    for v in n if isinstance(n, list) else []:
        b = find(v)
        if b: return b
b = find(json.load(open('$W/tree.json'))); z = b[2] / 612
print(round(b[0] + 332 * z), round(b[1] + 103.5 * z))")
sed -i.bak "s/\"x\":LX,\"y\":LY/\"x\":$LX,\"y\":$LY/g" "$W/jumps.json"
run jumps 6.5
grep -q 'link to page 11' "$W/jumps.log" && echo "ok    a citation link followed to page 11" || { echo "FAIL  link"; fail=1; }
r=$(python3 -I scripts/nav-check.py "$W/jumps.log" | tail -1)
[ "$r" = "pushes 3 backs 3 forwards 3 all within 1 pt" ] && echo "ok    Go to Page, link, outline; back and forward: $r" || { echo "FAIL  jumps: $r"; python3 -I scripts/nav-check.py "$W/jumps.log"; fail=1; }
run search 4.4
r=$(python3 -I scripts/nav-check.py "$W/search.log" | tail -1)
[ "$r" = "pushes 1 backs 1 forwards 1 all within 1 pt" ] && echo "ok    a search and a run of ⌘G is one place: $r" || { echo "FAIL  search: $r"; python3 -I scripts/nav-check.py "$W/search.log"; fail=1; }
rm -rf "$W"
exit $fail
