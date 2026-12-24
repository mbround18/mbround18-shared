#!/bin/sh
# Downloads the painter (FLUX.2 [klein] 4B, Apache-2.0, about 9 GB) once, and checks every file.
# Usage: fetch-models.sh <folder>
set -eu
dir=${1:?give the folder to keep the models in}
mkdir -p "$dir"
cd "$dir"
while read -r sum name source; do
  if [ -f "$name" ]; then
    continue
  fi
  echo "Downloading $name"
  curl -fL --retry 5 --retry-delay 3 -C - --no-progress-meter -o "$name.part" "https://huggingface.co/$source"
  if ! echo "$sum  $name.part" | sha256sum -c --quiet -; then
    rm -f "$name.part"
    echo "$name doesn't match its checksum; it was removed. Run this again." >&2
    exit 1
  fi
  mv "$name.part" "$name"
done <<'MODELS'
0bba6951258ec8f92d51114a8fa13e66828297bfff58a738f52729b3ef66fa28 flux-2-klein-4b-Q8_0.gguf leejet/FLUX.2-klein-4B-GGUF/resolve/3b1f5a9dc3abb32238b053aeb3d823c30afdacbd/flux-2-klein-4b-Q8_0.gguf
eed555233267a33c7e8ee31682762cc7751b3f6d224039086e0e846f05fffa5d Qwen3-4B-Q8_0.gguf unsloth/Qwen3-4B-GGUF/resolve/22c9fc8a8c7700b76a1789366280a6a5a1ad1120/Qwen3-4B-Q8_0.gguf
ca70d2202afe6415bdbcb8793ba8cd99fd159cfe6192381504d6c4d3036e0f04 flux2-klein-vae.safetensors black-forest-labs/FLUX.2-klein-4B/resolve/e7b7dc27f91deacad38e78976d1f2b499d76a294/vae/diffusion_pytorch_model.safetensors
MODELS
echo "The painter is in $dir"
