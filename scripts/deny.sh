#!/bin/sh
# Known vulnerabilities, yanked and unmaintained crates in Cargo.lock (deny.toml says which fail),
# against RustSec's advisory database. Needs cargo-deny (cargo install --locked cargo-deny).
#   scripts/deny.sh
set -eu
cd "$(dirname "$0")/.."
exec cargo deny check advisories
