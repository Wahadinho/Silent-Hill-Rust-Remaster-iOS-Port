#!/usr/bin/env bash
set -euo pipefail

if [ $# -lt 1 ]; then
    echo "Upotreba: $0 /putanja/do/Silent_Hill.cue [izlazni_folder]"
    exit 1
fi

CUE_PATH="$1"
OUT_DIR="${2:-$HOME/Desktop/SilentHill-iOS-Data}"

echo "[1/2] Konvertujem disc i racunam osvetljenje na Macu u: $OUT_DIR"
cargo run --release -p app -- \
  --headless \
  --frames 1 \
  --disc "$CUE_PATH" \
  --app-dir "$OUT_DIR" || true

if [ -d "$OUT_DIR/data" ]; then
    echo "[2/2] Gotovo! Prebaci folder '$OUT_DIR/data' u iPad Files -> On My iPad -> Silent Hill: RR"
    du -sh "$OUT_DIR/data"
else
    echo "Greska: folder '$OUT_DIR/data' nije kreiran."
    exit 1
fi
