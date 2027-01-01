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
  cargo test --locked --release --bin ChimeInInline
cargo build --locked --release --bin ChimeInInline
