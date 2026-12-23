#!/usr/bin/env bash
# Run in a clean checkout after installing the host dependencies.
set -euo pipefail
cd "$(dirname "$0")/../.."
target=${1:?expected a release target}
variant=$(awk -v target="$target" '$1 == target {print $3}' tools/moli/targets.txt)
case "$variant" in
    ptrcomp) suffix=_ptrcomp; compressed=true ;;
    default) suffix=""; compressed=false ;;
    *) echo "Unsupported release target $target" >&2; exit 2 ;;
esac
cargo_target=$target
if [[ $target == aarch64-unknown-linux-ohos ]]; then
    cargo_target=aarch64-unknown-linux-musl
fi
rustup target add "$cargo_target"
v8_version=$(awk -F '"' '/^version = / { print $2; exit }' Cargo.toml)
work="$PWD/target/moli-$target"
mkdir -p "$work" dist
export CARGO_TARGET_DIR=target V8_FROM_SOURCE=1
use_python() {
    mkdir -p "$work/bin"
    ln -sfn "$1" "$work/bin/python"
    ln -sfn "$1" "$work/bin/python3"
    export PATH="$work/bin:$PATH" PYTHON="$work/bin/python3"
}

case "$target" in
    *-apple-ios*)
        tools/prepare_moli_v8.sh ios
        source tools/moli/ios.sh
        ;;
    *-android)
        tools/prepare_moli_v8.sh android
        use_python "$(command -v python3)"
        source tools/moli/android.sh
        ;;
    *-ohos)
        tools/prepare_moli_v8.sh ohos
        use_python "$(command -v python3)"
        source tools/moli/ohos.sh
        ;;
    armv7-*)
        tools/prepare_moli_v8.sh linux-armv7
        use_python "$(command -v python3)"
        python3 build/linux/sysroot_scripts/install-sysroot.py --arch=amd64
        export RUSTY_V8_GLIBC_PREFIX=/usr/arm-linux-gnueabihf GN_ARGS=use_glib=false
        ;;
    *)
        tools/prepare_moli_v8.sh desktop
        if [[ $target == *-windows-msvc ]]; then
            # Keep the host CRT allocator. The standalone shim overrides UCRT symbols.
            export GN_ARGS="v8_enable_partition_alloc=false"
            # The tools/win mirror can advertise commits before their objects exist.
            mkdir -p tools/win
            curl -fsSL --retry 5 --retry-all-errors -o "$work/tools-win.tar.gz" \
                "https://chromium.googlesource.com/chromium/src/tools/win/+archive/$(git rev-parse HEAD:tools/win).tar.gz"
            tar -xzf "$work/tools-win.tar.gz" -C tools/win
        fi
        ;;
esac

# A release must carry the same third-party notices that mobile consumers ship.
cmp LICENSE moli-licenses/rusty_v8
for file in v8/LICENSE*; do cmp "$file" "moli-licenses/${file##*/}"; done
for lib in libc++ libc++abi; do cmp "third_party/$lib/src/LICENSE.TXT" "moli-licenses/$lib"; done

# Moli handles web encodings with encoding_rs. Keep V8's Intl data, including
# names and locale fallback, but omit the legacy conversion tables.
if [[ $target == x86_64-unknown-linux-gnu ]]; then
    data=third_party/icu/common/icudtl.dat
    # Chromium already ships a subset with missing resource dependencies.
    # Check the exact remaining inventory instead of requiring a full CLDR tree.
    icupkg=(/usr/sbin/icupkg --auto_toc_prefix --ignore-deps)
    "${icupkg[@]}" -l "$data" > "$work/icu-original.txt"
    "${icupkg[@]}" -r '*.cnv' "$data" "$work/icudtl.dat"
    "${icupkg[@]}" -l "$work/icudtl.dat" > "$work/icu-filtered.txt"
    grep -v '\.cnv$' "$work/icu-original.txt" | diff -u - "$work/icu-filtered.txt"
    cp -p "$data" "$work/icu-original.dat"
    trap 'mv "$work/icu-original.dat" "$data"' EXIT
    cp "$work/icudtl.dat" "$data"
fi

# GN builds the bridges with V8's C++ ABI. Cargo also emits the matching bindings.
args=(--locked --release --target "$cargo_target")
if [[ $variant == ptrcomp ]]; then args+=(--features v8_enable_pointer_compression); fi
cargo build "${args[@]}"
gn="target/$cargo_target/release/gn_out"
[[ -f "$gn/args.gn" ]] || gn="target/$cargo_target/release/build/gn_out"
# Catch a mismatched GN build before publishing it under the requested ABI.
grep -Eq "^v8_enable_pointer_compression = ${compressed}[[:space:]]*$" "$gn/args.gn"
case "$target" in
    x86_64-unknown-linux-gnu)
        ar p "$gn/obj/librusty_v8.a" icudtl_dat.o > "$work/icudtl_dat.o"
        objcopy --dump-section .rodata="$work/embedded.dat" "$work/icudtl_dat.o"
        cmp "$work/icudtl.dat" "$work/embedded.dat"
        # Check the shipped sampler even on hosts that expose tsc_freq_khz.
        ar p "$gn/obj/librusty_v8.a" sampler.o > "$work/sampler.o"
        caller=$(objdump -drC "$work/sampler.o" | awk '
            /^[[:xdigit:]]+ <.*>:$/ { fn = $2 }
            /absl::base_internal::NominalCPUFrequency\(\)/ { print fn }
        ')
        if [[ $caller != '<v8::sampler::Sampler::Start()>:' ]]; then
            echo "Expected CPU frequency calibration only in Sampler::Start, found $caller" >&2
            exit 1
        fi
        ;;
    *-apple-ios*) (source tools/moli/check-ios.sh) ;;
    *-android)
        grep -Fxq "target_cpu = \"$cpu\"" "$gn/args.gn"
        grep -Fxq 'target_os = "android"' "$gn/args.gn"
        ;;
    *-ohos)
        grep -Fxq 'use_musl = true' "$gn/args.gn"
        grep -Fxq 'v8_enable_partition_alloc = false' "$gn/args.gn"
        grep -Fxq 'v8_enable_drumbrake = true' "$gn/args.gn"
        grep -Fxq 'v8_drumbrake_bounds_checks = true' "$gn/args.gn"
        ar t "$gn/obj/librusty_v8.a" | grep 'wasm-interpreter-runtime\.o$'
        ;;
esac
name=librusty_v8
ext=a
if [[ $target == *-windows-msvc ]]; then name=rusty_v8; ext=lib; fi
base="${suffix}_release_$target"
zstd -q --single-thread -19 -f "$gn/obj/$name.$ext" -o "dist/$name$base.$ext.zst"
cp "$gn/src_binding.rs" "dist/src_binding$base.rs"
