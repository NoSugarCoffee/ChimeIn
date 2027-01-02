#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"

APP="${CHIMEIN_PKG_APP:-out/ChimeIn.app}"
if [[ ! -d "$APP" ]]; then
  echo "Missing $APP. Run ./package.sh first." >&2
  exit 1
fi

codesign --verify --strict --deep "$APP"

VERSION="$(plutil -extract CFBundleShortVersionString raw "$APP/Contents/Info.plist")"
BUILD="$(plutil -extract CFBundleVersion raw "$APP/Contents/Info.plist")"
STAGE="$(mktemp -d "${TMPDIR:-/tmp}/chimein-pkg.XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT

ROOT="$STAGE/root"
SCRIPTS="$STAGE/scripts"
mkdir -p "$ROOT/Library/Input Methods" "$SCRIPTS"
ditto "$APP" "$ROOT/Library/Input Methods/ChimeIn.app"
cp pkg-scripts/preinstall "$SCRIPTS/preinstall"
cp pkg-scripts/postinstall "$SCRIPTS/postinstall"
chmod 755 "$SCRIPTS/preinstall" "$SCRIPTS/postinstall"

# Disable PackageKit bundle relocation so macOS always installs into
# /Library/Input Methods/ChimeIn.app rather than relocating onto a local
# build or another copy sharing CFBundleIdentifier on disk.
COMPONENT_PLIST="$STAGE/components.plist"
pkgbuild --analyze --root "$ROOT" "$COMPONENT_PLIST"
python3 - "$COMPONENT_PLIST" <<'PY'
import plistlib
import sys

path = sys.argv[1]
with open(path, "rb") as f:
    components = plistlib.load(f)

if not isinstance(components, list) or not components:
    raise SystemExit(f"Expected non-empty bundle component list in {path}")


def configure_components(entries):
    for entry in entries:
        if not isinstance(entry, dict):
            continue
        entry["BundleIsRelocatable"] = False
        # Keep atomic upgrade replacement so stale files are removed cleanly.
        entry["BundleOverwriteAction"] = "upgrade"
        children = entry.get("ChildBundles")
        if isinstance(children, list):
            configure_components(children)


configure_components(components)
with open(path, "wb") as f:
    plistlib.dump(components, f)
PY

COMPONENT="$STAGE/ChimeIn-component.pkg"
pkgbuild \
  --root "$ROOT" \
  --component-plist "$COMPONENT_PLIST" \
  --identifier com.chimein.macos.pkg \
  --version "$VERSION" \
  --install-location / \
  --scripts "$SCRIPTS" \
  "$COMPONENT"

if [[ -n "${CHIMEIN_INSTALLER_SIGN_IDENTITY+x}" ]]; then
  INSTALLER_SIGN_ID="$CHIMEIN_INSTALLER_SIGN_IDENTITY"
else
  # Direct /Library/Input Methods installers must use Developer ID Installer.
  # Alternate signing identities require an explicit CHIMEIN_INSTALLER_SIGN_IDENTITY override.
  INSTALLER_SIGN_ID="$(security find-identity -v 2>/dev/null \
    | awk -F'"' '/Developer ID Installer:/ { print $2; exit }')"
fi

OUT="${CHIMEIN_PKG_OUT:-out/ChimeIn-${VERSION}-${BUILD}.pkg}"
case "$OUT" in
  /*) OUT_DISPLAY="$OUT" ;;
  *) OUT_DISPLAY="$PWD/$OUT" ;;
esac
mkdir -p "$(dirname "$OUT")"
rm -f "$OUT"
if [[ -n "$INSTALLER_SIGN_ID" ]]; then
  productbuild --sign "$INSTALLER_SIGN_ID" --package "$COMPONENT" "$OUT"
  pkgutil --check-signature "$OUT"
  BUILT_MSG="Built signed pkg: $OUT_DISPLAY (identity: $INSTALLER_SIGN_ID)"
else
  productbuild --package "$COMPONENT" "$OUT"
  BUILT_MSG="Built unsigned pkg (signed app payload): $OUT_DISPLAY"
fi

# Verify the produced installer disables bundle relocation and targets /Library/Input Methods.
VERIFY_DIR="$STAGE/verify"
pkgutil --expand "$OUT" "$VERIFY_DIR"
python3 - "$VERIFY_DIR/ChimeIn-component.pkg/PackageInfo" <<'PY'
import sys
import xml.etree.ElementTree as ET

path = sys.argv[1]
root = ET.parse(path).getroot()
if root.get("install-location") != "/":
    raise SystemExit(f"Expected install-location='/', got {root.get('install-location')!r}")
if root.get("relocatable") != "false":
    raise SystemExit(f"Expected relocatable='false', got {root.get('relocatable')!r}")
if root.findall(".//relocate/*"):
    raise SystemExit(f"Unexpected relocated bundle entries under <relocate> in {path}")
bundles = root.findall("./bundle")
expected_path = "./Library/Input Methods/ChimeIn.app"
if not any(
    b.get("path") == expected_path and b.get("id") == "com.chimein.inputmethod.chimein"
    for b in bundles
):
    raise SystemExit(f"Expected bundle {expected_path} (com.chimein.inputmethod.chimein) in {path}")
PY
test -x "$VERIFY_DIR/ChimeIn-component.pkg/Scripts/preinstall"
test -x "$VERIFY_DIR/ChimeIn-component.pkg/Scripts/postinstall"

echo "$BUILT_MSG"
