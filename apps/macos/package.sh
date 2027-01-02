#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"
source ./toolchain.sh

if [[ ! -s out/sample.wav ]]; then
  say -v Tingting -r 160 -o out/input.aiff '今天先不要发布这个版本，等 Lisa 确认一下 API，明天再决定要不要上线。'
  afconvert -f WAVE -d LEI16@16000 -c 1 out/input.aiff out/sample.wav
  rm -f out/input.aiff
fi

source ../../scripts/macos-vad.sh
if [[ ! -s out/silero.gguf ]]; then
  rm -f out/silero.gguf
  VAD_WORK="$(mktemp -d "${TMPDIR:-/tmp}/chimein-vad.XXXXXX")"
  (
    trap 'rm -rf "$VAD_WORK"' EXIT
    cd ../..
    prepare_vad "$VAD_WORK"
  )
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
  BIN_DIR="target/release"
else
  cargo build --locked
  BIN_DIR="target/debug"
fi

BUNDLE="out/ChimeIn.app"
DEST="$BUNDLE/Contents"
rm -rf "$BUNDLE"
mkdir -p "$DEST"/{Resources,MacOS,Frameworks,Resources/rime,Resources/en.lproj,Resources/zh-Hans.lproj}
cp Info.plist "$DEST/Info.plist"
printf 'APPL????' > "$DEST/PkgInfo"
cp "$BIN_DIR/chimein" "$DEST/MacOS/chimein"
cp "$BIN_DIR/ChimeInIME" "$DEST/MacOS/ChimeInIME"
cp "$RIME_DYLIB" "$DEST/Frameworks/librime.1.19.2.dylib"
chmod 755 "$DEST/Frameworks/librime.1.19.2.dylib" "$DEST/MacOS/chimein" "$DEST/MacOS/ChimeInIME"
install_name_tool -id "@loader_path/librime.1.19.2.dylib" "$DEST/Frameworks/librime.1.19.2.dylib"
install_name_tool -change "@rpath/librime.1.dylib" "@loader_path/../Frameworks/librime.1.19.2.dylib" "$DEST/MacOS/chimein"
install_name_tool -change "@rpath/librime.1.dylib" "@loader_path/../Frameworks/librime.1.19.2.dylib" "$DEST/MacOS/ChimeInIME"

for exe in chimein ChimeInIME; do
  if otool -L "$DEST/MacOS/$exe" | grep -q '@rpath/librime'; then
    echo "Unexpected unresolved @rpath/librime reference in $exe" >&2
    exit 1
  fi
  if ! otool -L "$DEST/MacOS/$exe" | grep -q '@loader_path/../Frameworks/librime.1.19.2.dylib'; then
    echo "Missing @loader_path librime reference in $exe" >&2
    exit 1
  fi
  if otool -L "$DEST/MacOS/$exe" | grep -q '/opt/homebrew'; then
    echo "Unexpected Homebrew runtime path in $exe" >&2
    exit 1
  fi
done

cp out/silero.gguf out/sample.wav out/ChimeIn.icns out/menu-template@2x.png "$DEST/Resources/"
cp "$RIME_DATA_SRC/default.yaml" \
   "$RIME_DATA_SRC/chimein_pinyin.schema.yaml" \
   "$RIME_DATA_SRC/pinyin_simp.dict.yaml" \
   "$DEST/Resources/rime/"
# macOS Input Method bundles resolve display names from UTF-16 InfoPlist.strings
# inside each .lproj directory. With CFBundleDevelopmentRegion=en, locales outside
# zh-Hans automatically fall back to en.lproj/InfoPlist.strings ("ChimeIn"), while
# an unlocalized root Resources/InfoPlist.strings would override all .lproj files
# under CoreFoundation/LaunchServices.
write_infoplist_strings() {
  local dest="$1"
  local display="$2"
  printf '%s\n' \
    "\"CFBundleDisplayName\" = \"$display\";" \
    "\"CFBundleName\" = \"$display\";" \
    "\"com.chimein.inputmethod.chimein.pinyin\" = \"$display\";" \
    | iconv -f UTF-8 -t UTF-16 > "$dest"
}
rm -f "$DEST/Resources/InfoPlist.strings"
write_infoplist_strings "$DEST/Resources/zh-Hans.lproj/InfoPlist.strings" "茶米输入法"
write_infoplist_strings "$DEST/Resources/en.lproj/InfoPlist.strings" "ChimeIn"
test ! -e "$DEST/Resources/InfoPlist.strings"
test "$(plutil -extract CFBundleDisplayName raw "$DEST/Resources/zh-Hans.lproj/InfoPlist.strings")" = "茶米输入法"
test "$(plutil -extract CFBundleDisplayName raw "$DEST/Resources/en.lproj/InfoPlist.strings")" = "ChimeIn"
verify_vad "$DEST/Resources/silero.gguf"
python3 ../../scripts/bundle-notices.py aarch64-apple-darwin "$DEST/Resources/Notices.txt"

# Reuse a local signing identity so TCC grants survive rebuilds.
if [[ -n "${CHIMEIN_SIGN_IDENTITY+x}" ]]; then
  SIGN_ID="$CHIMEIN_SIGN_IDENTITY"
else
  AUTO_ID="$(security find-identity -v -p codesigning 2>/dev/null \
    | awk -F'"' '/Apple Development:|Developer ID Application:/ { print $2; exit }')"
  SIGN_ID="${AUTO_ID:--}"
fi
SIGN_ARGS=(--force)
if [[ "$SIGN_ID" == "Developer ID Application:"* ]]; then
  SIGN_ARGS+=(--options runtime --timestamp)
fi
codesign -s "$SIGN_ID" "${SIGN_ARGS[@]}" "$DEST/Frameworks/librime.1.19.2.dylib"
codesign -s "$SIGN_ID" "${SIGN_ARGS[@]}" "$DEST/MacOS/ChimeInIME"
codesign -s "$SIGN_ID" "${SIGN_ARGS[@]}" "$DEST/MacOS/chimein"
codesign -s "$SIGN_ID" "${SIGN_ARGS[@]}" "$BUNDLE"
codesign --verify --strict --deep "$BUNDLE"

echo "Built & verified: $PWD/$BUNDLE (identity: $SIGN_ID)"

if [[ "${CHIMEIN_BUILD_PKG:-}" == "1" || "${CHIMEIN_BUILD_DMG:-}" == "1" ]]; then
  ./package-pkg.sh
fi
if [[ "${CHIMEIN_BUILD_DMG:-}" == "1" ]]; then
  ./package-dmg.sh
fi
