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
./scripts/prepare-librime.sh
cargo test --workspace --locked

source scripts/macos-vad.sh
prepare_vad "$work"
./apps/macos/package.sh
(cd apps/macos && cargo test --locked --release -- --test-threads=1)

archive="ChimeIn-$tag-macos-arm64-adhoc.zip"
pkg="ChimeIn-$tag-macos-arm64-adhoc.pkg"
dmg="ChimeIn-$tag-macos-arm64-adhoc.dmg"
ditto -c -k --keepParent apps/macos/out/ChimeIn.app "$work/$archive"
ditto -x -k "$work/$archive" "$work/unpacked"
app="$work/unpacked/ChimeIn.app"
release bundle "$app"
verify_vad "$app/Contents/Resources/silero.gguf"
cmp apps/macos/out/ChimeIn.app/Contents/Resources/Notices.txt "$app/Contents/Resources/Notices.txt"
python3 scripts/bundle-notices.py aarch64-apple-darwin "$app/Contents/Resources/Notices.txt" --check
test ! -e "$app/Contents/Resources/ChimeIn Inline.app"
for item in "$app"/Contents/Frameworks/*.dylib "$app"; do
  [[ -e "$item" ]] || continue
  codesign --verify --strict --deep "$item"
  codesign -dv --verbose=4 "$item" 2>&1 | grep -Fx 'Signature=adhoc'
done
for binary in "$app/Contents/MacOS/chimein" "$app/Contents/MacOS/ChimeInIME"; do
  lipo "$binary" -verify_arch arm64
  commands=$(otool -l "$binary")
  if grep -E '^[[:space:]]*path /Users/' <<< "$commands"; then
    echo "Unexpected user-specific runtime search path" >&2
    exit 1
  fi
done
"$app/Contents/MacOS/ChimeInIME" --verify-server | grep -Fx "ChimeIn IMKServer initialized; ChimeInInputController loaded"

CHIMEIN_PKG_APP="$app" CHIMEIN_INSTALLER_SIGN_IDENTITY="" CHIMEIN_PKG_OUT="$work/$pkg" \
  ./apps/macos/package-pkg.sh
CHIMEIN_SIGN_IDENTITY=- CHIMEIN_DMG_PKG="$work/$pkg" CHIMEIN_DMG_OUT="$work/$dmg" \
  CHIMEIN_DMG_VOLUME_NAME="ChimeIn $tag" ./apps/macos/package-dmg.sh
./scripts/ci-macos-dmg.sh verify "$work/$dmg"

check_source
printf '%s\n' "$notes" > "$work/ReleaseNotes.md"
(cd "$work" && shasum -a 256 "$archive" "$pkg" "$dmg" ReleaseNotes.md > SHA256SUMS && shasum -a 256 -c SHA256SUMS)
mkdir -p dist
out=$(mktemp -d "dist/$tag-$sha.XXXXXX")
mv "$work/$archive" "$work/$pkg" "$work/$dmg" "$work/ReleaseNotes.md" "$work/SHA256SUMS" "$out"
echo "Ad-hoc rehearsal only: $out"
