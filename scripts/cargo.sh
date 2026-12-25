#!/bin/zsh
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
if [ -d "$ROOT/../.rustup" ]; then
  export RUSTUP_HOME="$ROOT/../.rustup"
fi
if [ -d "$ROOT/../.cargo-home" ]; then
  export CARGO_HOME="$ROOT/../.cargo-home"
fi
exec cargo "$@"
