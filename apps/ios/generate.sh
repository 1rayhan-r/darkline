#!/bin/sh
# Makes apps/ios/Reader.xcodeproj from project.yml (the project file isn't checked in), with the
# product's name, bundle id and version read where they are spelled (scripts/brand.sh), and the
# core's xcframework built if it isn't there.
#   apps/ios/generate.sh
# DEVELOPMENT_TEAM (environment) is the signing team for a device; the simulator needs none.
set -eu
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
. "$ROOT/scripts/brand.sh"
# The core's xcframework is named for crates/ffi's library (LIB).
export APP_NAME="$NAME" APP_ID="$ID" APP_VERSION="$VERSION" DEVELOPMENT_TEAM="${DEVELOPMENT_TEAM:-}"
export CORE_FRAMEWORK="../../target/ios/$LIB.xcframework"
# The core, when it hasn't been built (scripts/build-ios-xcframework.sh rebuilds it after changes).
[ -d "$ROOT/target/ios/$LIB.xcframework" ] || "$ROOT/scripts/build-ios-xcframework.sh"
# About's crate list and commit (bundled from target/ios/about).
"$ROOT/scripts/ios-about.sh"
cd "$ROOT/apps/ios"
xcodegen generate --quiet
