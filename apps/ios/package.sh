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
group="${CHIMEIN_APP_GROUP:-group.com.chimein.ios}"
out="$PWD/build/$sdk"
app="$out/Payload/ChimeIn.app"
mkdir -p "$out/Payload" vendor
if [[ "$sdk" == iphoneos ]]; then
    check_profile() {
        security cms -D -i "$1" | python3 sign.py "$UDID" "$IDENTITY" "$2" "$3" > "$out/$4.entitlements"
    }
    check_profile "$PROFILE" Info.plist "$group" ChimeIn.app
    check_profile "${KEYBOARD_PROFILE:-$PROFILE}" Keyboard/Info.plist "$group" Keyboard.appex
    check_profile "${CONTROL_PROFILE:-$PROFILE}" Control/Info.plist "" Control.appex
    python3 - "$out" <<'PYTEAM'
import pathlib, plistlib, sys
teams = {plistlib.loads((pathlib.Path(sys.argv[1]) / (name + ".entitlements")).read_bytes())["com.apple.developer.team-identifier"]
         for name in ["ChimeIn.app", "Keyboard.appex", "Control.appex"]}
if len(teams) != 1:
    sys.exit("All profiles must belong to the same team")
PYTEAM
fi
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
keyboard="$app/PlugIns/Keyboard.appex"
control="$app/PlugIns/Control.appex"
mkdir -p "$keyboard" "$control"
cp Control/Info.plist "$control"
cp Keyboard/Info.plist "$keyboard"
for key in CFBundleShortVersionString CFBundleVersion; do
    for extension in "$keyboard" "$control"; do
        plutil -insert "$key" -string "$(plutil -extract "$key" raw Info.plist)" "$extension/Info.plist"
    done
done
cp Info.plist "$app"
cp -R zh-Hans.lproj "$app"
cp ../../assets/brand/chimein-icon-512.png "$app/Icon.png"
for scale in 2 3; do
    sips -Z "$((scale*60))" "$app/Icon.png" --out "$app/AppIcon60x60@${scale}x.png" >/dev/null
done
prepare_bundle() {
    local bundle="$1" ent="$out/$(basename "$1").entitlements"
    if [[ "$sdk" == iphoneos ]]; then
        local profile="$PROFILE"
        if [[ "$bundle" == "$keyboard" ]]; then profile="${KEYBOARD_PROFILE:-$PROFILE}"; fi
        if [[ "$bundle" == "$control" ]]; then profile="${CONTROL_PROFILE:-$PROFILE}"; fi
        cp "$profile" "$bundle/embedded.mobileprovision"
    else
        python3 - "$bundle" "$ent" "$group" <<'PYSIM'
import pathlib, plistlib, sys
info = plistlib.loads((pathlib.Path(sys.argv[1]) / "Info.plist").read_bytes())
entitlements = {"application-identifier": "SIMCHIMEIN." + info["CFBundleIdentifier"]}
if info["CFBundleExecutable"] != "Control":
    entitlements["com.apple.security.application-groups"] = [sys.argv[3]]
pathlib.Path(sys.argv[2]).write_bytes(plistlib.dumps(entitlements))
PYSIM
    fi
    if [[ "$bundle" != "$control" ]]; then
        plutil -insert CandidateGroup -string "$group" "$bundle/Info.plist"
    fi
    linker=(-Xlinker -dead_strip)
    if [[ "$sdk" == iphonesimulator ]]; then
        linker+=(-Xlinker -sectcreate -Xlinker __TEXT -Xlinker __entitlements -Xlinker "$ent")
    fi
}

sign_bundle() {
    local bundle="$1" ent="$out/$(basename "$1").entitlements"
    if [[ "$sdk" == iphoneos ]]; then
        codesign --force --sign "$IDENTITY" --entitlements "$ent" --timestamp=none "$bundle"
    else
        codesign --force --sign - "$bundle"
    fi
    codesign --verify --strict --verbose "$bundle"
}
rustc --edition 2021 -O --crate-type staticlib --target "$target" Keyboard/policy.rs -o "$out/libpolicy.a"
prepare_bundle "$keyboard"
xcrun --sdk "$sdk" swiftc -O "${linker[@]}" -target "arm64-apple-ios${IPHONEOS_DEPLOYMENT_TARGET}$suffix" \
    -sdk "$(xcrun --sdk "$sdk" --show-sdk-path)" -application-extension -D KEYBOARD -module-name Keyboard \
    -import-objc-header Keyboard/Policy.h Keyboard/*.swift "$out/libpolicy.a" \
    -Xlinker -e -Xlinker _NSExtensionMain -o "$keyboard/Keyboard"

echo '["AppIntent","AudioRecordingIntent","LiveActivityIntent","SystemIntent","AppIntents.AppIntent"]' > "$out/protocols.json"
triple="arm64-apple-ios${IPHONEOS_DEPLOYMENT_TARGET}$suffix"
intent_flags=(-whole-module-optimization -Xfrontend -const-gather-protocols-file -Xfrontend "$out/protocols.json")
metadata() {
    local module="$1" bundle="$2"
    echo "$PWD/Control/Intents.swift" > "$out/$module.sources"
    echo "$out/$module.swiftconstvalues" > "$out/$module.consts"
    xcrun appintentsmetadataprocessor --toolchain-dir "$(xcode-select -p)/Toolchains/XcodeDefault.xctoolchain" \
        --output "$bundle" --module-name "$module" --sdk-root "$(xcrun --sdk "$sdk" --show-sdk-path)" \
        --xcode-version "$(xcodebuild -version | awk '/Build version/{print $3}')" --platform-family iOS \
        --deployment-target "$IPHONEOS_DEPLOYMENT_TARGET" --target-triple "$triple" \
        --source-file-list "$out/$module.sources" --swift-const-vals-list "$out/$module.consts" --force
    grep -q 'StartDictation' "$bundle/Metadata.appintents/extract.actionsdata"
    grep -q 'FinishDictation' "$bundle/Metadata.appintents/extract.actionsdata"
}
prepare_bundle "$control"
xcrun --sdk "$sdk" swiftc -O "${linker[@]}" -target "$triple" -sdk "$(xcrun --sdk "$sdk" --show-sdk-path)" \
    -module-name Control -parse-as-library -application-extension -D WIDGET "${intent_flags[@]}" \
    -emit-const-values-path "$out/Control.swiftconstvalues" Control/*.swift -o "$control/Control"
metadata Control "$control"
sign_bundle "$control"
prepare_bundle "$app"
xcrun --sdk "$sdk" swiftc -O "${linker[@]}" -target "arm64-apple-ios${IPHONEOS_DEPLOYMENT_TARGET}$suffix" \
    -sdk "$(xcrun --sdk "$sdk" --show-sdk-path)" -module-name ChimeIn "${intent_flags[@]}" \
    -emit-const-values-path "$out/ChimeIn.swiftconstvalues" Control/Intents.swift \
    -import-objc-header Bridge.h Capture.swift Keyboard/Candidate.swift main.swift "$out/libpolicy.a" \
    "target/$target/release/libchimein_ios.a" -lc++ -liconv -framework Accelerate \
    -framework Network -framework CoreTelephony -framework ImageIO -framework CoreText \
    -framework IOSurface -framework QuartzCore -framework CoreGraphics \
    -o "$app/ChimeIn"
metadata ChimeIn "$app"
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
sign_bundle "$keyboard"
sign_bundle "$app"
if [[ "$sdk" == iphoneos ]]; then
    (cd "$out" && ditto -c -k --keepParent Payload ChimeIn.ipa)
fi
echo "$app"
