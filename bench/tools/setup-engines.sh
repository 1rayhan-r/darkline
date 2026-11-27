#!/bin/sh
# Build the other engines and tools bench/run.py compares against (--suite engines, readers,
# search_huge) into target/bench-tools/: the engine benchmark's harness from origin/engine-bench
# (PDFium, CoreGraphics, PDFKit; MuPDF, AGPL, as a reference build only), pdf.js under Node, and the
# PDFKit search tool. Nothing here is linked into the product.
set -eu
cd "$(dirname "$0")/../.."
T=target/bench-tools
mkdir -p $T
if [ ! -d $T/engines ]; then
  git archive origin/engine-bench bench/engines | tar -x -C $T && mv $T/bench/engines $T/engines && rm -rf $T/bench
fi
(
  cd $T/engines
  mkdir -p vendor
  [ -d vendor/pdfium-mac-arm64 ] || { mkdir -p vendor/pdfium-mac-arm64 && curl -fsSL https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F8179/pdfium-mac-arm64.tgz | tar xz -C vendor/pdfium-mac-arm64; }
  cargo build --release
  CARGO_TARGET_DIR=target-mupdf cargo build --release --no-default-features --features mupdf
)
ln -sf "$PWD/$T/engines/target/release/engine-bench" $T/engbench
ln -sf "$PWD/$T/engines/target-mupdf/release/engine-bench" $T/engbench-mupdf
swiftc -O bench/tools/pdfkit.swift -o $T/pdfkit
if [ ! -d $T/pdfjs/node_modules/pdfjs-dist ]; then
  mkdir -p $T/pdfjs && (cd $T/pdfjs && npm init -y >/dev/null && npm i --no-audit --no-fund pdfjs-dist@4.10.38 @napi-rs/canvas)
fi
echo "engines ready in $T"
