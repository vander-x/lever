#!/bin/bash
# Build de release sem caminhos pessoais embutidos nos binários.
# `strings target/release/lever-gui | grep "$HOME"` tem que sair vazio.
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."

cargo_home=${CARGO_HOME:-$HOME/.cargo}
export RUSTFLAGS="--remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$HOME=/build"

cargo build --release --bins "$@"

for bin in lever lever-gui; do
  if strings "target/release/$bin" | grep -qF "$HOME"; then
    echo "erro: $bin ainda contém $HOME" >&2
    exit 1
  fi
done

echo "ok: binários sem caminho pessoal"
