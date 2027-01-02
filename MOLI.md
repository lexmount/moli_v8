# Moli's V8 bindings

This branch builds on [rusty_v8 v158.1.0](https://github.com/denoland/rusty_v8/commit/f7258fb721d8c52a96ea366a94f67c17c846fbfe)
and [V8 15.8.62.23](https://github.com/denoland/v8/commit/297f7771e10071f09a77a53b3d1955957e4ceca5).
The Moli workspace pins a commit on this branch in its Cargo manifest.
The `Moli-Commit` trailers identify the original changes in `lexmount/moli`.

## Release builds

[The release workflow](.github/workflows/moli-release.yml) uses
[`targets.txt`](tools/moli/targets.txt) as the list of supported Rust triples,
GitHub runners, pointer compression variants and PA thread cache support.
It builds the static library
with GN and publishes it as `.a.zst` or `.lib.zst` alongside the generated
Rust bindings. Packaging requires the `zstd` command.
OHOS uses an ARM64 musl build with DrumBrake and an OHOS asset name. The iOS
device and simulator artifacts are separate.

We follow the [pinned V8 defaults](https://github.com/denoland/v8/blob/297f7771e10071f09a77a53b3d1955957e4ceca5/gni/v8.gni#L354-L358)
for pointer compression. All x86_64 and aarch64 releases use the shared
compression cage. ARMv7 uses native 32-bit pointers. The release script checks
the GN setting against the selected archive variant.

The seven desktop targets use PartitionAlloc with a malloc shim and
thread cache support, including ARMv7 with uncompressed V8 pointers.
Android, iOS and OHOS retain the existing engine and host allocators.
The V8 sandbox stays disabled because Moli passes Rust-owned buffers to V8.

The release workflow prepares Chromium's common, Android and iOS ICU
packages once on Linux. It removes the legacy `.cnv` tables because Moli
uses `encoding_rs` for documents and TextDecoder. Each target checks that
its static library embeds the matching filtered package. Embedders calling
these ICU converters directly should supply their own conversion data.

Local release builds need `icupkg` (Debian's `icu-devtools`) on PATH, or
`MOLI_ICU_DATA_DIR` pointing to the output of `tools/moli/prepare-icu.sh DIR`
generated from the same pinned ICU checkout.

Every release builds V8, its startup snapshot and the Rust bindings from
the pinned source checkout. GN uses Chromium's compiler for native code
and LLVM 23 for the C++ bridges. It writes one complete static library
per target. The release job checks the exact asset list and publishes each
library alongside the Rust declarations generated in that build.

Moli prebuilt libraries require a Rust compiler using LLVM 23 and a final
linker that can read the LLVM 23 bitcode in the C++ bridges. The build
script checks the compiler before downloading the release. The seven desktop
archives include the [PartitionAlloc thread cache API](tools/moli/partition-alloc.md).

The Moli workspace enables `-C linker-plugin-lto` in every profile for
cross-language inlining. Downstream builds can also link native Rust
objects with the same archive. Use Cargo's target-specific rustflags to
add flags to the workspace defaults. Setting `RUSTFLAGS` or
`CARGO_ENCODED_RUSTFLAGS` replaces those defaults.

To publish a revision, update [`release-tag`](tools/moli/release-tag) with a
fresh `moli-<version>-r<number>` tag and commit it on this branch. Start the
build by pushing the tag.

```sh
tag=$(cat tools/moli/release-tag)
git tag "$tag"
git push origin "refs/tags/$tag"
```

The publish job checks the complete artifact list and generates
`SHA256SUMS`. For an infrastructure failure, rerun failed jobs. For changes
to a build input, use a fresh tag. Update the Moli workspace pin after the
release is available.

## Using the archives

Cargo verifies the Zstandard archive and bindings against `SHA256SUMS`.
The build script decompresses the library in Rust. Missing release files
and checksum failures stop the build.
For offline builds put those two files and `SHA256SUMS` in a directory and
set `RUSTY_V8_ARCHIVE` to its absolute path. Chromium submodules are opt-in.
The [mobile SDK licenses](moli-licenses) are checked against the pinned
sources when building the release.

Release archives have V8 checks disabled and use a shared cage on 64-bit
targets. For `v8_enable_v8_checks` or `v8_enable_multi_cage`, build from
source or point `RUSTY_V8_ARCHIVE` directly at a matching custom library.
iOS prebuilt libraries always require `v8_enable_v8_checks` to be disabled.
For targets that require a Moli archive, supply absolute file paths in
`RUSTY_V8_ARCHIVE` and `RUSTY_V8_SRC_BINDING_PATH` and set
`RUSTY_V8_ARCHIVE_SHA256` to the archive's digest.

The fallback bindings and headers in `gen/` come from `v8-158.1.0.crate`
(SHA-256 `9d75077d9df3edb43e4826380649c15c228af8f3d4b4fa1f9565341e8bff6d0f`).

For local source builds use `tools/moli/build.sh <target>` in a dedicated
checkout with the host dependencies from the workflow. To run the API
tests on Linux x86_64 with the published archive and the ICU fixture, run

```sh
git submodule update --init --checkout --depth 1 -- third_party/icu
RUSTFLAGS="-C linker-plugin-lto" cargo test --locked --lib --tests \
  --features v8_enable_pointer_compression
```

## Moli extensions

- Add each `src/*_ext.cc` translation unit to `BUILD.gn`. GN builds these
  bridges with the same compiler, headers and ABI as V8. The desktop
  fallback discovers them through `build_moli_v8_ext()` in `build.rs`.
- Windows shims use `clang-cl`, matching V8's supported Windows compiler and
  the MSVC ABI of the prebuilt archive. V8's public headers use Clang builtins
  and cannot be compiled as C++ translation units by `cl.exe`.
- `src/object_template_ext.cc` exposes the template access checks and lazy
  property side-effect options used by the DOM bindings. Object native data
  properties use upstream's `SetAccessor` bridge to V8's setter V2 API.
- `src/context_ext.cc` exposes backup-incumbent-context scopes, cached getter
  templates and receiver access checks. Global detachment and context disposal
  use the upstream bindings.
- `src/function_ext.cc` and `src/message_ext.cc` expose bound function targets
  and script origin options. `src/isolate_ext.cc` and
  `src/shared_array_buffer_ext.cc` expose the existing embedder callbacks
  and conditional feature installation. For r6, r7, r12 and r14, Cargo
  compiles these four bridges against the bundled headers. Source builds
  include them in the static library through `BUILD.gn`.
- `src/inspector_context_ext.cc` and `src/inspector_session_ext.cc` expose the
  inspector context/session operations required by Moli's CDP implementation.
  Keep the session state vector opaque. The archive's CRDTP helpers own its
  storage and copy out the CBOR bytes. Chromium libc++ and the host standard
  library can use different vector layouts.
- `src/inspector_client_ext.cc` exposes the Inspector deep serialization and
  command line API callbacks. Rust exchanges opaque pointers and V8 locals
  with the C++ bridge.
  The bridge matches Chromium's register return for Inspector-owned pointers
  when the local standard library uses an indirect return. The
  `inspector_deep_serialization` test exercises this with the linked archive.
- `src/module_ext.cc` exposes the synthetic-module export hook used to write
  V8's uninitialized binding sentinel for Wasm `v128` namespace cells. Check
  `RootIndex::kTdzHoleValue` in the pinned V8 `src/roots/roots.h` at each
  upgrade. The archive must keep the default `v8_enable_tdz_hole=true`.
- `src/wasm_ext.cc` exposes compile-time imports for JS string builtins and
  imported string constants. Calls without compile options stay on rusty_v8's
  native Rust/C ABI path. This avoids crossing the prebuilt-libc++/host-libstdc++
  `std::span` ABI boundary from the local C++ extension.
- `src/cpu_profiler_ext.cc` and `src/cpu_profiler.rs` expose the sampling
  profiler used by Moli diagnostics.

## Version-specific corrections

- [The Inspector patch](patches/inspector-json-errors.patch) backports
  [V8 9aca1b49](https://github.com/v8/v8/commit/9aca1b49b6884460743d4f9963330a3dc8998a41).
  It returns a protocol error when an Inspector response exceeds the CBOR
  nesting limit during JSON conversion. Drop it once the pinned V8 includes the fix.
- [The sampler patch](patches/sampler-start-calibration.patch) defers Abseil's
  CPU frequency calibration until `Sampler::Start()` on signal-based platforms.
  Both the CPU profiler and the `--prof` ticker pass through this method before
  sending SIGPROF. This preserves the [livelock fix](https://github.com/v8/v8/commit/ed5a757d1cb)
  without forcing calibration when an isolate creates its idle ticker.
- The iOS device build asks Darwin for an aligned cage reservation and
  uses the Xcode linker for Chromium host tools. Android builds respect
  the NDK flags supplied by the Moli build scripts.
- The iOS and OHOS source builds apply `patches/arm64-drumbrake-flags.patch`
  to the pinned V8 submodule. Drop this ARM64 backport of
  [V8 d1204af11b95](https://github.com/v8/v8/commit/d1204af11b954751db6279725b5db526cd3ccb04)
  when the interpreter uses `SharedFunctionInfo::Flags` for the JS receiver check.
- `patches/drumbrake-managed-handles.patch` backports the interpreter sources
  from [V8 c8b709085e21](https://github.com/v8/v8/commit/c8b709085e21e905a5d24a133e0591271b0231ca).
  It keeps the interpreter alive across calls that can trigger GC and updates
  the remaining `raw()` and `TrustedCast` calls for the 15.8 APIs.
- `src/module.rs` requires a `Promise` from synthetic module evaluation steps
  on both callback ABIs. This matches `v8-script.h` and catches invalid return
  types before V8's runtime check aborts the process.
- `src/function.rs` declares `v8::Function::GetName()` as returning `Value`,
  matching V8's public API. Declaring it as `String` is unsound for callable
  proxies and other non-string names.
- The snapshot path in `src/isolate.rs` drops isolate slots and guaranteed
  context-annex finalizers before disposing the isolate handle. This lets their
  `Weak` globals reset while V8 is live and prevents unserialized native-context
  handles from reaching `SnapshotCreator::CreateBlob()`.
- Ordinary isolate teardown uses the same ordering before V8's final teardown
  GC. Weak handles also retain their callback data until V8's second pass has
  run, even when the guaranteed-finalizer map is being drained.
- Ordinary isolate teardown and snapshot-creator teardown are covered by
  `context_annex_weak_handles_are_safe_during_isolate_teardown` and
  `snapshot_creator_cleans_up_context_annex_before_creating_blob` in
  Moli’s `moli-renderer-v8/src/script_vm/document_isolate.rs`.

## Upgrades

Start from the matching upstream tag. Refresh the public headers, generated
bindings and crate checksum, then replay the individual Moli changes and
check whether the engine backports are still needed. Update the V8 version,
fork revision and Inspector schemas in `lexmount/moli`.
Run `cargo tree --locked -i v8` there to verify that the workspace and
transitive consumers resolve the same fork.

## Bounded regular expressions

Moli uses upstream's `RegExp::new_with_backtrack_limit` binding and the linked
archive's `RegExp::max_backtrack_limit()`. The Rust wrapper returns `None`
for zero or out-of-range limits and preserves the pending exception for
invalid syntax. `moli-v8-test-util/tests/regexp_bindings.rs` covers these
cases with and without pointer compression.

## Building the ThinLTO archive locally

In a dedicated checkout with the host dependencies from
[the binding workflow](.github/workflows/moli-bindings.yml), install Python
3.11+, zstd and LLVM matching the major version printed by `rustc -vV`.
For example, on Linux x86-64 run

```sh
export MOLI_LLVM=/usr/lib/llvm-23
export LIBCLANG_PATH="$MOLI_LLVM/lib"
target=x86_64-unknown-linux-gnu
tools/moli/build.sh "$target"
```

The script prepares the pinned submodules, compiles all 13 V8 bridges
and includes the PA bridge on desktop. It checks pointer compression,
LLVM triples, ThinLTO summaries, C exports and archive membership.

The directory `target/moli-$target/dist` contains the LLVM 23 archive,
generated bindings and `SHA256SUMS`. Point `RUSTY_V8_ARCHIVE` at
that directory to use local builds. For cross-language inlining, use this
checkout's Rust crate with `-C linker-plugin-lto` and a matching version of
LLD. To check callback return values on Linux x86-64, run

```sh
RUSTY_V8_ARCHIVE="$PWD/target/moli-$target/dist" \
RUSTFLAGS="-C linker-plugin-lto" \
cargo test --locked --release --target "$target" \
  --features v8_enable_pointer_compression --test test_callback_return_slots
```

On Linux arm64, select the LLD bundled with rustc as shown in the binding
workflow. On MSVC, select `rust-lld`, use `-Ctarget-feature=+crt-static`
and disable `prefer-dynamic` for proc macros with linker plugin LTO. On macOS, target macOS 13
or later and select a matching `ld64.lld`. The crate links Foundation for
V8 and Security for PA. For `-C linker-plugin-lto`, the macOS workflow
shows how to translate rustc's GNU plugin options for the Mach-O linker.

Earlier Rust bindings could mark the callback frame read-only and lose
return values after inlining. Keep the corrected Rust types together with
the mixed library. Cache each target separately and regenerate the files
when the release, ABI, compiler major version or bridge sources change.
