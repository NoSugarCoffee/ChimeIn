#!/usr/bin/env bash
export MACOSX_DEPLOYMENT_TARGET=14.0
export CMAKE_POLICY_VERSION_MINIMUM=3.5
export TRANSCRIBE_CMAKE_ARGS="-DTRANSCRIBE_USE_SYSTEM_BLAS=OFF"

if [[ -z "${RUSTUP_HOME:-}" && -x "$HOME/codespace/handy-prototype/run-cbde284e/cargo/bin/cargo" ]]; then
  export RUSTUP_HOME="$HOME/codespace/handy-prototype/run-cbde284e/rustup"
  export CARGO_HOME="$HOME/codespace/handy-prototype/run-cbde284e/cargo"
  export PATH="$CARGO_HOME/bin:$PATH"
fi
if ! command -v cmake >/dev/null 2>&1 && [[ -x "$HOME/codespace/handy-prototype/run-cbde284e/tools/bin/cmake" ]]; then
  export PATH="$HOME/codespace/handy-prototype/run-cbde284e/tools/bin:$PATH"
fi

mkdir -p out vendor

PINNED_NSH="7b4d3a743925613d6b709ed111032741c7f49383"
if [[ ! -d vendor/nsh/.git ]]; then
  git clone --depth 1 --branch v0.12.0 https://github.com/longbridge/nsh.git vendor/nsh
fi
ACTUAL_NSH="$(git -C vendor/nsh rev-parse HEAD)"
if [[ "$ACTUAL_NSH" != "$PINNED_NSH" ]]; then
  echo "Expected vendor/nsh at $PINNED_NSH, found $ACTUAL_NSH" >&2
  exit 1
fi
