#!/usr/bin/env bash
# Run once on Linux. All release targets use little-endian data, but Chromium
# keeps distinct resource sets for Android, iOS and the other platforms.
set -euo pipefail
out=${1:?expected an output directory}
export PATH="$PATH:/usr/sbin"
icupkg=(icupkg --auto_toc_prefix --ignore-deps)

for platform in common android ios; do
    data="third_party/icu/$platform/icudtl.dat"
    filtered="$out/$platform/icudtl.dat"
    mkdir -p "$out/$platform"

    # Chromium already ships a subset with missing resource dependencies.
    # Check that only converter tables disappear from its resource inventory.
    expected=$("${icupkg[@]}" -l "$data" | grep -v '\.cnv$')
    "${icupkg[@]}" -r '*.cnv' "$data" "$filtered"
    "${icupkg[@]}" -l "$filtered" | diff -u <(printf '%s\n' "$expected") -
done
