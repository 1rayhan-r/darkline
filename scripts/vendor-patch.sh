#!/bin/sh
# Regenerates vendor/CRATE.patch from the tree: the vendored crate against the release it was
# copied from (crates.io, in Cargo's registry), as `diff -ruN a b`. The patches are ours (why each exists: the [patch] section of
# Cargo.toml); one fix is one commit. To move to a new release: copy it into vendor/CRATE, apply
# the patch (patch -p1 -d vendor/CRATE < vendor/CRATE.patch), then run this. A vendored crate's own
# tests run outside the workspace, so on the registry's crates: hayro-font's need the vendored
# hayro-cmap (cargo test --config 'patch.crates-io.hayro-cmap.path="../hayro-cmap"').
#   scripts/vendor-patch.sh hayro-syntax [hayro-interpret ...]
set -eu
cd "$(dirname "$0")/.."
for crate in "$@"; do
  version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "vendor/$crate/Cargo.toml" | head -1)
  pristine=$(ls -d "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/"$crate-$version" 2>/dev/null | head -1)
  [ -n "$pristine" ] || { echo "$crate $version isn't in Cargo's registry: cargo fetch first" >&2; exit 1; }
  tmp=$(mktemp -d)
  cp -R "$pristine" "$tmp/a" && cp -R "vendor/$crate" "$tmp/b"
  rm -rf "$tmp/a/.cargo-ok" "$tmp/a/.cargo_vcs_info.json" "$tmp/b/.cargo_vcs_info.json" "$tmp/b/target"
  # No timestamps on the file lines: a regenerated patch changes only where the code does, so
  # branches patching the same crate merge (re-run this after a merge to settle it).
  (cd "$tmp" && { diff -ruN a b || [ $? -eq 1 ]; } | sed -E 's/^((---|\+\+\+) [^\t]+)\t.*$/\1/' > patch)
  mv "$tmp/patch" "vendor/$crate.patch"
  rm -rf "$tmp"
  echo "vendor/$crate.patch: $(grep -c '^diff ' "vendor/$crate.patch") files"
done
