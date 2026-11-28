#!/usr/bin/env bash
# require-signed.sh <platform>...: a stable release (RELEASE_CHANNEL=stable, which a check from
# main also is) ships only signed builds: each platform named (macos, windows) must be. Dev
# builds may go out unsigned (macOS signed ad hoc, Windows not at all) while the Developer ID and
# Windows signing are pending.
#
# Environment: RELEASE_CHANNEL, MACOS_SIGNED and WINDOWS_SIGNED (true when that platform's builds
# are signed).
. "$(dirname "$0")/lib.sh"

[ "${RELEASE_CHANNEL:-}" = stable ] || exit 0
for platform in "$@"; do
  case "$platform" in
    macos)
      [ "${MACOS_SIGNED:-}" = true ] ||
        die "Stable releases need macOS signed with the Developer ID and notarized; the release environment lacks the Apple values (APPLE_SIGNING_CERTIFICATE, APPLE_NOTARY_KEY, APPLE_TEAM_ID, APPLE_NOTARY_KEY_ID, APPLE_NOTARY_ISSUER_ID)."
      ;;
    windows)
      [ "${WINDOWS_SIGNED:-}" = true ] ||
        die "Stable releases need Authenticode-signed Windows builds, and this workflow signs none yet (Hex signs through Azure Artifact Signing)."
      ;;
    *) die "require-signed.sh: unknown platform $platform" ;;
  esac
done
echo "Every platform is signed for this stable release: $*."
