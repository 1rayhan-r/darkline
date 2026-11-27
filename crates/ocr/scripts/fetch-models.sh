#!/bin/sh
# Download the PP-OCR models reader-ocr uses into a models directory
# (default: $READER_OCR_MODELS or ~/.cache/reader-ocr/models) and check them.
#
#   scripts/fetch-models.sh            # default set (about 47 MB)
#   scripts/fetch-models.sh --all      # plus comparison models used by the benchmark
#
# All models are Apache-2.0, from https://huggingface.co/PaddlePaddle (official ONNX exports).
set -e
DIR="${READER_OCR_MODELS:-$HOME/.cache/reader-ocr/models}"
BASE=https://huggingface.co/PaddlePaddle
mkdir -p "$DIR"

fetch() { # name file sha256
  mkdir -p "$DIR/$1"
  out="$DIR/$1/$2"
  if [ ! -s "$out" ]; then
    curl -sfL -o "$out.part" "$BASE/$1_onnx/resolve/main/$2" && mv "$out.part" "$out"
  fi
  if [ -n "$3" ]; then
    got=$(shasum -a 256 "$out" | cut -d' ' -f1)
    [ "$got" = "$3" ] || { echo "checksum mismatch for $1/$2" >&2; exit 1; }
  fi
}

# Default set: detection + recognition (Latin, Chinese, Japanese), fast pair,
# Arabic, page orientation.
fetch PP-OCRv6_small_det inference.onnx d73e0058b7a8086bbd57f3d10b8bcd4ff95363f67e06e2762b5e814fe9c9410e
fetch PP-OCRv6_small_det inference.yml 193f435274bf9f0b5f71a929bbfbcf148282df7e633b34e7c373e8f44741b516
fetch PP-OCRv6_small_rec inference.onnx 5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634
fetch PP-OCRv6_small_rec inference.yml ab078671bb49f06228eadccd34f1bb501e157f7a047095ffb943ba81512c77d1
fetch PP-OCRv6_tiny_det inference.onnx 193bab7a04fca699a6c82e6abb5b81bdb28177f0abd4062552b04908dafb19f8
fetch PP-OCRv6_tiny_det inference.yml 3ac018be6f97499a08faa3bbdeb33640968d9307f6736d152902747a9f259593
fetch PP-OCRv6_tiny_rec inference.onnx 9ef676d6ed3c88256a2d92c640c44f25b0c40947e111b14b8be8f594091563e6
fetch PP-OCRv6_tiny_rec inference.yml 66170210bad538e83fff3c4a3867e547d6bf20b50d64b20347c4b913f3034ea1
fetch arabic_PP-OCRv5_mobile_rec inference.onnx 799113ebf267fbe742deb99eb36e8d42c9ddc5291ceacf92add41b4d52a59110
fetch arabic_PP-OCRv5_mobile_rec inference.yml 21368419e6c016c31db55d316d59e11c128e1913e6e6fe10287084710043d3a6
fetch PP-LCNet_x1_0_doc_ori inference.onnx af9a0a4f317ff0709ce752067807f819cb15d883f8ecad89f28df1c6ee2d9c92
fetch PP-LCNet_x1_0_doc_ori inference.yml 9e195eb729a8173588cd0e8a852c8b373aa606e79e77b4ac7d8346f5426caf26

if [ "$1" = "--all" ]; then
  for m in PP-OCRv5_mobile_det PP-OCRv5_mobile_rec PP-OCRv6_medium_det PP-OCRv6_medium_rec korean_PP-OCRv5_mobile_rec eslav_PP-OCRv5_mobile_rec; do
    fetch $m inference.onnx ""
    fetch $m inference.yml ""
  done
  # ocrs comparison models (CC-BY-SA-4.0, English only; benchmark only).
  mkdir -p "$DIR/ocrs"
  for f in text-detection.onnx text-recognition.onnx; do
    [ -s "$DIR/ocrs/$f" ] || curl -sfL -o "$DIR/ocrs/$f" "https://ocrs-models.s3-accelerate.amazonaws.com/$f"
  done
fi
echo "models in $DIR"
