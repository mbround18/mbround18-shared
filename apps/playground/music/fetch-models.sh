#!/bin/sh
# Downloads the music model (ACE-Step 1.5, MIT, about 8 GB) once, and checks every file.
# Usage: fetch-models.sh <folder>
set -eu
dir=${1:?give the folder to keep the models in}
base=https://huggingface.co/Serveurperso/ACE-Step-1.5-GGUF/resolve/666ac70204440867d8c01ba4b119cc79c95b370a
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
0599862ac5d15cd308e1d2e368373aea6c02e25ebd1737ad4a4562a0901b0ef8 vae-BF16.gguf
972f23255e46adfe744a0eb9a0039f3c63988f65753b0968d776e8b27168c321 Qwen3-Embedding-0.6B-Q8_0.gguf
288f708a61cfc241013a98a62f98ba331f83fe34d0d3559acdd9b0f6a2f7cd6b acestep-v15-turbo-Q8_0.gguf
972f91147a167f0c041f1b158d67985a82c0f6a852e68cdf70e46030cf08b1bc acestep-5Hz-lm-4B-Q8_0.gguf
MODELS
echo "The music model is in $dir"
