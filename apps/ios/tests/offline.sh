#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
app=build/iphonesimulator/Payload/ChimeIn.app
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
model="${MODEL:-$HOME/.cache/huggingface/hub/models--handy-computer--Qwen3-ASR-0.6B-gguf/snapshots/e4e16599b900eb0cb36e524514756bb92eb092b7/Qwen3-ASR-0.6B-Q8_0.gguf}"
mkdir -p "$tmp/models/qwen3-asr-0.6b"
ln -s "$model" "$tmp/models/qwen3-asr-0.6b/Qwen3-ASR-0.6B-Q8_0.gguf"
export CHIMEIN_IOS_MODEL_DIR="$tmp"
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
