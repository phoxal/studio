#!/bin/sh
set -eu

if [ "$#" -gt 1 ]; then
  printf 'Usage: %s [repositories-directory]\n' "$0" >&2
  exit 2
fi
unset CDPATH
studio=$(cd -- "$(dirname -- "$0")/.." && pwd)
repositories=$(cd -- "${1:-$studio/..}" && pwd)
cd "$studio"
. .github/library-release.env
examples_commit=2dde4a04abcd8d9a872d6ffb2121ee98ea92e685

scratch=$(mktemp -d "${TMPDIR:-/tmp}/phoxal-verify.XXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
export PHOXAL_TEST_DATA_DIR="$scratch/inputs"
export PHOXAL_STATE_DIR="$scratch/state"
export PHOXAL_LIBRARY_CACHE="$scratch/library"
export PHOXAL_BUILD_CACHE="$scratch/build"
export CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-0}"

# Use committed test inputs even when a sibling checkout has work in progress.
snapshot() {
  if ! git -C "$repositories/$1" archive --format=tar "$2" > "$scratch/input.tar"; then
    printf 'Need commit %s in the local repository %s/%s.\n' "$2" "$repositories" "$1" >&2
    exit 1
  fi
  mkdir -p "$PHOXAL_TEST_DATA_DIR/$1"
  tar -xf "$scratch/input.tar" -C "$PHOXAL_TEST_DATA_DIR/$1"
}
snapshot library "$LIBRARY_COMMIT"
snapshot examples "$examples_commit"

cargo fmt --all -- --check
/usr/bin/swiftc -swift-version 6 -parse-as-library -warnings-as-errors -O \
  -target arm64-apple-macos15.0 -framework Virtualization \
  crates/runtime/platform/linux-vm/Launcher.swift -o "$scratch/phoxal-vz-host"
/usr/bin/swiftc -swift-version 6 -parse-as-library -warnings-as-errors -O \
  -target arm64-apple-macos15.0 -framework Virtualization \
  -D PHOXAL_LAUNCHER_TESTS crates/runtime/platform/linux-vm/Launcher.swift \
  crates/runtime/platform/linux-vm/NetworkTests.swift -o "$scratch/network-tests"
"$scratch/network-tests"
rustc --edition 2024 --test -D warnings crates/runtime/platform/linux-vm/build_guest.rs \
  -o "$scratch/build-guest-tests"
"$scratch/build-guest-tests"

cargo run --locked -- library fetch --repository "$repositories/library" \
  --tag "$LIBRARY_TAG" --commit "$LIBRARY_COMMIT"
cargo test --locked --workspace --no-fail-fast -- --test-threads=1
sdk=$(cargo run --locked --quiet -- sdk-source)
host=$(rustc -vV | sed -n 's/^host: //p')
cargo fetch --locked --manifest-path "$sdk/Cargo.toml" --target "$host"
cargo test --locked --test boundaries -- --ignored
cargo clippy --locked --workspace --all-targets -- -D warnings
RUSTDOCFLAGS="${RUSTDOCFLAGS:-} -D warnings" cargo doc --locked --workspace --no-deps
