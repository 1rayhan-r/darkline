# reader-ocr benchmark

A small corpus with exact ground truth, plus a harness that scores every
engine on it. Images and ground truth are generated, not committed.

```sh
cd crates/ocr
scripts/fetch-models.sh --all          # models (PP-OCR, ocrs)
bench/fetch-sources.sh                 # public-domain texts, UDHR, local photos
python3 -m venv /tmp/v && /tmp/v/bin/pip install pillow numpy
/tmp/v/bin/python -I bench/gen.py      # writes bench/data/ (gitignored)
cargo run --release -p reader-ocr --features ocrs --example bench -- \
    --engines vision,paddle:v6s:v6s,paddle:v6t:v6t,ocrs,tesseract
```

`--only clean,phone` limits cases by id prefix, `--fast` uses
`Quality::Fast`, `--no-refine` turns off glyph snapping, `--json out.json`
saves per-case scores, and `BENCH_DUMP=dir` writes every text layer as JSON.
Tesseract needs the `tesseract` CLI and traineddata in
`~/.cache/reader-ocr/tessdata` (eng, chi_sim, jpn, ara from tessdata_fast plus
the `configs` folder).

## Corpus (43 images)

Every page is rendered word by word with Pillow + raqm from macOS system
fonts, so each word's glyph box, line, block and reading-order index are
exact. Degradations are applied afterwards and the boxes are transformed with
them.

| category | images | what |
|---|---|---|
| clean | 4 | 300 dpi single-column pages (Times, Georgia, Palatino, Helvetica), light scan noise |
| phone | 3 | 300 dpi page photographed: perspective, lighting falloff, shadow, blur, JPEG |
| phone-hard | 3 | 12 MP photo of a curled page: strong defocus, steeper perspective, JPEG q55 |
| scan-hard | 3 | 200 dpi, faded ink, bleed-through, speckles, heavy noise, 1.2 degree skew |
| lowres | 3 | 150 dpi scans, one with 9 pt text |
| lowres-100dpi | 2 | 100 dpi scans |
| screenshot | 3 | UI at 1x and 2x, one dark mode: title bar, sidebar, paragraphs, buttons |
| figure | 3 | bar chart (ticks, legend, rotated axis label), box diagram, page with chart and caption |
| multicol | 3 | two- and three-column articles with a spanning title and abstract |
| rotated | 4 | pages turned 90, 180, 270 degrees and skewed 4 degrees |
| cjk | 2 | Simplified Chinese and Japanese (UDHR), horizontal |
| cjk-vertical | 1 | vertical Japanese, columns right to left |
| arabic | 1 | Arabic (UDHR), right to left |
| nontext | 8 | six photos, a chart with no text, a noise texture: should give no words |

Sources: Project Gutenberg #1342, #1228, #2701 (public domain), the UDHR
translations in the NLTK `udhr2` corpus, macOS desktop pictures (local only).
The corpus is synthetic. It measures relative quality, box fit and reading
order well; absolute accuracy on real scans will be lower.

## Metrics

- **Word F1**: multiset match of normalised tokens (NFKC, quotes and dashes
  unified; CJK tokens are characters), order-independent.
- **Copy CER**: character error rate of `TextLayer::text()` against the
  ground-truth copy text (hyphenated words joined, reading order). This is
  what a user gets when they select all and copy.
- **Reading order**: share of matched words in the longest correctly ordered
  subsequence. Not scored for figures and screenshots, where order is
  ambiguous.
- **Box IoU**: word quad bounds against the word's glyph box, for words with
  matching text. **Along-line IoU** compares only the extent along the line,
  which is what a selection highlight has to get right (word boxes take the
  line's height by design, so full IoU is lower for short words like "a").
- **Time**: wall time per image after a warm-up run, on an Apple M5 Max.
- **Phantom words**: words reported on the non-text images.
