#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p out
swiftc -swift-version 5 \
  swift/Shell.swift \
  swift/Composition.swift \
  swift/Delivery.swift \
  swift/Practice.swift \
  swift/Target.swift \
  swift/Wire.swift \
  tests/NativeChecks.swift \
  -o out/NativeChecks
out/NativeChecks
