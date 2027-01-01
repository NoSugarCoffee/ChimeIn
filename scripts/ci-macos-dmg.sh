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
  local image=$1 app="$work/ChimeIn.app" res helper bundle plist exe commands
  hdiutil verify "$image"
  local source
  if hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$mountpoint" "$image" 2>"$work/attach.log"; then
    mount | grep -F " on $mountpoint (" | grep 'read-only'
    source=$mountpoint
  elif [[ ${2:-} == build && ${RUNNER_ENVIRONMENT:-} == self-hosted ]] &&
       grep -Eq 'Operation not permitted|Permission denied' "$work/attach.log"; then
    # Only for a permission denial on the dedicated runner. Compare the entire
    # uncompressed image with the validated HFS+ tree. Download verification
    # always requires a real read-only mount.
    echo "::warning::Runner denied mounting. Verify the downloaded DMG on a Mac."
    hdiutil convert "$image" -format UDTO -o "$work/roundtrip.cdr"
    cmp "$work/raw.dmg" "$work/roundtrip.cdr"
    source="$work/stage"
  else
    cat "$work/attach.log" >&2
    exit 1
  fi
  test "$(readlink "$source/Applications")" = /Applications || {
    echo "Missing or incorrect Applications link" >&2
    exit 1
  }
  codesign --verify --strict --deep "$source/ChimeIn.app"
  ditto "$source/ChimeIn.app" "$app"
  diff -qr "$source/ChimeIn.app" "$app"
  if [[ $source == "$mountpoint" ]]; then
    hdiutil detach "$mountpoint"
  fi

  release bundle "$app"
  res="$app/Contents/Resources"
  helper="$res/ChimeIn Inline.app"
  verify_vad "$res/silero.gguf"
  python3 scripts/bundle-notices.py aarch64-apple-darwin "$res/Notices.txt" --check
  afinfo "$res/sample.wav"
  iconutil -c iconset "$res/ChimeIn.icns" -o "$work/icon.iconset"
  test -s "$work/icon.iconset/icon_512x512@2x.png"
  for icon in ChimeIn.icns menu-template@2x.png; do
    test -s "$res/$icon"
    cmp "$res/$icon" "$helper/Contents/Resources/$icon"
  done
  for bundle in "$helper" "$app"; do
    codesign --verify --strict --deep "$bundle"
    codesign -dvv "$bundle" 2>&1 | grep -Fx 'Signature=adhoc'
    plist="$bundle/Contents/Info.plist"
    test "$(plutil -extract CFBundleIconFile raw "$plist")" = ChimeIn
    exe="$bundle/Contents/MacOS/$(plutil -extract CFBundleExecutable raw "$plist")"
    test "$(lipo -archs "$exe")" = arm64
    commands=$(otool -l "$exe")
    if grep -E '^[[:space:]]*(path|name) /Users/' <<< "$commands"; then
      echo "Unexpected user-specific runtime path" >&2
      exit 1
    fi
  done
  "$app/Contents/MacOS/chimein" --version | grep -Fx "ChimeIn $version"
  echo "Verified arm64 app and helper $version (build $build)"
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
verify_image "$image" build

cat > "$dest/BUILD.txt" <<NOTES
ChimeIn $version (build $build) for Apple Silicon, macOS 14+
Source commit (PR merge or main push): $GITHUB_SHA
PR head or main push: $SOURCE_SHA
Internal testing only. App and Inline helper signed ad hoc. Unsigned DMG.
Not notarized. Gatekeeper may block launch. Use an isolated test Mac.
Includes pinned Silero VAD v6.2 F32 and a synthetic sample.
No ASR models included. Download a speech model in the app before dictation.
Check with shasum -a 256 -c SHA256SUMS, then mount and drag ChimeIn to Applications.
NOTES
(cd "$dest" && shasum -a 256 "$name.dmg" BUILD.txt > SHA256SUMS && shasum -a 256 -c SHA256SUMS)
echo "name=$name" >> "$GITHUB_OUTPUT"
