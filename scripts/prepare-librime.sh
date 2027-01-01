#!/usr/bin/env bash
# Download and SHA-256-verify the pinned official macOS librime release
# (BSD-3-Clause; plugins such as librime-lua/octagram/predict are excluded).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DEST="${CHIMEIN_RIME_DIR:-$ROOT/vendor/librime}"
VERSION="1.19.2"
ARCHIVE="rime-${VERSION}-macOS-universal.tar.bz2"
URL="https://github.com/rime/librime/releases/download/${VERSION}/${ARCHIVE}"
EXPECTED_SHA256="5d31e4a2f9d93410e0a63e6f5787104446b08225c08693e2c66ec93e78a64bd4"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "prepare-librime.sh is for macOS hosts; on Linux install librime-dev or set CHIMEIN_RIME_LIB_DIR" >&2
  exit 0
fi

STAMP="$DEST/.sha256"
DYLIB="$DEST/lib/librime.${VERSION}.dylib"
if [[ -f "$STAMP" && -f "$DYLIB" && "$(cat "$STAMP")" == "$EXPECTED_SHA256" ]]; then
  echo "Verified cached librime ${VERSION} at $DEST"
  exit 0
fi

WORK="$(mktemp -d "${TMPDIR:-/tmp}/chimein-librime-XXXXXXXX")"
trap 'rm -rf "$WORK"' EXIT

curl --fail --silent --show-error --location --retry 3 --output "$WORK/$ARCHIVE" "$URL"
echo "${EXPECTED_SHA256}  ${WORK}/${ARCHIVE}" | shasum -a 256 -c -

tar -xjf "$WORK/$ARCHIVE" -C "$WORK"

rm -rf "$DEST"
mkdir -p "$DEST/include" "$DEST/lib"
cp "$WORK/dist/include/rime_api.h" "$DEST/include/rime_api.h"
cp "$WORK/dist/lib/librime.${VERSION}.dylib" "$DEST/lib/librime.${VERSION}.dylib"
ln -sf "librime.${VERSION}.dylib" "$DEST/lib/librime.1.dylib"
ln -sf "librime.1.dylib" "$DEST/lib/librime.dylib"
if [[ -f "$WORK/version-info.txt" ]]; then
  cp "$WORK/version-info.txt" "$DEST/version-info.txt"
fi
printf '%s\n' "$EXPECTED_SHA256" > "$STAMP"

echo "Prepared librime ${VERSION} (BSD-3-Clause, no external plugins) at $DEST"
