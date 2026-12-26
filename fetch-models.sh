#!/bin/bash
# Gets the models of models.txt into models/ (82 MB), from PaddlePaddle on
# Hugging Face, and those of models-cut.txt into models/cut/ (74 MB), at fixed revisions and checked.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p models/cut
get() { # FILE URL SHA256
    if ! echo "$3  $1" | sha256sum --check --status 2>/dev/null; then
        curl -fsSL --retry 5 --retry-all-errors -o "$1.part" "$2"
        echo "$3  $1.part" | sha256sum --check --status || { echo "$1: not what was expected" >&2; exit 1; }
        mv "$1.part" "$1"
    fi
}
while read -r name repo revision onnx yml; do
    from="https://huggingface.co/PaddlePaddle/$repo/resolve/$revision"
    get "models/$name.onnx" "$from/inference.onnx" "$onnx"
    get "models/$name.yml" "$from/inference.yml" "$yml"
done < models.txt
while read -r repo revision file sum; do
    get "models/cut/$file" "https://huggingface.co/$repo/resolve/$revision/onnx/$file" "$sum"
done < models-cut.txt
