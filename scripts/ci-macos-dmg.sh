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
  local image=$1 app="$work/ChimeIn.app" res bundle plist exe commands
  hdiutil verify "$image"
  hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$mountpoint" "$image"
  mount | grep -F " on $mountpoint (" | grep 'read-only'
  test "$(readlink "$mountpoint/Applications")" = /Applications || {
    echo "Missing or incorrect Applications link" >&2
    exit 1
  }
  codesign --verify --strict --deep "$mountpoint/ChimeIn.app"
  ditto "$mountpoint/ChimeIn.app" "$app"
  diff -qr "$mountpoint/ChimeIn.app" "$app"
  hdiutil detach "$mountpoint"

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
  codesign -dvv "$app" 2>&1 | grep -Fx 'Signature=adhoc'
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
  echo "Verified arm64 input method $version (build $build)"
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
mkdir "$work/stage"
mv "$out/ChimeIn.app" "$work/stage/"
ln -s /Applications "$work/stage/Applications"
name="ChimeIn-$version-build$build-${GITHUB_SHA:0:12}-macos-arm64-test"
dest="$RUNNER_TEMP/chimein-dmg"
mkdir "$dest"
image="$dest/$name.dmg"
# Build a read-only filesystem directly. Creating a writable disk first
# requires permissions unavailable to the headless macOS runner.
hdiutil makehybrid -hfs -hfs-volume-name "ChimeIn $version Test" -o "$work/raw.dmg" "$work/stage"
python3 scripts/ci-hfs.py "$work/raw.dmg" "$work/stage"
hdiutil convert "$work/raw.dmg" -format UDZO -o "$image"
verify_image "$image"

cat > "$dest/BUILD.txt" <<NOTES
ChimeIn $version (build $build) for Apple Silicon, macOS 14+
Source commit (PR merge or main push): $GITHUB_SHA
PR head or main push: $SOURCE_SHA
Internal testing only. Input method bundle signed ad hoc. Unsigned DMG.
Not notarized. Gatekeeper may block launch. Use an isolated test Mac.
Includes pinned Silero VAD v6.2 F32 and a synthetic sample.
No ASR models included. Download a speech model in the app before dictation.
This test DMG contains only ChimeIn.app (not a .pkg). To build a .pkg installer for /Library/Input Methods/ChimeIn.app, run apps/macos/package-pkg.sh separately; for isolated testing from this DMG, copy ChimeIn.app to ~/Library/Input Methods/ChimeIn.app.
Check with shasum -a 256 -c SHA256SUMS, then mount the test image.
NOTES
(cd "$dest" && shasum -a 256 "$name.dmg" BUILD.txt > SHA256SUMS && shasum -a 256 -c SHA256SUMS)
echo "name=$name" >> "$GITHUB_OUTPUT"
