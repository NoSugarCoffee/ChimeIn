#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/macos-vad.sh

# Use simple test commands for assertions. Bash 3.2 ignores errexit for [[ ... ]].
test "$(uname -sm)" = "Darwin arm64"
release() { cargo run --quiet --locked -p chimein-release -- "$@"; }
state=$(release state)
read -r version build _ <<< "$state"
work=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/chimein-verify-XXXXXXXX")
work=$(cd "$work" && pwd -P)
mountpoint="$work/mount"
cleanup() {
  if mount | grep -F " on $mountpoint (" >/dev/null; then
    hdiutil detach "$mountpoint" || return 1
  fi
  rm -rf "$work"
}
trap cleanup EXIT
export CHIMEIN_DATA_DIR="$work/data"
mkdir "$CHIMEIN_DATA_DIR" "$mountpoint"

verify_image() {
  local image=$1 pkg="$work/Install ChimeIn.pkg" expanded="$work/pkg-expanded"
  local app res plist exe commands
  hdiutil verify "$image"
  hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$mountpoint" "$image"
  mount | grep -F " on $mountpoint (" | grep 'read-only'

  # ChimeIn is a macOS Input Method installed into /Library/Input Methods/ via .pkg;
  # never ship a legacy /Applications drag-install symlink inside the DMG.
  test ! -e "$mountpoint/Applications"
  test -f "$mountpoint/Install ChimeIn.pkg"
  test -x "$mountpoint/Uninstall ChimeIn.command"
  bash -n "$mountpoint/Uninstall ChimeIn.command"
  test -s "$mountpoint/README.txt"

  cp "$mountpoint/Install ChimeIn.pkg" "$pkg"
  cmp -s "$mountpoint/Install ChimeIn.pkg" "$pkg"
  hdiutil detach "$mountpoint"

  rm -rf "$expanded"
  pkgutil --expand-full "$pkg" "$expanded"
  python3 - "$expanded/ChimeIn-component.pkg/PackageInfo" <<'PY'
import sys
import xml.etree.ElementTree as ET

path = sys.argv[1]
root = ET.parse(path).getroot()
if root.get("install-location") != "/":
    raise SystemExit(f"Expected install-location='/', got {root.get('install-location')!r}")
if root.get("relocatable") != "false":
    raise SystemExit(f"Expected relocatable='false', got {root.get('relocatable')!r}")
if root.findall(".//relocate/*"):
    raise SystemExit(f"Unexpected relocated bundle entries under <relocate> in {path}")
bundles = root.findall("./bundle")
expected_path = "./Library/Input Methods/ChimeIn.app"
if not any(
    b.get("path") == expected_path and b.get("id") == "com.chimein.inputmethod.chimein"
    for b in bundles
):
    raise SystemExit(f"Expected bundle {expected_path} (com.chimein.inputmethod.chimein) in {path}")
PY
  test -x "$expanded/ChimeIn-component.pkg/Scripts/preinstall"
  test -x "$expanded/ChimeIn-component.pkg/Scripts/postinstall"
  bash -n "$expanded/ChimeIn-component.pkg/Scripts/preinstall"
  bash -n "$expanded/ChimeIn-component.pkg/Scripts/postinstall"

  app="$expanded/ChimeIn-component.pkg/Payload/Library/Input Methods/ChimeIn.app"
  test -d "$app"

  release bundle "$app"
  res="$app/Contents/Resources"
  verify_vad "$res/silero.gguf"
  python3 scripts/bundle-notices.py aarch64-apple-darwin "$res/Notices.txt" --check
  afinfo "$res/sample.wav"
  iconutil -c iconset "$res/ChimeIn.icns" -o "$work/icon.iconset"
  test -s "$work/icon.iconset/icon_512x512@2x.png"
  for icon in ChimeIn.icns menu-template@2x.png; do
    test -s "$res/$icon"
  done
  test -f "$app/Contents/Frameworks/librime.1.19.2.dylib"
  for rime_file in default.yaml chimein_pinyin.schema.yaml pinyin_simp.dict.yaml; do
    test -s "$res/rime/$rime_file"
  done
  test ! -e "$res/ChimeIn Inline.app"
  test ! -e "$res/InfoPlist.strings"
  test "$(cat "$app/Contents/PkgInfo")" = "APPL????"
  test "$(plutil -extract CFBundleDisplayName raw "$res/zh-Hans.lproj/InfoPlist.strings")" = "茶米输入法"
  test "$(plutil -extract CFBundleDisplayName raw "$res/en.lproj/InfoPlist.strings")" = "ChimeIn"
  for exe_name in chimein ChimeInIME; do
    otool -L "$app/Contents/MacOS/$exe_name" | grep -F '@loader_path/../Frameworks/librime.1.19.2.dylib' >/dev/null
    if otool -L "$app/Contents/MacOS/$exe_name" | grep -F '@rpath/librime' >/dev/null; then
      echo "Unexpected unresolved @rpath/librime in $exe_name" >&2
      exit 1
    fi
    if otool -L "$app/Contents/MacOS/$exe_name" | grep -F '/opt/homebrew' >/dev/null; then
      echo "Unexpected Homebrew runtime path in $exe_name" >&2
      exit 1
    fi
  done
  codesign --verify --strict --deep "$app"
  if [[ "${EXPECT_ADHOC:-0}" == "1" ]]; then
    codesign -dvv "$app" 2>&1 | grep -Fx 'Signature=adhoc'
  fi
  plist="$app/Contents/Info.plist"
  test "$(plutil -extract CFBundleIconFile raw "$plist")" = ChimeIn
  test "$(plutil -extract CFBundleIdentifier raw "$plist")" = com.chimein.inputmethod.chimein
  test "$(plutil -extract CFBundleExecutable raw "$plist")" = ChimeInIME
  test "$(plutil -extract InputMethodConnectionName raw "$plist")" = ChimeIn_Connection
  for exe_name in chimein ChimeInIME; do
    exe="$app/Contents/MacOS/$exe_name"
    test "$(lipo -archs "$exe")" = arm64
    commands=$(otool -l "$exe")
    if grep -E '^[[:space:]]*(path|name) /Users/' <<< "$commands"; then
      echo "Unexpected user-specific runtime path" >&2
      exit 1
    fi
  done
  "$app/Contents/MacOS/chimein" --version | grep -Fx "ChimeIn $version"
  "$app/Contents/MacOS/ChimeInIME" --verify-server | grep -Fx "ChimeIn IMKServer initialized; ChimeInInputController loaded"
  echo "Verified arm64 input method installer DMG $version (build $build)"
}

if [[ $# == 2 && $1 == verify ]]; then
  verify_image "$2"
  exit 0
fi
test "$#" = 0
test "${GITHUB_ACTIONS:-}" = true
test "$(git rev-parse HEAD)" = "$GITHUB_SHA"
changes=$(git status --porcelain)
test -z "$changes"
# toolchain.sh creates out/. Reject stale inputs, including any local recording.
out=apps/macos/out
if [[ ! -d $out || -L $out || -n $(ls -A "$out") ]]; then
  echo "CI packaging requires an empty out directory" >&2
  exit 1
fi
prepare_vad "$work"
# Cargo reuses the preceding locked release build in the same workspace.
CHIMEIN_SIGN_IDENTITY=- CHIMEIN_PROFILE=release ./apps/macos/package.sh
name="ChimeIn-$version-build$build-${GITHUB_SHA:0:12}-macos-arm64-test"
dest="$RUNNER_TEMP/chimein-dmg"
mkdir -p "$dest"
pkg="$dest/$name.pkg"
image="$dest/$name.dmg"
CHIMEIN_INSTALLER_SIGN_IDENTITY="" CHIMEIN_PKG_OUT="$pkg" ./apps/macos/package-pkg.sh
CHIMEIN_SIGN_IDENTITY=- CHIMEIN_DMG_PKG="$pkg" CHIMEIN_DMG_OUT="$image" \
  CHIMEIN_DMG_VOLUME_NAME="ChimeIn $version Test" ./apps/macos/package-dmg.sh
EXPECT_ADHOC=1 verify_image "$image"

cat > "$dest/BUILD.txt" <<NOTES
ChimeIn $version (build $build) for Apple Silicon, macOS 14+
Source commit (PR merge or main push): $GITHUB_SHA
PR head or main push: $SOURCE_SHA
Internal testing only. Input method bundle signed ad hoc. Unsigned PKG and DMG.
Not notarized. Gatekeeper may block launch. Use an isolated test Mac.
Includes pinned Silero VAD v6.2 F32 and a synthetic sample.
No ASR models included. Download a speech model in the app before dictation.
This test DMG wraps Install ChimeIn.pkg (installing /Library/Input Methods/ChimeIn.app), Uninstall ChimeIn.command, and README.txt.
Check with shasum -a 256 -c SHA256SUMS, then mount the test image or install the .pkg.
NOTES
(cd "$dest" && shasum -a 256 "$name.pkg" "$name.dmg" BUILD.txt > SHA256SUMS && shasum -a 256 -c SHA256SUMS)
echo "name=$name" >> "$GITHUB_OUTPUT"
