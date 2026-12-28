# Chromium uses the NDK for Bionic headers and its own Clang for codegen.
api=28
cpu=arm64
if [[ $target == x86_64-linux-android ]]; then cpu=x64; fi
export ANDROID_NDK_HOME="$work/android-ndk-r28c"
export ANDROID_NDK="$ANDROID_NDK_HOME" ANDROID_NDK_ROOT="$ANDROID_NDK_HOME"
if [[ ! -d "$ANDROID_NDK_HOME" ]]; then
    curl -fsSL --retry 5 --retry-all-errors https://dl.google.com/android/repository/android-ndk-r28c-linux.zip -o "$work/ndk.zip"
    echo "dfb20d396df28ca02a8c708314b814a4d961dc9074f9a161932746f815aa552f  $work/ndk.zip" | sha256sum -c -
    unzip -q "$work/ndk.zip" -d "$work"
    rm "$work/ndk.zip"
fi
tool="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64"
key=${target//-/_}
export "CARGO_TARGET_${key^^}_LINKER=$tool/bin/$target$api-clang"
export "CC_$key=$tool/bin/$target$api-clang" "CXX_$key=$tool/bin/$target$api-clang++" "AR_$key=$tool/bin/llvm-ar"
# Standalone rusty_v8 omits the Android gclient checkouts and args file.
# Pull the two GN dependencies from this V8 revision's DEPS.
checkout_dependency() {
    local dir=third_party/$1 remote=$2 commit=$3
    if [[ ! -d "$dir/.git" ]]; then git init -q "$dir"; fi
    if ! git -C "$dir" cat-file -e "$commit^{commit}" 2>/dev/null; then
        git -C "$dir" fetch --depth 1 "https://chromium.googlesource.com/$remote.git" "$commit"
    fi
    git -C "$dir" checkout --detach "$commit"
}
checkout_dependency android_platform chromium/src/third_party/android_platform a2902d9644d9e26c519e5304f6a8a064efc3fa09
# Only these GN inputs from Catapult are used by the static V8 build.
catapult=https://chromium.googlesource.com/catapult/+/f44fbfda510b51755b644a7b76c71d0804aa653e
while read -r sha name; do
    dest=third_party/catapult/$name
    if ! echo "$sha  $dest" | sha256sum --status -c - 2>/dev/null; then
        mkdir -p "$(dirname "$dest")"
        curl -fsSL --retry 3 "$catapult/$name?format=TEXT" | base64 -d > "$dest"
        echo "$sha  $dest" | sha256sum -c -
    fi
done <<'GN'
abc894beb965d4ad1ebbbdb29a07589d5ca5f4df1422a66abe82b683c53b804c tracing/BUILD.gn
487370ad5af6f37b7e8ad00dcbf5795c20f9c9d824463bc71c5481bafbf065a9 tracing/trace_viewer.gni
e131678bf68ea3cbb1285a5061dc03dd8b41fe9aec85faeba99b93bcf60e8bf0 third_party/vinn/BUILD.gn
GN
mkdir -p third_party/android_toolchain
ln -sfn "$ANDROID_NDK_HOME" third_party/android_toolchain/ndk
printf 'android_ndk_version = "28.2.13676358"\n' > build/config/gclient_args.gni

# Install the Chromium compiler and its Android runtime.
if [[ -z ${CLANG_BASE_PATH:-} ]]; then
    export CLANG_BASE_PATH="$work/clang-$v8_version"
    if [[ ! -f "$CLANG_BASE_PATH/.installed" ]]; then
        mkdir -p "$CLANG_BASE_PATH"
        # Chromium ships Android compiler builtins separately from host Clang.
        for package in clang clang-android-runtime-library; do
            read -r url sha < <(PYTHONPATH=tools python3 - "$package" <<'PY'
import sys
from v8_deps import deps
dep = deps['third_party/llvm-build/Release+Asserts']
prefix = f'Linux_x64/{sys.argv[1]}-llvmorg-'
obj, = (o for o in dep['objects'] if o['object_name'].startswith(prefix))
print(f"https://storage.googleapis.com/{dep['bucket']}/{obj['object_name']}", obj['sha256sum'])
PY
            )
            curl -fsSL --retry 3 "$url" -o "$work/$package.tar.xz"
            echo "$sha  $work/$package.tar.xz" | sha256sum -c -
            tar -xJf "$work/$package.tar.xz" -C "$CLANG_BASE_PATH"
        done
        touch "$CLANG_BASE_PATH/.installed"
    fi
fi
export MOLI_ANDROID_CLANG_ARGS="--target=$target$api --sysroot=$tool/sysroot -resource-dir=$("$CLANG_BASE_PATH/bin/clang" -print-resource-dir)"
# Android's allocator shim requires --wrap on the final link, outside GN for Molio.
export GN_ARGS="v8_enable_partition_alloc=false v8_target_cpu=\"$cpu\" target_cpu=\"$cpu\" target_os=\"android\" default_min_sdk_version=$api android_ndk_api_level=$api symbol_level=0 v8_monolithic_for_shared_library=true"
