#!/usr/bin/env bash
# release-gate-check.sh: .github/release/require-signed.sh lets a dev build ship unsigned and
# stops a stable one that isn't signed on every platform.
#   scripts/release-gate-check.sh
set -u
cd "$(dirname "$0")/.."
gate=.github/release/require-signed.sh
failed=0
expect() { # expect <ok|fails> <description> <env...> -- <platforms...>
  local want=$1 what=$2
  shift 2
  local env=()
  while [ "$1" != -- ]; do env+=("$1"); shift; done
  shift
  env -i PATH="$PATH" "${env[@]}" bash "$gate" "$@" > /dev/null 2>&1 && got=ok || got=fails
  if [ "$got" = "$want" ]; then echo "ok    $what"; else echo "FAIL  $what (it $got)"; failed=$((failed + 1)); fi
}
expect ok "dev: macOS signed ad hoc and Windows unsigned ship" RELEASE_CHANNEL=dev MACOS_SIGNED=false WINDOWS_SIGNED=false -- macos windows
expect fails "stable: macOS without the Developer ID stops" RELEASE_CHANNEL=stable MACOS_SIGNED=false -- macos
expect fails "stable: macOS with no signing output at all stops" RELEASE_CHANNEL=stable -- macos
expect fails "stable: unsigned Windows stops" RELEASE_CHANNEL=stable MACOS_SIGNED=true WINDOWS_SIGNED=false -- macos windows
expect ok "stable: both signed ship" RELEASE_CHANNEL=stable MACOS_SIGNED=true WINDOWS_SIGNED=true -- macos windows
expect fails "an unknown platform is an error" RELEASE_CHANNEL=stable -- linux
# The workflow runs the gate where macOS is signed and before anything publishes.
grep -q 'require-signed.sh macos$' .github/workflows/release.yml && grep -q 'require-signed.sh macos windows' .github/workflows/release.yml &&
  echo "ok    release.yml runs the gate in sign-macos and publish" || { echo "FAIL  release.yml doesn't run the gate"; failed=$((failed + 1)); }
[ $failed = 0 ] && echo "release-gate-check: all passed" || { echo "release-gate-check: $failed failed"; exit 1; }
