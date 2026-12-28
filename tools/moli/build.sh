#!/usr/bin/env bash
# Run in a clean checkout after installing the host dependencies.
set -euo pipefail
cd "$(dirname "$0")/../.."
target=${1:?expected a release target}
mode=${2:-}
if [[ $# -gt 2 || (-n $mode && $mode != --bindings-thinlto) ]]; then
    echo "usage: $0 TARGET [--bindings-thinlto]" >&2
    exit 2
fi
read -r variant allocator < <(awk -v target="$target" '$1 == target {print $3, $4}' tools/moli/targets.txt) || {
    echo "Unsupported release target $target" >&2
    exit 1
}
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
export CARGO_TARGET_DIR=target
unset MOLI_V8_THINLTO
if [[ $mode == --bindings-thinlto ]]; then
    : "${CLANG_BASE_PATH:?Set CLANG_BASE_PATH to the LLVM installation matching rustc}"
    if [[ ${OS:-} == Windows_NT ]]; then
        export PATH="$(cygpath -u "$CLANG_BASE_PATH")/bin:$PATH"
    else
        export PATH="$CLANG_BASE_PATH/bin:$PATH"
    fi
    python3 tools/moli/thinlto.py --check-tools
    # These configurations generate layouts on the host. Use Chromium's
    # pinned toolchain for the generators, and LLVM matching rustc for the
    # bridge translation units. The other builds use checked-in headers.
    case "$target" in
        armv7-*|*-apple-ios*|*-ohos)
            export MOLI_BINDINGS_CLANG="$CLANG_BASE_PATH/bin/clang++"
            unset CLANG_BASE_PATH
            ;;
    esac
fi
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
            # Link PA independently of the native engine, just as on ARMv7.
            export GN_ARGS="v8_enable_partition_alloc=false"
            # The tools/win mirror can advertise commits before their objects exist.
            mkdir -p tools/win
            curl -fsSL --retry 5 --retry-all-errors -o "$work/tools-win.tar.gz" \
                "https://chromium.googlesource.com/chromium/src/tools/win/+archive/$(git rev-parse HEAD:tools/win).tar.gz"
            tar -xzf "$work/tools-win.tar.gz" -C tools/win
        fi
        ;;
esac

if [[ $allocator == shim || $allocator == private ]]; then
    # The startup option defaults in the bridge track MainPartitionConstructor.
    # Review those defaults when rolling the PartitionAlloc gitlink.
    pa_pin=566ebad54d97777c36615883259a9f9d2c106d37
    if [[ $(git rev-parse HEAD:third_party/partition_alloc) != "$pa_pin" ||
          $(git -C third_party/partition_alloc rev-parse HEAD) != "$pa_pin" ]]; then
        echo "Recheck PA startup and thread-cache configuration before updating the pin" >&2
        exit 1
    fi
    export GN_ARGS="${GN_ARGS:-} moli_build_pa_thread_cache=true use_partition_alloc=true"
    if [[ $allocator == private ]]; then
        # Static SDKs must not replace malloc in a host app.
        export GN_ARGS="$GN_ARGS use_allocator_shim=false use_partition_alloc_as_malloc=false"
    elif [[ $target == *-apple-ios* ]]; then
        # The app explicitly installs the zone. Headless only calls the heap
        # through Rust, even if the SDK archive is force-loaded.
        export GN_ARGS="$GN_ARGS use_allocator_shim=true use_partition_alloc_as_malloc=true"
    elif [[ $target == *-android ]]; then
        # Wrapped frees can receive allocations made by a system library.
        export GN_ARGS="$GN_ARGS partition_alloc_enable_system_free_fallback=true"
    fi
fi

args=(--locked --release --target "$cargo_target")
if [[ $variant == ptrcomp ]]; then args+=(--features v8_enable_pointer_compression); fi

if [[ $mode == --bindings-thinlto ]]; then
    # Keep generated files and output assets away from the release job.
    export CARGO_TARGET_DIR="target/thinlto/$target" MOLI_V8_THINLTO=1
    if [[ -n ${MOLI_BINDINGS_CLANG:-} ]]; then
        export GN_ARGS="${GN_ARGS:-} cc_wrapper=\"$PWD/tools/moli/binding-compiler.sh\""
    else
        export GN_ARGS="${GN_ARGS:-} rust_sysroot_absolute=\"$(rustc --print sysroot | tr '\\' '/')\" rustc_version=\"$(rustc -V | cut -d' ' -f2)\""
    fi
    cargo check "${args[@]}" --message-format=json-render-diagnostics > "$work/check.json"
    python3 tools/moli/thinlto.py --package "$target" "$work/check.json"
    exit 0
fi
export V8_FROM_SOURCE=1

# A release must carry the same third-party notices that mobile consumers ship.
cmp LICENSE moli-licenses/rusty_v8
for file in v8/LICENSE*; do cmp "$file" "moli-licenses/${file##*/}"; done
for lib in libc++ libc++abi; do cmp "third_party/$lib/src/LICENSE.TXT" "moli-licenses/$lib"; done

# Match third_party/icu/BUILD.gn. Moli decodes web inputs with encoding_rs.
case "$target" in
    *-android) icu=android ;;
    *-apple-ios*) icu=ios ;;
    *) icu=common ;;
esac
if [[ -z ${MOLI_ICU_DATA_DIR:-} ]]; then
    MOLI_ICU_DATA_DIR="$work/icu"
    tools/moli/prepare-icu.sh "$MOLI_ICU_DATA_DIR"
fi
data="third_party/icu/$icu/icudtl.dat"
cp -p "$data" "$work/icu-original.dat"
trap 'mv "$work/icu-original.dat" "$data"' EXIT
cp "$MOLI_ICU_DATA_DIR/$icu/icudtl.dat" "$data"

# GN builds the bridges with V8's C++ ABI. Cargo also emits the matching bindings.
cargo build "${args[@]}"
gn="target/$cargo_target/release/gn_out"
[[ -f "$gn/args.gn" ]] || gn="target/$cargo_target/release/build/gn_out"
# Catch a mismatched GN build before publishing it under the requested ABI.
grep -Eq "^v8_enable_pointer_compression = ${compressed}[[:space:]]*$" "$gn/args.gn"
case "$target" in
    x86_64-unknown-linux-gnu)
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
# GN embeds the data verbatim in ELF, Mach-O and COFF objects.
python3 - "$gn/obj/$name.$ext" "$data" <<'PYTHON'
import mmap
import pathlib
import sys

library, data = map(pathlib.Path, sys.argv[1:])
with library.open("rb") as file, mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ) as archive:
    if archive.find(data.read_bytes()) < 0:
        sys.exit(f"{library} does not contain the filtered {data}")
PYTHON
base="${suffix}_release_$target"
zstd -q --single-thread -19 -f "$gn/obj/$name.$ext" -o "dist/$name$base.$ext.zst"
cp "$gn/src_binding.rs" "dist/src_binding$base.rs"
if [[ $allocator == shim || $allocator == private ]]; then
    # Verify each exported C entry point before advertising the ABI.
    if [[ $target == *-windows-msvc ]]; then
        llvm-ar p "$gn/obj/$name.$ext" obj/rusty_v8/partition_alloc_thread_cache.obj > "$work/pa-bridge.o"
        llvm-nm -g --defined-only "$work/pa-bridge.o" > "$work/pa-exports"
    else
        ar p "$gn/obj/$name.$ext" partition_alloc_thread_cache.o > "$work/pa-bridge.o"
    fi
    if [[ $target == *-apple-* ]]; then
        nm -gU "$work/pa-bridge.o" > "$work/pa-exports"
    elif [[ $target != *-windows-msvc ]]; then
        nm -g --defined-only "$work/pa-bridge.o" > "$work/pa-exports"
    fi
    ops=(enable next_purge_us periodic_purge purge_all)
    if [[ $allocator == private || $target == *-windows-msvc || $target == *-apple-ios* ]]; then ops+=(alloc free); fi
    for op in "${ops[@]}"; do
        grep -Eq "[[:space:]]T[[:space:]]_?moli_v8_pa_${op}_v1$" "$work/pa-exports"
    done
    printf '\n// moli-v8: pa-thread-cache-v1 %s\n' "$allocator" >> "dist/src_binding$base.rs"
fi
