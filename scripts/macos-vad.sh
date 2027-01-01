# Shared by macOS CI and manual release rehearsal, from the repository root.
verify_vad() {
  local digest=0d871a800c420fdd5d1b17a3aea4296d1c39608f0ff4a9295eb76457eb1c88e6
  echo "$digest  $1" | shasum -a 256 -c -
}

prepare_vad() {
  local work=$1 vad=apps/macos/out/silero.gguf
  if [[ ! -e "$vad" ]]; then
    curl --fail --silent --show-error --retry 2 --output "$work/silero.gguf" \
      https://raw.githubusercontent.com/cjpais/Handy/cbde284ecdd9c157a9fea81ee7459b4967f9d840/src-tauri/resources/models/silero-vad-v6.2-F32.gguf
    verify_vad "$work/silero.gguf"
    cp "$work/silero.gguf" "$vad"
  fi
  verify_vad "$vad"
}
