#!/bin/zsh
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export SCREENER_DATA_DIR="${SCREENER_DATA_DIR:-$ROOT/dev-data}"
exec "$ROOT/scripts/cargo.sh" run -p structured-topic-screener
