#!/usr/bin/env bash
set -euo pipefail

# Syncs MIT-licensed low-level audio and worker-isolation modules from cjpais/Handy
# into apps/macos/src/ without pulling Handy's Tauri/React frontend.
#
# Usage:
#   bash scripts/sync-handy-upstream.sh /path/to/local/Handy
#   bash scripts/sync-handy-upstream.sh <git-commit-or-tag>

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SRC="${1:-}"

if [[ -z "$SRC" ]]; then
  echo "Usage: $0 <local-handy-checkout-path | git-ref>" >&2
  exit 1
fi

TMP_DIR=""
cleanup() {
  if [[ -n "$TMP_DIR" && -d "$TMP_DIR" ]]; then
    rm -rf "$TMP_DIR"
  fi
}
trap cleanup EXIT

if [[ -d "$SRC/src-tauri/src/engine_supervisor" ]]; then
  HANDY="$SRC"
  COMMIT="$(git -C "$HANDY" rev-parse HEAD 2>/dev/null || echo "unknown")"
else
  TMP_DIR="$(mktemp -d)"
  git clone --depth 1 https://github.com/cjpais/Handy.git "$TMP_DIR/Handy"
  git -C "$TMP_DIR/Handy" fetch --depth 1 origin "$SRC" || true
  git -C "$TMP_DIR/Handy" checkout "$SRC"
  HANDY="$TMP_DIR/Handy"
  COMMIT="$(git -C "$HANDY" rev-parse HEAD)"
fi

DEST="$ROOT/apps/macos/src"
mkdir -p "$DEST/engine_supervisor" "$DEST/audio_toolkit/audio" "$DEST/audio_toolkit/vad"

cp "$HANDY/src-tauri/src/memory.rs" "$DEST/memory.rs"
cp "$HANDY/src-tauri/src/engine_supervisor/"*.rs "$DEST/engine_supervisor/"
cp "$HANDY/src-tauri/src/audio_toolkit/constants.rs" "$DEST/audio_toolkit/"
cp "$HANDY/src-tauri/src/audio_toolkit/cpu_engine.rs" "$DEST/audio_toolkit/"
cp "$HANDY/src-tauri/src/audio_toolkit/vad/"*.rs "$DEST/audio_toolkit/vad/"
cp "$HANDY/src-tauri/src/audio_toolkit/audio/sink.rs" "$DEST/audio_toolkit/audio/"
cp "$HANDY/src-tauri/src/audio_toolkit/audio/visualizer.rs" "$DEST/audio_toolkit/audio/"
cp "$HANDY/src-tauri/src/audio_toolkit/audio/utils.rs" "$DEST/audio_toolkit/audio/"
rm -rf "$DEST/audio_toolkit/audio/sink"
cp -R "$HANDY/src-tauri/src/audio_toolkit/audio/sink" "$DEST/audio_toolkit/audio/"

echo "Synced Handy core modules from commit: $COMMIT"
echo "Remember to update docs/upstream/HANDY_LEDGER.md and run: cargo test --workspace"
