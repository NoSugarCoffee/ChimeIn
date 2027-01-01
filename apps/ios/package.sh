#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"

case "${1:-}" in
  simulator) sdk=iphonesimulator; target=aarch64-apple-ios-sim; suffix=-simulator ;;
  device) sdk=iphoneos; target=aarch64-apple-ios; suffix=
    : "${PROFILE:?Set PROFILE to an existing development profile}"
    : "${IDENTITY:?Set IDENTITY to an existing Apple Development certificate fingerprint}"
    : "${UDID:?Set UDID to the target iPhone UDID}"
    ;;
  *) echo "Usage: $0 simulator|device" >&2; exit 2 ;;
esac
out="$PWD/build/$sdk"
app="$out/Payload/ChimeIn.app"
mkdir -p "$out/Payload" vendor
if [[ ! -d vendor/nsh/.git ]]; then
    git clone --depth 1 --branch v0.12.0 https://github.com/longbridge/nsh.git vendor/nsh
fi
[[ $(git -C vendor/nsh rev-parse HEAD) == 7b4d3a743925613d6b709ed111032741c7f49383 ]] || {
    echo "Unexpected NSH checkout" >&2; exit 1
}
export IPHONEOS_DEPLOYMENT_TARGET=18.0 CMAKE_POLICY_VERSION_MINIMUM=3.5
export TRANSCRIBE_CMAKE_ARGS="-DGGML_NATIVE=OFF -DCMAKE_OSX_DEPLOYMENT_TARGET=18.0"
cargo build --release --locked --target "$target"
rm -rf "$app"
mkdir -p "$app"
cp Info.plist "$app"
cp -R zh-Hans.lproj "$app"
cp ../../assets/brand/chimein-icon-512.png "$app/Icon.png"
for scale in 2 3; do
    sips -Z "$((scale*60))" "$app/Icon.png" --out "$app/AppIcon60x60@${scale}x.png" >/dev/null
done
xcrun --sdk "$sdk" swiftc -O -target "arm64-apple-ios${IPHONEOS_DEPLOYMENT_TARGET}$suffix" \
    -sdk "$(xcrun --sdk "$sdk" --show-sdk-path)" -import-objc-header Bridge.h Capture.swift main.swift \
    "target/$target/release/libchimein_ios.a" -lc++ -liconv -framework Accelerate \
    -framework Network -framework CoreTelephony -framework ImageIO -framework CoreText \
    -framework IOSurface -framework QuartzCore -framework CoreGraphics \
    -Xlinker -dead_strip -o "$app/ChimeIn"
model=Qwen3-ASR-0.6B-Q8_0.gguf
cache="$HOME/.cache/huggingface/hub/models--handy-computer--Qwen3-ASR-0.6B-gguf"
source_model="${MODEL:-$cache/snapshots/e4e16599b900eb0cb36e524514756bb92eb092b7/$model}"
cp -cL "$source_model" "$app/$model" || cp -L "$source_model" "$app/$model"
echo "f081b2d5e23bd669d92cc331d722a8a0681943b8e6f34b48996fd5c319b5acd8  $app/$model" | shasum -a 256 -c -
if [[ "${SAMPLES:-0}" == 1 ]]; then
    say -v Tingting -o "$out/Chinese.aiff" '今天下午三点，我们一起去公园散步。'
    say -v Tingting -o "$out/Mixed.aiff" '请 Lisa 确认一下 API 的版本。'
    afconvert -f AIFF -d BEI16@48000 -c 2 "$out/Chinese.aiff" "$app/Chinese.aiff"
    afconvert -f AIFF -d BEI16@44100 -c 1 "$out/Mixed.aiff" "$app/Mixed.aiff"
fi
sys=$(cargo metadata --offline --locked --format-version 1 --filter-platform "$target" | python3 -c '
import json, os, sys
print(os.path.dirname(next(p["manifest_path"] for p in json.load(sys.stdin)["packages"] if p["name"]=="transcribe-cpp-sys")))')
cat "$sys/LICENSE" "$sys/THIRD-PARTY-LICENSES.md" vendor/nsh/LICENSE-APACHE > "$app/Notices.txt"
if [[ "$sdk" == iphoneos ]]; then
    cp "$PROFILE" "$app/embedded.mobileprovision"
    security cms -D -i "$PROFILE" | python3 sign.py "$UDID" "$IDENTITY" > "$out/entitlements.plist"
    codesign --force --sign "$IDENTITY" --entitlements "$out/entitlements.plist" --timestamp=none "$app"
    (cd "$out" && ditto -c -k --keepParent Payload ChimeIn.ipa)
else
    codesign --force --sign - "$app"
fi
codesign --verify --strict --verbose "$app"
echo "$app"
