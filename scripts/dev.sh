#!/usr/bin/env bash
# Build Corvid, then run it.
#   scripts/dev.sh            build + run
#   scripts/dev.sh build      build only
#   scripts/dev.sh run [args] run the last build (extra args go to Chromium)
set -euo pipefail
cd "$(dirname "$0")/.."

# The Chromium build needs ninja. Prefer the system one (apt install ninja-build),
# fall back to the copy in .tools/.
if ! command -v ninja >/dev/null && [ -x .tools/venv/bin/ninja ]; then
  export PATH="$PWD/.tools/venv/bin:$PATH"
fi

cmd="${1:-all}"
[ $# -gt 0 ] && shift

case "$cmd" in
  build) cargo build ;;
  run) exec ./target/debug/corvid "$@" ;;
  all) cargo build && exec ./target/debug/corvid "$@" ;;
  *) echo "usage: $0 [build|run|all] [chromium args]" >&2; exit 2 ;;
esac
