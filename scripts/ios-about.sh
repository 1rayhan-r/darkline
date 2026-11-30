#!/bin/sh
# target/ios/about/: what iOS's About shows that comes from the build. acknowledgements.tsv: every
# third-party crate the core (crates/ffi) links on iOS, `name<tab>version<tab>licence`, sorted, as the
# desktop's build.rs makes its own (vendored crates count; the workspace's own don't; empty if
# cargo can't say). commit: the checkout's short commit.
#   scripts/ios-about.sh   (apps/ios/generate.sh runs it)
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
. "$ROOT/scripts/brand.sh"
OUT="$ROOT/target/ios/about"
mkdir -p "$OUT"
cd "$ROOT"
{ cargo tree -q --locked --offline -p "$FFI" --target aarch64-apple-ios -e normal --prefix none --format '{p}|{l}' 2>/dev/null || true; } |
  sed 's/ (\*)$//' |
  awk -F'|' -v root="$ROOT/" '{
    n = split($1, w, " ")
    path = ""
    for (i = 3; i <= n; i++) if (w[i] ~ /^\(\//) path = substr(w[i], 2, length(w[i]) - 2)
    if (path != "" && index(path, root) == 1 && index(path, root "vendor/") != 1) next
    printf "%s\t%s\t%s\n", w[1], substr(w[2], 2), $2
  }' | sort -u > "$OUT/acknowledgements.tsv"
git rev-parse --short=9 HEAD 2>/dev/null > "$OUT/commit" || : > "$OUT/commit"
