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
  COMMIT="local sources"
  if [[ -e "$HANDY/.git" ]]; then
    COMMIT="$(git -C "$HANDY" rev-parse HEAD)"
  fi
else
  TMP_DIR="$(mktemp -d)"
  git clone --depth 1 https://github.com/cjpais/Handy.git "$TMP_DIR/Handy"
  git -C "$TMP_DIR/Handy" fetch --depth 1 origin "$SRC"
  git -C "$TMP_DIR/Handy" checkout --detach FETCH_HEAD
  HANDY="$TMP_DIR/Handy"
  COMMIT="$(git -C "$HANDY" rev-parse HEAD)"
fi

DEST="$ROOT/apps/macos/src"
imports=(
  memory.rs engine_supervisor/{mod,protocol,worker}.rs
  audio_toolkit/{constants,cpu_engine}.rs
  audio_toolkit/vad/{mod,earshot,smoothed}.rs
  audio_toolkit/audio/{utils,visualizer}.rs
)
adaptations=(
  engine_supervisor/supervisor.rs audio_toolkit/vad/silero.rs
  audio_toolkit/audio/{sink.rs,sink/tests.rs}
)
header() {
  printf '// %s from cjpais/Handy: src-tauri/src/%s\n' "$1" "$2"
  printf '// Copyright (c) 2025 CJ Pais\n// SPDX-License-Identifier: MIT\n\n'
}

if ! cmp "$HANDY/LICENSE" <(awk '/^```text$/ {copy=1; next} /^```$/ && copy {exit} copy' "$ROOT/THIRD_PARTY_NOTICES.md"); then
  echo "Handy license differs; review THIRD_PARTY_NOTICES.md before syncing." >&2
  exit 1
fi
for file in "${imports[@]}" "${adaptations[@]}"; do
  test -s "$HANDY/src-tauri/src/$file"
done
# Changes to these modules need a manual port, including the sink's tests.
for file in "${adaptations[@]}"; do
  cmp <(header Adapted "$file") <(head -n 4 "$DEST/$file") || {
    echo "Missing attribution in $file; restore it before syncing." >&2
    exit 1
  }
  echo "Review manually: $file"
done
for file in "${imports[@]}"; do
  { header Imported "$file"; cat "$HANDY/src-tauri/src/$file"; } > "$DEST/$file"
done

echo "Synced Handy core modules from commit: $COMMIT"
echo "Remember to update docs/upstream/HANDY_LEDGER.md and run: cargo test --workspace"
