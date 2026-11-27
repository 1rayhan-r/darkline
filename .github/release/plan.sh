#!/usr/bin/env bash
# plan.sh: decides what this run builds and where it publishes, from the event and the ref, and
# writes the plan to $GITHUB_OUTPUT (Deadbolt's and Hex's .github/release/plan.sh):
#
#   dev    a push to dev (or a dispatch from dev): 0.0.0-dev-<run number> (a full rerun adds
#          .<attempt>, so it never reuses a version), a GitHub prerelease v0.0.0-dev-<run>.
#   check  a dispatch: the same build, signed and verified, published nowhere. From dev it is
#          built as dev; from main, as stable.
#   stable a pushed v<version> tag, or a dispatch from main: the app crates' version
#          (apps/desktop and apps/cli), which must be a new X.Y.Z, as the latest GitHub release
#          v<version>, with docs/releases/<version>.md as its notes when there is one.
#
# Environment: EVENT, REF_NAME, REF_TYPE, CHANNEL, SHA, GITHUB_REPOSITORY, GITHUB_RUN_NUMBER,
# GITHUB_RUN_ATTEMPT, GH_TOKEN, and the commit's apps/*/Cargo.toml in the working directory.
. "$(dirname "$0")/lib.sh"

[ -n "$SHA" ] && [ "$SHA" = "${GITHUB_SHA:-}" ] || die "The checked-out commit $SHA is not this run's commit ${GITHUB_SHA:-}."
pkg_version() {
  awk '/^\[package\]/ { p = 1; next } /^\[/ { p = 0 } p && /^version = "/ { gsub(/^version = "|"$/, ""); print; exit }' "$1"
}
version=$(pkg_version apps/desktop/Cargo.toml)
[ "$(pkg_version apps/cli/Cargo.toml)" = "$version" ] || die "apps/desktop and apps/cli must have the same version."

dev_version="0.0.0-dev-$GITHUB_RUN_NUMBER"
if [ "${GITHUB_RUN_ATTEMPT:-1}" != 1 ]; then dev_version="$dev_version.$GITHUB_RUN_ATTEMPT"; fi

# stable_checks: a stable version must be X.Y.Z and tagged at most at this commit.
stable_checks() {
  [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "Stable releases need an X.Y.Z version in apps/desktop/Cargo.toml, not $version."
  tagged=$(gh api "repos/$GITHUB_REPOSITORY/commits/v$version" --jq .sha 2> /dev/null || true)
  if [ -n "$tagged" ] && [ "$tagged" != "$SHA" ]; then
    die "v$version is already tagged at $tagged; raise the version in apps/desktop and apps/cli for a new release."
  fi
}

case "$CHANNEL" in
  stable)
    case "$REF_TYPE:$REF_NAME" in
      branch:main) ;;
      tag:v*) [ "$REF_NAME" = "v$version" ] || die "Tag $REF_NAME does not match the app version $version." ;;
      *) die "Stable releases run from main or a v<version> tag, not $REF_TYPE $REF_NAME." ;;
    esac
    stable_checks
    release_channel=stable release_version=$version tag="v$version"
    ;;
  dev | check)
    case "$CHANNEL:$REF_TYPE:$REF_NAME" in
      *:branch:dev) release_channel=dev release_version=$dev_version tag="v$dev_version" ;;
      check:branch:main)
        stable_checks
        release_channel=stable release_version=$version tag="v$version"
        ;;
      *) die "The $CHANNEL channel runs from dev$([ "$CHANNEL" = check ] && echo " or main"), not $REF_TYPE $REF_NAME." ;;
    esac
    ;;
  *) die "Unknown channel $CHANNEL." ;;
esac

notes=
[ "$release_channel" != stable ] || [ ! -f "docs/releases/$version.md" ] || notes="docs/releases/$version.md"
{
  echo "sha=$SHA"
  echo "channel=$CHANNEL"
  echo "tag=$tag"
  echo "notes=$notes"
  echo "release-channel=$release_channel"
  echo "release-version=$release_version"
} >> "$GITHUB_OUTPUT"
echo "Releasing $SHA ($CHANNEL) as $release_channel $release_version." >> "${GITHUB_STEP_SUMMARY:-/dev/null}"
