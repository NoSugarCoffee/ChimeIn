#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
host=build/Host.app
mkdir -p "$host"
python3 - "$host" <<'PY'
import plistlib,sys
info=dict(CFBundleIdentifier='com.chimein.fixture', CFBundleName='Fixture',
          CFBundleExecutable='Host', CFBundleVersion='1', CFBundlePackageType='APPL',
          CandidateGroup="group.com.chimein.fixture", UILaunchScreen={}, UIDeviceFamily=[1], MinimumOSVersion='18.0')
with open(sys.argv[1]+'/Info.plist','wb') as file:
    plistlib.dump(info,file)
with open("build/host.plist", "wb") as file:
    plistlib.dump({"application-identifier": "SIMCHIMEIN.com.chimein.fixture",
                   "com.apple.security.application-groups": [info["CandidateGroup"]]}, file)
PY
target=aarch64-apple-ios-sim
cargo build --release --locked --target "$target" --no-default-features --features fixture
xcrun --sdk iphonesimulator clang -target arm64-apple-ios18.0-simulator \
    -Wl,-sectcreate,__TEXT,__entitlements,build/host.plist -Wl,-dead_strip -Wl,-e,_fixture_main \
    "target/$target/release/libchimein_ios.a" -framework UIKit -framework Foundation \
    -framework CoreFoundation -framework CoreGraphics -liconv -o "$host/Host"
codesign -fs - "$host"
xcrun simctl install "${1:?Pass a disposable simulator UDID}" "$host"
