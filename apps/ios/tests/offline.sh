#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
app=build/iphonesimulator/Payload/ChimeIn.app
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
ln -s "$PWD/$app/Qwen3-ASR-0.6B-Q8_0.gguf" "$tmp/"
for sample in Chinese Mixed; do
    ffmpeg -v error -i "$app/$sample.aiff" -ac 1 -ar 16000 -f f32le "$tmp/$sample.pcm"
done
runner=$(cargo test --offline --locked --release --lib --no-run --message-format=json | python3 -c '
import json,sys
for line in sys.stdin:
    event = json.loads(line)
    if event.get("executable"):
        print(event["executable"])
')
cp "$runner" "$tmp/test"
cd "$tmp"
sandbox-exec -p '(version 1) (allow default) (deny network*)' ./test --include-ignored
