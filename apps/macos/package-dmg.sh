#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"

APP="${CHIMEIN_DMG_APP:-out/ChimeIn.app}"
if [[ -n "${CHIMEIN_DMG_PKG:-}" ]]; then
  PKG="$CHIMEIN_DMG_PKG"
else
  if [[ ! -d "$APP" ]]; then
    echo "Missing $APP and CHIMEIN_DMG_PKG is unset. Run ./package.sh and ./package-pkg.sh first." >&2
    exit 1
  fi
  VERSION="$(plutil -extract CFBundleShortVersionString raw "$APP/Contents/Info.plist")"
  BUILD="$(plutil -extract CFBundleVersion raw "$APP/Contents/Info.plist")"
  PKG="out/ChimeIn-${VERSION}-${BUILD}.pkg"
fi

if [[ ! -f "$PKG" ]]; then
  echo "Missing installer package: $PKG" >&2
  exit 1
fi

if [[ -z "${VERSION:-}" ]]; then
  if [[ -n "${CHIMEIN_DMG_VERSION:-}" ]]; then
    VERSION="$CHIMEIN_DMG_VERSION"
  elif [[ -f "$APP/Contents/Info.plist" ]]; then
    VERSION="$(plutil -extract CFBundleShortVersionString raw "$APP/Contents/Info.plist")"
  else
    VERSION="$(basename "$PKG" .pkg | sed -E 's/^ChimeIn-v?([0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?).*/\1/')"
  fi
fi

if [[ -n "${CHIMEIN_DMG_OUT:-}" ]]; then
  OUT="$CHIMEIN_DMG_OUT"
elif [[ -n "${BUILD:-}" ]]; then
  OUT="out/ChimeIn-${VERSION}-${BUILD}.dmg"
else
  OUT="${PKG%.pkg}.dmg"
fi
case "$OUT" in
  /*) OUT_DISPLAY="$OUT" ;;
  *) OUT_DISPLAY="$PWD/$OUT" ;;
esac

VOL_NAME="${CHIMEIN_DMG_VOLUME_NAME:-ChimeIn ${VERSION}}"

STAGE="$(mktemp -d "${TMPDIR:-/tmp}/chimein-dmg.XXXXXX")"
STAGE="$(cd "$STAGE" && pwd -P)"
MOUNT="$STAGE/mount"
cleanup() {
  if mount | grep -F " on $MOUNT (" >/dev/null 2>&1; then
    hdiutil detach "$MOUNT" >/dev/null 2>&1 || true
  fi
  rm -rf "$STAGE"
}
trap cleanup EXIT

ROOT="$STAGE/root"
mkdir -p "$ROOT" "$MOUNT"

# Preserve the signed/stapled .pkg payload byte-for-byte.
cp "$PKG" "$ROOT/Install ChimeIn.pkg"
chmod 644 "$ROOT/Install ChimeIn.pkg"

cat > "$ROOT/Uninstall ChimeIn.command" <<'UNINSTALL_EOF'
#!/usr/bin/env bash
set -euo pipefail

YES=0
PURGE_DATA=0
for arg in "$@"; do
  case "$arg" in
    --yes|-y) YES=1 ;;
    --purge-data) PURGE_DATA=1 ;;
    --help|-h)
      cat <<'HELP'
Usage: Uninstall ChimeIn.command [--yes] [--purge-data]

Removes /Library/Input Methods/ChimeIn.app, any duplicate per-user or legacy
/Applications ChimeIn.app copy, and the com.chimein.macos.pkg installer receipt.
Preserves ~/Library/Application Support/com.chimein.macos and macOS Keychain
(com.chimein.macos.byok) unless --purge-data is passed (Keychain is never deleted).
HELP
      exit 0
      ;;
    *)
      echo "Unknown option: $arg" >&2
      exit 1
      ;;
  esac
done

is_chimein_bundle() {
  local candidate="$1"
  [[ -d "$candidate" && ! -L "$candidate" ]] || return 1
  local plist="$candidate/Contents/Info.plist"
  [[ -f "$plist" ]] || return 1
  local bid
  bid="$(/usr/bin/plutil -extract CFBundleIdentifier raw "$plist" 2>/dev/null || true)"
  [[ "$bid" == "com.chimein.macos" || "$bid" == "com.chimein.inputmethod.chimein" ]]
}

echo "ChimeIn Uninstaller / 茶米输入法卸载程序"
echo ""
echo "This will remove /Library/Input Methods/ChimeIn.app and its installer receipt."
echo "Your settings, dictionary, downloaded models, and Keychain API keys will be preserved."
echo "此操作将移除 /Library/Input Methods/ChimeIn.app 及安装记录；设置、词典、已下载模型与钥匙串密钥默认保留。"
echo ""

if [[ "$YES" -ne 1 ]]; then
  read -r -p "Continue? [y/N] " reply
  case "$reply" in
    [yY]|[yY][eE][sS]) ;;
    *)
      echo "Cancelled."
      exit 0
      ;;
  esac
fi

uid="$(id -u)"
pkill -u "$uid" -f "^/Library/Input Methods/ChimeIn\\.app/Contents/MacOS/" >/dev/null 2>&1 || true
pkill -u "$uid" -f "^${HOME}/Library/Input Methods/ChimeIn\\.app/Contents/MacOS/" >/dev/null 2>&1 || true
pkill -u "$uid" -f "^/Applications/ChimeIn\\.app/Contents/MacOS/" >/dev/null 2>&1 || true
pkill -u "$uid" -f "ChimeIn Inline\\.app/Contents/MacOS/ChimeInInline" >/dev/null 2>&1 || true

if [[ -d "/Library/Input Methods/ChimeIn.app" ]] || pkgutil --pkg-info com.chimein.macos.pkg >/dev/null 2>&1; then
  sudo rm -rf "/Library/Input Methods/ChimeIn.app" "/Library/Input Methods/ChimeIn Inline.app"
  sudo pkgutil --forget com.chimein.macos.pkg >/dev/null 2>&1 || true
fi

if is_chimein_bundle "${HOME}/Library/Input Methods/ChimeIn.app"; then
  rm -rf "${HOME}/Library/Input Methods/ChimeIn.app"
fi
rm -rf "${HOME}/Library/Input Methods/ChimeIn Inline.app"

if is_chimein_bundle "/Applications/ChimeIn.app"; then
  sudo rm -rf "/Applications/ChimeIn.app"
fi

killall imklaunchagent >/dev/null 2>&1 || true

if [[ "$PURGE_DATA" -ne 1 && "$YES" -ne 1 ]]; then
  echo ""
  read -r -p "Also remove local models, dictionary, and preferences (~/Library/Application Support/com.chimein.macos)? [y/N] " purge_reply
  case "$purge_reply" in
    [yY]|[yY][eE][sS]) PURGE_DATA=1 ;;
  esac
fi

if [[ "$PURGE_DATA" -eq 1 ]]; then
  rm -rf \
    "${HOME}/Library/Application Support/com.chimein.macos" \
    "${HOME}/Library/Caches/com.chimein.inputmethod.chimein" \
    "${HOME}/Library/Preferences/com.chimein.inputmethod.chimein.plist"
  echo "Removed local ChimeIn data and caches."
fi

echo ""
echo "ChimeIn has been uninstalled."
echo "Note: Any BYOK API keys stored in macOS Keychain (service: com.chimein.macos.byok) were left untouched."
echo "You may also remove ChimeIn from System Settings -> Keyboard -> Input Sources if it is still listed."
UNINSTALL_EOF
chmod 755 "$ROOT/Uninstall ChimeIn.command"

cat > "$ROOT/README.txt" <<README_EOF
ChimeIn ${VERSION} for macOS (Apple Silicon, macOS 14+)
茶米输入法 ${VERSION}（Apple 芯片，macOS 14 及以上）

Install / 安装
1. Double-click "Install ChimeIn.pkg" to install ChimeIn to /Library/Input Methods/ChimeIn.app.
   双击 "Install ChimeIn.pkg"，将茶米输入法安装到 /Library/Input Methods/ChimeIn.app。
2. Open System Settings -> Keyboard -> Text Input -> Input Sources -> Edit... -> +
   and add "ChimeIn" (or "茶米输入法").
   打开「系统设置 → 键盘 → 文字输入 → 输入法 → 编辑… → +」，添加「茶米输入法」（英文界面为 ChimeIn）。
3. Audio stays on your Mac. Download a local speech model in Models to dictate offline.
   音频始终留在你的 Mac 上，在「模型」页面下载本地语音模型即可离线听写。

Uninstall / 卸载
Double-click "Uninstall ChimeIn.command" (preserves your settings, dictionary,
downloaded models, and macOS Keychain API keys by default).
双击 "Uninstall ChimeIn.command" 即可卸载（默认保留设置、词典、已下载模型与钥匙串 API 密钥）。

More info / 更多信息: https://trychimein.com
README_EOF
chmod 644 "$ROOT/README.txt"

mkdir -p "$(dirname "$OUT")"
rm -f "$OUT"

# Build a clean read-only HFS+ image and strip DiscRecording's default (-1,-1) FinderInfo
# before compressing to UDZO. Works reliably on headless CI runners.
hdiutil makehybrid -hfs -hfs-volume-name "$VOL_NAME" -o "$STAGE/raw.dmg" "$ROOT" >/dev/null
python3 ../../scripts/ci-hfs.py "$STAGE/raw.dmg" "$ROOT"
hdiutil convert "$STAGE/raw.dmg" -format UDZO -imagekey zlib-level=9 -o "$OUT" >/dev/null

if [[ -n "${CHIMEIN_SIGN_IDENTITY+x}" ]]; then
  SIGN_ID="$CHIMEIN_SIGN_IDENTITY"
else
  SIGN_ID="$(security find-identity -v -p codesigning 2>/dev/null \
    | awk -F'"' '/Developer ID Application:/ { print $2; exit }')"
fi

if [[ -n "$SIGN_ID" && "$SIGN_ID" != "-" ]]; then
  codesign --force --timestamp --sign "$SIGN_ID" "$OUT"
  codesign --verify --verbose=2 "$OUT"
  BUILT_MSG="Built signed dmg: $OUT_DISPLAY (identity: $SIGN_ID)"
else
  BUILT_MSG="Built unsigned dmg: $OUT_DISPLAY"
fi

# Verify disk image integrity and staged contents without installing.
hdiutil verify "$OUT" >/dev/null
hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$MOUNT" "$OUT" >/dev/null
test ! -e "$MOUNT/Applications"
cmp -s "$PKG" "$MOUNT/Install ChimeIn.pkg"
test -x "$MOUNT/Uninstall ChimeIn.command"
bash -n "$MOUNT/Uninstall ChimeIn.command"
test -s "$MOUNT/README.txt"
hdiutil detach "$MOUNT" >/dev/null

echo "$BUILT_MSG"
