#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"
BRAND="$PWD/../../assets/brand"
mkdir -p "${1:-out}"
cd "${1:-out}"

ICON_SRC="$BRAND/chimein-icon-1024.png"
rm -rf ChimeIn.iconset
rm -f ChimeIn.icns menu-template@2x.png
mkdir -p ChimeIn.iconset
for resolution in 16 32 128 256 512; do
  sips -z "$resolution" "$resolution" "$ICON_SRC" --out "ChimeIn.iconset/icon_${resolution}x${resolution}.png" >/dev/null
  double=$((resolution * 2))
  sips -z "$double" "$double" "$ICON_SRC" --out "ChimeIn.iconset/icon_${resolution}x${resolution}@2x.png" >/dev/null
done
iconutil -c icns ChimeIn.iconset -o ChimeIn.icns

sed 's/currentColor/#000000/g' "$BRAND/chimein-mark-mono.svg" > menu-template.svg
sips -s format png -z 36 36 menu-template.svg --out menu-template@2x.png >/dev/null
