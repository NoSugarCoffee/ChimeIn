#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"
ROOT="$(cd ../.. && pwd)"
export MACOSX_DEPLOYMENT_TARGET=14.0
export CMAKE_POLICY_VERSION_MINIMUM=3.5
export TRANSCRIBE_CMAKE_ARGS="-DTRANSCRIBE_USE_SYSTEM_BLAS=OFF"

# Prefer Rust 1.97+ (required by longbridge/nsh 0.12.0) and cmake when available locally
if [[ -z "${RUSTUP_HOME:-}" && -x "$HOME/codespace/handy-prototype/run-cbde284e/cargo/bin/cargo" ]]; then
  export RUSTUP_HOME="$HOME/codespace/handy-prototype/run-cbde284e/rustup"
  export CARGO_HOME="$HOME/codespace/handy-prototype/run-cbde284e/cargo"
  export PATH="$CARGO_HOME/bin:$PATH"
fi
if ! command -v cmake >/dev/null 2>&1 && [[ -x "$HOME/codespace/handy-prototype/run-cbde284e/tools/bin/cmake" ]]; then
  export PATH="$HOME/codespace/handy-prototype/run-cbde284e/tools/bin:$PATH"
fi

mkdir -p out vendor

# 1. Ensure pinned longbridge/nsh checkout (v0.12.0)
PINNED_NSH="7b4d3a743925613d6b709ed111032741c7f49383"
if [[ ! -d vendor/nsh/.git ]]; then
  git clone --depth 1 --branch v0.12.0 https://github.com/longbridge/nsh.git vendor/nsh
fi
ACTUAL_NSH="$(git -C vendor/nsh rev-parse HEAD)"
if [[ "$ACTUAL_NSH" != "$PINNED_NSH" ]]; then
  echo "Expected vendor/nsh at $PINNED_NSH, found $ACTUAL_NSH" >&2
  exit 1
fi

# 2. Generate bundled mixed Chinese-English 16 kHz sample.wav if missing
if [[ ! -s out/sample.wav ]]; then
  say -v Tingting -r 160 -o out/input.aiff '今天先不要发布这个版本，等 Lisa 确认一下 API，明天再决定要不要上线。'
  afconvert -f WAVE -d LEI16@16000 -c 1 out/input.aiff out/sample.wav
  rm -f out/input.aiff
fi

# 3. Stage Silero VAD weights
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

# 4. Generate ChimeIn.icns from master Balanced Arch Chime 1024px PNG
ICON_SRC="$ROOT/assets/brand/chimein-icon-1024.png"
rm -rf out/ChimeIn.iconset
mkdir -p out/ChimeIn.iconset
for resolution in 16 32 128 256 512; do
  sips -z "$resolution" "$resolution" "$ICON_SRC" --out "out/ChimeIn.iconset/icon_${resolution}x${resolution}.png" >/dev/null
  double=$((resolution * 2))
  sips -z "$double" "$double" "$ICON_SRC" --out "out/ChimeIn.iconset/icon_${resolution}x${resolution}@2x.png" >/dev/null
done
iconutil -c icns out/ChimeIn.iconset -o out/ChimeIn.icns

# 5. Render crisp 36x36 (18pt@2x) monochrome Balanced Arch Chime template PNG for menu bar & IMK
MONO_SVG="$ROOT/assets/brand/chimein-mark-mono.svg"
CHROME_BIN="${CHROME_BIN:-$(command -v google-chrome || echo "$HOME/.nix-profile/bin/google-chrome")}"
if [[ -x "$CHROME_BIN" && -f "$MONO_SVG" ]]; then
  python3 - "$MONO_SVG" "out/menu-template@2x.png" "$CHROME_BIN" <<'PY'
import pathlib, subprocess, sys, tempfile
svg_path, out_path, chrome = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]), sys.argv[3]
svg = svg_path.read_text().replace("currentColor", "#000000")
with tempfile.TemporaryDirectory() as td:
    html = pathlib.Path(td) / "menu.html"
    html.write_text(f"""<!doctype html><html><head><meta charset="utf-8"><style>
html,body{{margin:0;padding:0;width:36px;height:36px;background:transparent;overflow:hidden;}}
svg{{display:block;width:36px;height:36px;}}
</style></head><body>{svg}</body></html>""")
    subprocess.run([
        chrome, f"--user-data-dir={td}/chrome", "--headless=new", "--disable-gpu", "--hide-scrollbars",
        "--force-device-scale-factor=1", "--default-background-color=00000000",
        "--window-size=36,36", f"--screenshot={out_path.resolve()}", html.as_uri()
    ], check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
PY
else
  sips -z 36 36 "$ICON_SRC" --out out/menu-template@2x.png >/dev/null
fi

# 6. Build Rust + Swift bridge (default release for full native UI & audio speed)
BUILD_PROFILE="${CHIMEIN_PROFILE:-release}"
if [[ "$BUILD_PROFILE" == "release" ]]; then
  cargo build --locked --release
  BIN_PATH="target/release/chimein"
else
  cargo build --locked
  BIN_PATH="target/debug/chimein"
fi

# 7. Assemble ChimeIn.app bundle
BUNDLE="out/ChimeIn.app"
DEST="$BUNDLE/Contents"
rm -rf "$BUNDLE"
mkdir -p "$DEST"/{Resources,Frameworks,MacOS}
cp Info.plist "$DEST/Info.plist"
cp "$BIN_PATH" "$DEST/MacOS/chimein"
if otool -l "$DEST/MacOS/chimein" | grep -F "path $PWD/out (offset " >/dev/null; then
  install_name_tool -delete_rpath "$PWD/out" "$DEST/MacOS/chimein"
fi
cp out/libChimeInShell.dylib "$DEST/Frameworks/libChimeInShell.dylib"
cp out/silero.gguf out/sample.wav out/ChimeIn.icns out/menu-template@2x.png "$DEST/Resources/"

# 8. Assemble nested optional ChimeIn Inline.app IMK helper
IME="$DEST/Resources/ChimeIn Inline.app"
mkdir -p "$IME/Contents/"{MacOS,Resources,Resources/en.lproj,Resources/zh-Hans.lproj}
cp InlineInfo.plist "$IME/Contents/Info.plist"
cp out/ChimeIn.icns "$IME/Contents/Resources/ChimeIn.icns"
cp out/menu-template@2x.png "$IME/Contents/Resources/menu-template@2x.png"
printf '"com.chimein.inputmethod.Inline.voice" = "ChimeIn Inline";\n' > "$IME/Contents/Resources/en.lproj/InfoPlist.strings"
printf '"com.chimein.inputmethod.Inline.voice" = "ChimeIn 框内听写";\n' > "$IME/Contents/Resources/zh-Hans.lproj/InfoPlist.strings"

swiftc -swift-version 5 -O \
  swift/InputSource.swift \
  swift/Composition.swift \
  swift/Wire.swift \
  -o "$IME/Contents/MacOS/ChimeInInline"

# 9. Sign & verify:
# Prefer an explicit CHIMEIN_SIGN_IDENTITY, otherwise auto-select the first valid
# local Apple Development / Developer ID identity so macOS TCC permissions
# (Accessibility, Microphone) persist across rebuilds instead of resetting on
# every ad-hoc cdhash change. Falls back to ad-hoc "-" on CI / unsigned hosts.
if [[ -n "${CHIMEIN_SIGN_IDENTITY+x}" ]]; then
  SIGN_ID="$CHIMEIN_SIGN_IDENTITY"
else
  AUTO_ID="$(security find-identity -v -p codesigning 2>/dev/null \
    | awk -F'"' '/Apple Development:|Developer ID Application:/ { print $2; exit }')"
  SIGN_ID="${AUTO_ID:--}"
fi
codesign -s "$SIGN_ID" --force "$IME"
codesign -s "$SIGN_ID" --force "$DEST/Frameworks/libChimeInShell.dylib"
codesign -s "$SIGN_ID" --force "$BUNDLE"
codesign --verify --strict --deep "$BUNDLE"

echo "Built & verified: $PWD/$BUNDLE (identity: $SIGN_ID)"
