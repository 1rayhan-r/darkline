#!/bin/bash
# Words cut short, in every language: each scene in scripts/fit/ (the toolbar, the sidebar's tabs,
# the tools, markup and crop rows, Split View's pane headers and chooser, Compare's "n of N",
# Settings, the dialogs, the pills) opened headless in each language the app speaks (and en-XA,
# the pseudo-language, from a build with --features pseudo), then every text measured against
# the room it was given (examples/fit_check.rs). Scenes open through the menus by command id
# (menu.rs), so this runs on macOS, where the menu bar is. Trees are kept in out/fit/; exit 1 if
# any interface text is cut. The document's own words (tab titles, outline entries, paths) may be.
#   scripts/fit-check.sh APP [LANG...]
set -u
cd "$(dirname "$0")/.."
APP=$1; shift
LANGS="$*"
[ -n "$LANGS" ] || LANGS="en $(ls crates/i18n/locales | sed -n 's/\.ftl$//p' | grep -v '^en$' | tr '\n' ' ') en-XA"
OUT=out/fit
rm -rf "$OUT"; mkdir -p "$OUT"
S=$(mktemp -d); cp corpus/progit.pdf "$S/progit.pdf"; cp corpus/attention.pdf "$S/attention.pdf"
cargo build -q --release -p reader-desktop --example fit_check || exit 1
for lang in $LANGS; do
  for sc in scripts/fit/*.json; do
    name=$(basename "$sc" .json)
    at=3; [ "$name" = compare ] && at=9
    rm -rf "$S/dirs"
    READER_LANGUAGE=$lang RUNE_DIRS_ROOT="$S/dirs" "$APP" --size 1180x860 --script "$sc" --at $at \
      --tree "$OUT/$lang-$name.json" "$S/attention.pdf" "$S/progit.pdf" > /dev/null 2>> "$OUT/app.log"
  done
done
rm -rf "$S"
# Tab titles, outline entries, the log's path: the document's words, cut as they must be.
target/release/examples/fit_check --skip "${FIT_SKIP:-/tabs-strip-list/,/sidebar-list/,/set-logs/words/}" "$OUT"/*.json
