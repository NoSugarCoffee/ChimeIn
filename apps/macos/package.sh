#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"
source ./toolchain.sh

if [[ ! -s out/sample.wav ]]; then
  say -v Tingting -r 160 -o out/input.aiff '今天先不要发布这个版本，等 Lisa 确认一下 API，明天再决定要不要上线。'
  afconvert -f WAVE -d LEI16@16000 -c 1 out/input.aiff out/sample.wav
  rm -f out/input.aiff
fi

if [[ ! -s out/silero.gguf ]]; then
  for candidate in \
    "$HOME/Library/Application Support/orca/speech-models/silero-vad-v6.2/silero-vad-v6.2-F32.gguf" \
    "$HOME/codespace/handy-prototype/Handy/src-tauri/resources/models/silero-vad-v6.2-F32.gguf"; do
    if [[ -f "$candidate" ]]; then
      cp "$candidate" out/silero.gguf
      break
    fi
  done
fi
if [[ ! -s out/silero.gguf ]]; then
  echo "Missing out/silero.gguf (Silero VAD v6.2 F32 weights)" >&2
  exit 1
fi

./generate-icons.sh

BUILD_PROFILE="${CHIMEIN_PROFILE:-release}"
if [[ "$BUILD_PROFILE" == "release" ]]; then
  cargo build --locked --release
  BIN_PATH="target/release/chimein"
else
  cargo build --locked
  BIN_PATH="target/debug/chimein"
fi

BUNDLE="out/ChimeIn.app"
DEST="$BUNDLE/Contents"
rm -rf "$BUNDLE"
mkdir -p "$DEST"/{Resources,MacOS}
cp Info.plist "$DEST/Info.plist"
cp "$BIN_PATH" "$DEST/MacOS/chimein"
cp out/silero.gguf out/sample.wav out/ChimeIn.icns out/menu-template@2x.png "$DEST/Resources/"
source ../../scripts/macos-vad.sh
verify_vad "$DEST/Resources/silero.gguf"
python3 ../../scripts/bundle-notices.py aarch64-apple-darwin "$DEST/Resources/Notices.txt"

IME="$DEST/Resources/ChimeIn Inline.app"
mkdir -p "$IME/Contents/"{MacOS,Resources,Resources/en.lproj,Resources/zh-Hans.lproj}
cp InlineInfo.plist "$IME/Contents/Info.plist"
cp out/ChimeIn.icns "$IME/Contents/Resources/ChimeIn.icns"
cp out/menu-template@2x.png "$IME/Contents/Resources/menu-template@2x.png"
printf '"com.chimein.inputmethod.Inline.voice" = "ChimeIn Inline";\n' > "$IME/Contents/Resources/en.lproj/InfoPlist.strings"
printf '"com.chimein.inputmethod.Inline.voice" = "ChimeIn 框内听写";\n' > "$IME/Contents/Resources/zh-Hans.lproj/InfoPlist.strings"

cp "$(dirname "$BIN_PATH")/ChimeInInline" "$IME/Contents/MacOS/ChimeInInline"

# Reuse a local signing identity so TCC grants survive rebuilds.
if [[ -n "${CHIMEIN_SIGN_IDENTITY+x}" ]]; then
  SIGN_ID="$CHIMEIN_SIGN_IDENTITY"
else
  AUTO_ID="$(security find-identity -v -p codesigning 2>/dev/null \
    | awk -F'"' '/Apple Development:|Developer ID Application:/ { print $2; exit }')"
  SIGN_ID="${AUTO_ID:--}"
fi
codesign -s "$SIGN_ID" --force "$IME"
codesign -s "$SIGN_ID" --force "$BUNDLE"
codesign --verify --strict --deep "$BUNDLE"

echo "Built & verified: $PWD/$BUNDLE (identity: $SIGN_ID)"
