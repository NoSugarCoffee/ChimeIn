#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"

APP="out/ChimeIn.app"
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
cp pkg-scripts/postinstall "$SCRIPTS/postinstall"
chmod 755 "$SCRIPTS/postinstall"

COMPONENT="$STAGE/ChimeIn-component.pkg"
pkgbuild \
  --root "$ROOT" \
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

OUT="out/ChimeIn-${VERSION}-${BUILD}.pkg"
rm -f "$OUT"
if [[ -n "$INSTALLER_SIGN_ID" ]]; then
  productbuild --sign "$INSTALLER_SIGN_ID" --package "$COMPONENT" "$OUT"
  pkgutil --check-signature "$OUT"
  echo "Built signed pkg: $PWD/$OUT (identity: $INSTALLER_SIGN_ID)"
else
  productbuild --package "$COMPONENT" "$OUT"
  echo "Built unsigned pkg (signed app payload): $PWD/$OUT"
fi
