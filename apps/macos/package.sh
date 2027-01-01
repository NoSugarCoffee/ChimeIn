#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"
ROOT="$(cd ../.. && pwd)"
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

ICON_SRC="$ROOT/assets/brand/chimein-icon-1024.png"
rm -rf out/ChimeIn.iconset
mkdir -p out/ChimeIn.iconset
for resolution in 16 32 128 256 512; do
  sips -z "$resolution" "$resolution" "$ICON_SRC" --out "out/ChimeIn.iconset/icon_${resolution}x${resolution}.png" >/dev/null
  double=$((resolution * 2))
  sips -z "$double" "$double" "$ICON_SRC" --out "out/ChimeIn.iconset/icon_${resolution}x${resolution}@2x.png" >/dev/null
done
iconutil -c icns out/ChimeIn.iconset -o out/ChimeIn.icns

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

IME="$DEST/Resources/ChimeIn Inline.app"
mkdir -p "$IME/Contents/"{MacOS,Resources,Resources/en.lproj,Resources/zh-Hans.lproj}
cp InlineInfo.plist "$IME/Contents/Info.plist"
cp out/ChimeIn.icns "$IME/Contents/Resources/ChimeIn.icns"
cp out/menu-template@2x.png "$IME/Contents/Resources/menu-template@2x.png"
printf '"com.chimein.inputmethod.Inline.voice" = "ChimeIn Inline";\n' > "$IME/Contents/Resources/en.lproj/InfoPlist.strings"
printf '"com.chimein.inputmethod.Inline.voice" = "ChimeIn 框内听写";\n' > "$IME/Contents/Resources/zh-Hans.lproj/InfoPlist.strings"

cp "$(dirname "$BIN_PATH")/ChimeInInline" "$IME/Contents/MacOS/ChimeInInline"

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
codesign -s "$SIGN_ID" --force "$BUNDLE"
codesign --verify --strict --deep "$BUNDLE"

echo "Built & verified: $PWD/$BUNDLE (identity: $SIGN_ID)"
