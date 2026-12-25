#!/bin/sh
# Downloads the voice models (Qwen3-TTS 1.7B, Apache-2.0, about 4.5 GB) once, and checks every file.
# Usage: fetch-models.sh <folder>
set -eu
dir=${1:?give the folder to keep the models in}
base=https://huggingface.co/Serveurperso/Qwen3-TTS-GGUF/resolve/b7ee2e8c7459c3bea99da23e3d178125a7d1713c
mkdir -p "$dir"
cd "$dir"
while read -r sum name; do
  if [ -f "$name" ]; then
    continue
  fi
  echo "Downloading $name"
  curl -fL --retry 5 --retry-delay 3 -C - --no-progress-meter -o "$name.part" "$base/$name"
  if ! echo "$sum  $name.part" | sha256sum -c --quiet -; then
    rm -f "$name.part"
    echo "$name doesn't match its checksum; it was removed. Run this again." >&2
    exit 1
  fi
  mv "$name.part" "$name"
done <<'MODELS'
575610ab1ddcca4dca6bd9a64bcd859d93bbad8764f9cab24e1dbc0c51f62276 qwen-talker-1.7b-voicedesign-Q8_0.gguf
4b9a33a236908dd9435a42f7a396e38038329d053b704342a6413c08544c4fda qwen-talker-1.7b-base-Q8_0.gguf
1883beeed99348fc35e23dd225e9082f93f6f8c109330a33d935baa8acdbfd94 qwen-tokenizer-12hz-Q8_0.gguf
MODELS
echo "The voice models are in $dir"
