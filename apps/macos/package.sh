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

RIME_LIB_DIR="${CHIMEIN_RIME_LIB_DIR:-${CHIMEIN_RIME_DIR:+${CHIMEIN_RIME_DIR}/lib}}"
if [[ -z "$RIME_LIB_DIR" ]]; then
  ../../scripts/prepare-librime.sh
  RIME_LIB_DIR="../../vendor/librime/lib"
fi
RIME_DYLIB="$RIME_LIB_DIR/librime.1.19.2.dylib"
if [[ ! -f "$RIME_DYLIB" ]]; then
  echo "Missing librime dylib: $RIME_DYLIB" >&2
  exit 1
fi
RIME_DATA_SRC="../../crates/chimein-rime/data"
for f in default.yaml chimein_pinyin.schema.yaml pinyin_simp.dict.yaml; do
  if [[ ! -f "$RIME_DATA_SRC/$f" ]]; then
    echo "Missing bundled Rime data file: $RIME_DATA_SRC/$f" >&2
    exit 1
  fi
done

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
mkdir -p "$DEST"/{Resources,MacOS,Frameworks}
cp Info.plist "$DEST/Info.plist"
cp "$BIN_PATH" "$DEST/MacOS/chimein"
cp "$RIME_DYLIB" "$DEST/Frameworks/librime.1.19.2.dylib"
chmod 755 "$DEST/Frameworks/librime.1.19.2.dylib"
install_name_tool -id "@loader_path/librime.1.19.2.dylib" "$DEST/Frameworks/librime.1.19.2.dylib"
install_name_tool -change "@rpath/librime.1.dylib" "@loader_path/../Frameworks/librime.1.19.2.dylib" "$DEST/MacOS/chimein"

# Settings imports trial-deploy Rime dictionaries, so the main app must resolve the bundled dylib.
if otool -L "$DEST/MacOS/chimein" | grep -q '@rpath/librime'; then
  echo "Unexpected unresolved @rpath/librime reference in chimein" >&2
  exit 1
fi
if ! otool -L "$DEST/MacOS/chimein" | grep -q '@loader_path/../Frameworks/librime.1.19.2.dylib'; then
  echo "Missing @loader_path librime reference in chimein" >&2
  exit 1
fi
cp out/silero.gguf out/sample.wav out/ChimeIn.icns out/menu-template@2x.png "$DEST/Resources/"
source ../../scripts/macos-vad.sh
verify_vad "$DEST/Resources/silero.gguf"
python3 ../../scripts/bundle-notices.py aarch64-apple-darwin "$DEST/Resources/Notices.txt"

IME="$DEST/Resources/ChimeIn Inline.app"
mkdir -p "$IME/Contents/"{MacOS,Frameworks,Resources,Resources/rime,Resources/en.lproj,Resources/zh-Hans.lproj}
cp InlineInfo.plist "$IME/Contents/Info.plist"
cp out/ChimeIn.icns "$IME/Contents/Resources/ChimeIn.icns"
cp out/menu-template@2x.png "$IME/Contents/Resources/menu-template@2x.png"
printf '"com.chimein.inputmethod.Inline.voice" = "ChimeIn Inline";\n' > "$IME/Contents/Resources/en.lproj/InfoPlist.strings"
printf '"com.chimein.inputmethod.Inline.voice" = "ChimeIn 框内听写";\n' > "$IME/Contents/Resources/zh-Hans.lproj/InfoPlist.strings"

cp "$RIME_DATA_SRC/default.yaml" \
   "$RIME_DATA_SRC/chimein_pinyin.schema.yaml" \
   "$RIME_DATA_SRC/pinyin_simp.dict.yaml" \
   "$IME/Contents/Resources/rime/"

cp "$RIME_DYLIB" "$IME/Contents/Frameworks/librime.1.19.2.dylib"
chmod 755 "$IME/Contents/Frameworks/librime.1.19.2.dylib"
install_name_tool -id "@loader_path/librime.1.19.2.dylib" "$IME/Contents/Frameworks/librime.1.19.2.dylib"

cp "$(dirname "$BIN_PATH")/ChimeInInline" "$IME/Contents/MacOS/ChimeInInline"
install_name_tool -change "@rpath/librime.1.dylib" "@loader_path/../Frameworks/librime.1.19.2.dylib" "$IME/Contents/MacOS/ChimeInInline"

# Verify ChimeInInline links only system libraries and the bundled @loader_path librime.
if otool -L "$IME/Contents/MacOS/ChimeInInline" | grep -q '@rpath/librime'; then
  echo "Unexpected unresolved @rpath/librime reference in ChimeInInline" >&2
  exit 1
fi
if ! otool -L "$IME/Contents/MacOS/ChimeInInline" | grep -q '@loader_path/../Frameworks/librime.1.19.2.dylib'; then
  echo "Missing @loader_path librime reference in ChimeInInline" >&2
  exit 1
fi

# Reuse a local signing identity so TCC grants survive rebuilds.
if [[ -n "${CHIMEIN_SIGN_IDENTITY+x}" ]]; then
  SIGN_ID="$CHIMEIN_SIGN_IDENTITY"
else
  AUTO_ID="$(security find-identity -v -p codesigning 2>/dev/null \
    | awk -F'"' '/Apple Development:|Developer ID Application:/ { print $2; exit }')"
  SIGN_ID="${AUTO_ID:--}"
fi
codesign -s "$SIGN_ID" --force "$DEST/Frameworks/librime.1.19.2.dylib"
codesign -s "$SIGN_ID" --force "$IME/Contents/Frameworks/librime.1.19.2.dylib"
codesign -s "$SIGN_ID" --force "$IME"
codesign -s "$SIGN_ID" --force "$BUNDLE"
codesign --verify --strict --deep "$BUNDLE"

echo "Built & verified: $PWD/$BUNDLE (identity: $SIGN_ID)"
