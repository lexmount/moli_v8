# Sourced by build.sh on an Apple Silicon runner.
platform=device
if [[ $target == aarch64-apple-ios-sim ]]; then platform=simulator; fi
export IPHONEOS_DEPLOYMENT_TARGET=14.0
developer_dir=$(xcode-select -p)
python=$(command -v "${PYTHON:-python3}")
# Rust host tools execute Python linkers with an SDKROOT for their GN
# toolchain. Use a real interpreter to avoid the /usr/bin xcrun shim.
if [[ "$python" == /usr/bin/python3 ]]; then
    python="$developer_dir/usr/bin/python3"
fi
use_python "$python"
export LIBCLANG_PATH=${LIBCLANG_PATH:-"$developer_dir/Toolchains/XcodeDefault.xctoolchain/usr/lib"}
if [[ -z ${CLANG_BASE_PATH:-} ]]; then
    clang_version=$(PYTHONPATH=tools/clang/scripts PYTHONDONTWRITEBYTECODE=1 "$PYTHON" -c 'from update import PACKAGE_VERSION; print(PACKAGE_VERSION)')
    export CLANG_BASE_PATH="$work/host-tools/clang-$clang_version"
    if [[ ! -x "$CLANG_BASE_PATH/bin/clang" ]]; then
        mkdir -p "$CLANG_BASE_PATH"
        clang_archive="$work/chromium-clang.tar.xz"
        curl --retry 3 --max-time 600 -fsSL \
            "https://commondatastorage.googleapis.com/chromium-browser-clang/Mac_arm64/clang-$clang_version.tar.xz" \
            -o "$clang_archive"
        tar -xJf "$clang_archive" -C "$CLANG_BASE_PATH"
    fi
fi

# Fetch the tool versions pinned in V8 DEPS. curl also honors the Mac's
# configured proxy, unlike the upstream Python HTTPSConnection downloader.
fetch_tool() {
    local package=$1 version=$2 tool=$3
    local dir="$work/host-tools/$v8_version/$tool" api instance url
    [[ -x "$dir/$tool" ]] && return 0
    api=https://chrome-infra-packages.appspot.com/_ah/api/repo/v1
    mkdir -p "$dir"
    instance=$(curl --retry 3 --max-time 120 -fsSLG "$api/instance/resolve" \
        --data-urlencode "package_name=$package" --data-urlencode "version=$version" |
        python3 -c 'import json,sys; print(json.load(sys.stdin)["instance_id"])')
    url=$(curl --retry 3 --max-time 120 -fsSLG "$api/instance" \
        --data-urlencode "package_name=$package" --data-urlencode "instance_id=$instance" |
        python3 -c 'import json,sys; print(json.load(sys.stdin)["fetch_url"])')
    curl --retry 3 --max-time 120 -fsSL "$url" -o "$dir/package.zip"
    unzip -oq "$dir/package.zip" -d "$dir"
    chmod +x "$dir/$tool"
}
if [[ -z ${GN:-} ]]; then
    fetch_tool gn/gn/mac-arm64 git_revision:938087829fcbcc8fd87835ee301dd522c7637685 gn
    export GN="$work/host-tools/$v8_version/gn/gn"
fi
if [[ -z ${NINJA:-} ]]; then
    fetch_tool infra/3pp/tools/ninja/mac-arm64 version:3@1.12.1.chromium.4 ninja
    export NINJA="$work/host-tools/$v8_version/ninja/ninja"
fi
# V8's metagen uses libclang separately from the Chromium host Rust toolchain.
for dep_dir in third_party/rust-toolchain third_party/llvm-libclang; do
    read -r dep_url dep_sha < <(
        PYTHONPATH=tools PYTHONDONTWRITEBYTECODE=1 "$PYTHON" -c '
import sys
from v8_deps import deps
dep = deps[sys.argv[1]]
obj = next(o for o in dep["objects"] if o["object_name"].startswith("Mac_arm64/"))
print("https://storage.googleapis.com/" + dep["bucket"] + "/" + obj["object_name"], obj["sha256sum"])
' "$dep_dir"
    )
    if [[ -f "$dep_dir/.rusty_v8_version" ]] &&
       [[ $(cat "$dep_dir/.rusty_v8_version") == "$dep_url" ]]; then
        continue
    fi
    archive="$work/${dep_dir##*/}.tar.xz"
    curl --retry 3 --max-time 600 -fsSL "$dep_url" -o "$archive"
    printf '%s  %s\n' "$dep_sha" "$archive" | shasum -a 256 -c -
    mkdir -p "$dep_dir"
    tar -xJf "$archive" -C "$dep_dir"
    printf '%s' "$dep_url" > "$dep_dir/.rusty_v8_version"
done

export PRINT_GN_ARGS=1
# The target toolchain needs llvm-ar for LLVM bitcode. The macOS host
# tools continue to link with Xcode via xcode27-host-linker.patch.
export GN_ARGS='target_os="ios" target_environment="'"$platform"'" ios_deployment_target="14.0" ios_enable_code_signing=false symbol_level=0 use_lld=true cppgc_enable_caged_heap=false v8_jitless=true v8_enable_pointer_compression_shared_cage=true v8_enable_31bit_smis_on_64bit_arch=true v8_use_external_startup_data=false v8_enable_webassembly=true v8_enable_drumbrake=true v8_enable_drumbrake_tracing=true v8_drumbrake_bounds_checks=true v8_enable_sparkplug=false v8_enable_maglev=false v8_enable_turbofan=false'
