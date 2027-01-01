#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ $# != 2 || $(uname -sm) != "Darwin arm64" ]]; then
  echo "Usage on Apple Silicon: $0 vVERSION FULL_COMMIT_SHA" >&2
  exit 1
fi
tag=$1
sha=$2
release() { cargo run --quiet --locked -p chimein-release -- "$@"; }
check_source() {
  local changes
  changes=$(git status --porcelain)
  if [[ -n "$changes" || $(git rev-parse HEAD) != "$sha" ]]; then
    echo "Expected a clean checkout at $sha" >&2
    exit 1
  fi
  if [[ -d apps/macos/vendor/nsh ]]; then
    changes=$(git -C apps/macos/vendor/nsh status --porcelain)
    [[ -z "$changes" ]] || { echo "Dirty NSH checkout" >&2; exit 1; }
  fi
}

check_source
notes=$(release notes "$tag" "$sha")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export CHIMEIN_SIGN_IDENTITY=- CHIMEIN_PROFILE=release CHIMEIN_DATA_DIR="$work/data"
export MACOSX_DEPLOYMENT_TARGET=14.0 CMAKE_POLICY_VERSION_MINIMUM=3.5
export TRANSCRIBE_CMAKE_ARGS="-DTRANSCRIBE_USE_SYSTEM_BLAS=OFF"
mkdir -p "$CHIMEIN_DATA_DIR" apps/macos/out
cargo test --workspace --locked

vad=apps/macos/out/silero.gguf
digest=0d871a800c420fdd5d1b17a3aea4296d1c39608f0ff4a9295eb76457eb1c88e6
if [[ ! -e "$vad" ]]; then
  curl --fail --silent --show-error --retry 2 --output "$work/silero.gguf" \
    https://raw.githubusercontent.com/cjpais/Handy/cbde284ecdd9c157a9fea81ee7459b4967f9d840/src-tauri/resources/models/silero-vad-v6.2-F32.gguf
  echo "$digest  $work/silero.gguf" | shasum -a 256 -c -
  cp "$work/silero.gguf" "$vad"
fi
echo "$digest  $vad" | shasum -a 256 -c -
./apps/macos/package.sh
(cd apps/macos && DYLD_LIBRARY_PATH="$PWD/out" cargo test --locked --release -- --test-threads=1)

archive="ChimeIn-$tag-macos-arm64-adhoc.zip"
ditto -c -k --keepParent apps/macos/out/ChimeIn.app "$work/$archive"
ditto -x -k "$work/$archive" "$work/unpacked"
app="$work/unpacked/ChimeIn.app"
helper="$app/Contents/Resources/ChimeIn Inline.app"
release bundle "$app"
echo "$digest  $app/Contents/Resources/silero.gguf" | shasum -a 256 -c -
for item in "$helper" "$app"/Contents/Frameworks/*.dylib "$app"; do
  [[ -e "$item" ]] || continue
  codesign --verify --strict --deep "$item"
  codesign -dv --verbose=4 "$item" 2>&1 | grep -Fx 'Signature=adhoc'
done
for bundle in "$app" "$helper"; do
  executable=$(plutil -extract CFBundleExecutable raw "$bundle/Contents/Info.plist")
  binary="$bundle/Contents/MacOS/$executable"
  lipo "$binary" -verify_arch arm64
  commands=$(otool -l "$binary")
  if grep -E '^[[:space:]]*path /Users/' <<< "$commands"; then
    echo "Unexpected user-specific runtime search path" >&2
    exit 1
  fi
done
check_source
printf '%s\n' "$notes" > "$work/ReleaseNotes.md"
(cd "$work" && shasum -a 256 "$archive" ReleaseNotes.md > SHA256SUMS && shasum -a 256 -c SHA256SUMS)
mkdir -p dist
out=$(mktemp -d "dist/$tag-$sha.XXXXXX")
mv "$work/$archive" "$work/ReleaseNotes.md" "$work/SHA256SUMS" "$out"
echo "Ad-hoc rehearsal only: $out"
