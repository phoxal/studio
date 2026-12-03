#!/bin/sh
set -eu

studio=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
test_filter=scenario_ui::qualification::offscreen::scenario_
case "${1:-}" in
  '') ;;
  pass|fail|current_result) test_filter="$test_filter$1" ;;
  *) printf '%s\n' "Usage: $0 [pass|fail|current_result]" >&2; exit 2 ;;
esac
if [ "$#" -gt 1 ]; then
  printf '%s\n' "Usage: $0 [pass|fail|current_result]" >&2
  exit 2
fi

scratch=$(mktemp -d /tmp/phoxal-offscreen.XXXXXX)
trap 'rm -rf -- "$scratch"' EXIT
export TMPDIR="$scratch"
export PHOXAL_STATE_DIR="${PHOXAL_STATE_DIR:-$scratch/state}"
export PHOXAL_BUILD_CACHE="${PHOXAL_BUILD_CACHE:-$scratch/cache}"
cargo test --locked --manifest-path "$studio/Cargo.toml" --bin phoxal-studio \
  "$test_filter" -- --ignored --test-threads=1
