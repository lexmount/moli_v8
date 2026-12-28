#!/usr/bin/env bash
# Prepare a dedicated checkout for building a target archive. The default
# Cargo checkout only uses the release bindings and headers in gen/.
set -euo pipefail

cd "$(dirname "$0")/.."
case "$1" in
  desktop)
    tools/clone_submodules.sh
    ;;
  android|ios|ohos|linux-armv7)
    # Opt into the modules skipped by Cargo, excluding the tools/win mirror.
    git submodule update --init --checkout --recursive --depth 1 --jobs 8 -- . ':(exclude)tools/win'
    ;;
  *) echo "Unknown Moli V8 build target: $1" >&2; exit 2 ;;
esac

if [[ "$(git -C v8 rev-parse HEAD)" != "$(git rev-parse HEAD:v8)" ]]; then
  echo "The V8 source checkout does not match the pinned submodule" >&2
  exit 1
fi

# Repeated builds may have already applied the patches. Reject any other drift.
apply_patch_if_needed() {
  local tree="$1" patch="$PWD/patches/$2.patch"
  if ! git -C "$tree" apply --reverse --check "$patch" 2>/dev/null; then
    git -C "$tree" apply "$patch"
  fi
}

apply_patch_if_needed v8 sampler-start-calibration
if [[ "$1" == ohos ]]; then
  apply_patch_if_needed third_party/partition_alloc ohos-pa-musl
fi
if [[ "$1" == ios ]]; then
  apply_patch_if_needed build xcode27-host-linker
  apply_patch_if_needed third_party/partition_alloc ios-explicit-pa-zone
  apply_patch_if_needed v8 ios-cage-reservation
fi
if [[ "$1" == ios || "$1" == ohos ]]; then
  apply_patch_if_needed v8 arm64-drumbrake-flags
  apply_patch_if_needed v8 drumbrake-managed-handles
fi
