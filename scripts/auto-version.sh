#!/usr/bin/env bash
set -euo pipefail
trap 'echo "ERROR automatic version preparation failed" >&2; exit 1' ERR
cd "$(dirname "$0")/.."

if [[ $# != 0 || -n ${GITHUB_ACTIONS:-} || $(git branch --show-current) != main ||
      $(git rev-parse --is-shallow-repository) != false || -n $(git status --porcelain) ]]; then
  echo "ERROR run locally on a clean, full main checkout with no arguments" >&2
  exit 1
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
git clone -q --no-hardlinks --branch main . "$work/source"
cd "$work/source"
npm ci --registry=https://registry.npmjs.org --prefix tools/release/semantic --ignore-scripts --legacy-peer-deps --no-audit --no-fund >&2
trap - ERR
node tools/release/semantic/auto.mjs
