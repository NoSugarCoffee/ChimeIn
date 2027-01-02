#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
source ./toolchain.sh
RIME_LIB_DIR="${CHIMEIN_RIME_LIB_DIR:-${CHIMEIN_RIME_DIR:+${CHIMEIN_RIME_DIR}/lib}}"
if [[ -z "$RIME_LIB_DIR" ]]; then
  ../../scripts/prepare-librime.sh
  RIME_LIB_DIR="$PWD/../../vendor/librime/lib"
fi
DYLD_LIBRARY_PATH="$RIME_LIB_DIR${DYLD_LIBRARY_PATH:+:$DYLD_LIBRARY_PATH}" \
  cargo test --locked --release --lib
DYLD_LIBRARY_PATH="$RIME_LIB_DIR${DYLD_LIBRARY_PATH:+:$DYLD_LIBRARY_PATH}" \
  cargo test --locked --release --bin chimein mac::
DYLD_LIBRARY_PATH="$RIME_LIB_DIR${DYLD_LIBRARY_PATH:+:$DYLD_LIBRARY_PATH}" \
  cargo test --locked --release --test native
DYLD_LIBRARY_PATH="$RIME_LIB_DIR${DYLD_LIBRARY_PATH:+:$DYLD_LIBRARY_PATH}" \
  cargo test --locked --release --bin ChimeInIME
cargo build --locked --release --bin ChimeInIME

# Verify package-pkg.sh disables bundle relocation (no <relocate> in PackageInfo)
# and packages ChimeIn.app under /Library/Input Methods with an executable postinstall.
PKG_TEST_DIR="$(mktemp -d "${TMPDIR:-/tmp}/chimein-pkg-test.XXXXXX")"
trap 'rm -rf "$PKG_TEST_DIR"' EXIT
STUB_APP="$PKG_TEST_DIR/ChimeIn.app"
mkdir -p "$STUB_APP/Contents/MacOS"
cp Info.plist "$STUB_APP/Contents/Info.plist"
cp target/release/ChimeInIME "$STUB_APP/Contents/MacOS/ChimeInIME"
codesign --force --deep --sign - "$STUB_APP"
CHIMEIN_PKG_APP="$STUB_APP" \
  CHIMEIN_PKG_OUT="$PKG_TEST_DIR/ChimeIn-test.pkg" \
  CHIMEIN_INSTALLER_SIGN_IDENTITY="" \
  ./package-pkg.sh
pkgutil --expand-full "$PKG_TEST_DIR/ChimeIn-test.pkg" "$PKG_TEST_DIR/expanded"
test -d "$PKG_TEST_DIR/expanded/ChimeIn-component.pkg/Payload/Library/Input Methods/ChimeIn.app"
test -x "$PKG_TEST_DIR/expanded/ChimeIn-component.pkg/Scripts/postinstall"
python3 - "$PKG_TEST_DIR/expanded/ChimeIn-component.pkg/PackageInfo" <<'PY'
import sys
import xml.etree.ElementTree as ET

path = sys.argv[1]
root = ET.parse(path).getroot()
assert root.get("install-location") == "/", f"bad install-location: {root.get('install-location')!r}"
assert root.get("relocatable") == "false", f"expected relocatable='false': {root.get('relocatable')!r}"
assert not root.findall(".//relocate/*"), f"PackageInfo must not list any bundles under <relocate>: {path}"
assert any(
    b.get("path") == "./Library/Input Methods/ChimeIn.app"
    and b.get("id") == "com.chimein.inputmethod.chimein"
    for b in root.findall("./bundle")
), f"missing expected ChimeIn.app bundle entry in {path}"
PY
