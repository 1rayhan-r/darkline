#!/bin/sh
# The mobile apps' sample document, apps/sample/Sample.pdf (both apps' Try a sample: a paragraph to
# highlight, a small form, a signature field), made by reader-ops (crates/ops/examples/mobile_sample.rs).
# English for now. Run it after changing the example.
#   scripts/mobile-sample.sh
set -eu
cd "$(dirname "$0")/.."
mkdir -p apps/sample
cargo run -q --release -p reader-ops --example mobile_sample -- apps/sample/Sample.pdf
