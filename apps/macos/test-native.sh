#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
source ./toolchain.sh
cargo test --locked --release --lib
cargo test --locked --release --bin chimein mac::
cargo test --locked --release --test native
cargo build --locked --release --bin ChimeInInline
