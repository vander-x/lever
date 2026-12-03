#!/bin/bash
# Build de release sem caminhos pessoais embutidos nos binários.
# `strings target/release/lever-gui | grep "$HOME"` tem que sair vazio.
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."

cargo_home=${CARGO_HOME:-$HOME/.cargo}
export RUSTFLAGS="--remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$HOME=/build"

cargo build --release --bins "$@"

if strings target/release/lever-gui | grep -qF "$HOME"; then
  echo "erro: o binário ainda contém $HOME" >&2
  exit 1
fi

echo "ok: binários sem caminho pessoal"
