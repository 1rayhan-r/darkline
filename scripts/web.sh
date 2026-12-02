#!/usr/bin/env bash
# The browser build: the desktop app through Rune's web target, with what a browser can't do
# turned off (apps/desktop/Cargo.toml's features: --no-default-features). Runs Rune's own build
# script from the revision the app pins, so the two never drift. A static folder, served as is.
#   scripts/web.sh                 # release, into target/web
#   scripts/web.sh --dev --out D   # Rune's web-build.sh options pass through
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
cargo=${CARGO:-$(rustup which cargo 2>/dev/null || command -v cargo)}
manifest=$("$cargo" metadata --format-version 1 | python3 -c 'import json,sys; print(next(p["manifest_path"] for p in json.load(sys.stdin)["packages"] if p["name"] == "rune"))')
rune=$(dirname "$(dirname "$(dirname "$manifest")")")
out=target/web
for a in "$@"; do [ "$a" = --out ] && out=; done
exec bash "$rune/scripts/web-build.sh" reader-desktop --no-default-features ${out:+--out "$out"} "$@"
