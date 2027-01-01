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
xcrun --sdk iphonesimulator swiftc -target arm64-apple-ios18.0-simulator -sdk "$(xcrun --sdk iphonesimulator --show-sdk-path)" \
    -Xlinker -sectcreate -Xlinker __TEXT -Xlinker __entitlements -Xlinker build/host.plist \
    -D FIXTURE -import-objc-header Keyboard/Policy.h Keyboard/Candidate.swift build/iphonesimulator/libpolicy.a \
    tests/Host/main.swift -o "$host/Host"
codesign -fs - "$host"
xcrun simctl install "${1:?Pass a disposable simulator UDID}" "$host"
