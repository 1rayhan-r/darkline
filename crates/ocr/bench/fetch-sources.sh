#!/bin/sh
# Fetch the public-domain texts used by gen.py into ~/.cache/reader-ocr/sources.
set -e
S="${OCR_BENCH_SOURCES:-$HOME/.cache/reader-ocr/sources}"
mkdir -p "$S" && cd "$S"
M=https://mirrors.xmission.com/gutenberg
[ -s pg1342.txt ] || curl -sfL -o pg1342.txt $M/1/3/4/1342/1342-0.txt   # Pride and Prejudice
[ -s pg1228.txt ] || curl -sfL -o pg1228.txt $M/1/2/2/1228/1228-0.txt   # On the Origin of Species
[ -s pg2701.txt ] || curl -sfL -o pg2701.txt $M/2/7/0/2701/2701-0.txt   # Moby Dick
if [ ! -d udhr_zip/udhr2 ]; then
  mkdir -p udhr_zip && cd udhr_zip
  curl -sfL -o udhr2.zip https://raw.githubusercontent.com/nltk/nltk_data/gh-pages/packages/corpora/udhr2.zip
  unzip -qo udhr2.zip && cd ..
fi
# Non-text photos: macOS desktop pictures (local use only, never committed).
mkdir -p photos
for f in "Catalina Coast" "The Beach" "Tree" "The Cliffs" "The Desert" "Valley Light"; do
  [ -s "photos/$f.png" ] || sips -s format png -Z 2400 "/System/Library/Desktop Pictures/.thumbnails/$f.heic" --out "photos/$f.png" >/dev/null 2>&1 || echo "skipped photo $f"
done
