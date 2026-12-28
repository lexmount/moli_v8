# PartitionAlloc and thread caches

All twelve mixed archives expose the `moli_pa_thread_cache` API. The
[release matrix](targets.txt) specifies which archives include a malloc shim.

| Targets | Allocator | Cache startup |
| --- | --- | --- |
| GNU/Linux glibc x64, ARM64, ARMv7 and macOS x64, ARM64 | Process-wide PA malloc shim | Main thread before workers |
| Windows MSVC x64, ARM64 | UCRT shim and direct PA calls for Rust | Main thread before workers |
| Android x64, ARM64 | Private PA root for Rust | First allocation, before publishing the root |
| iOS ARM64 device and simulator | Direct PA calls for Rust, optional process-wide malloc zone for the app owner | Image initialization |
| OHOS ARM64 | Private PA root for Rust | First allocation, before publishing the root |

On Windows and mobile SDKs use the following allocator in the final Rust
binary or SDK. Each returned pointer must be freed through the same heap.

```rust
#[global_allocator]
static HEAP: v8::partition_alloc::Allocator = v8::partition_alloc::Allocator;
```

* Windows uses the static release CRT (`-Ctarget-feature=+crt-static`).
  The Rust allocator directly references the same shim that overrides UCRT.
* Android uses a private PA heap without any changes to the SDK linker flags.
* On iOS, only a process owner may call `moli_v8_pa_install_apple_zone_v1`
  from a startup initializer. A library such as Moli Headless must leave
  that entry point unused. Its host retains its default zone and C++ operators.
* OHOS uses musl. The private Rust partition leaves native malloc unchanged.

All SDKs must remain loaded for the lifetime of threads using their heap.
The direct Rust allocator passes alignments above 512 KiB to System.
Where System itself uses PA, the native alignment limit still applies.
The pinned Linux ARM64 shim supports alignments up to 512 KiB.

## Verify the released library

On x86_64 GNU/Linux, run the example from the repository root. For other
hosts use the matching target and linker settings from the
[native tests](../../.github/workflows/moli-bindings.yml). The build fetches
the archive and matching Rust
declarations, verifies both against the manifest, then checks the ABI marker.

```sh
RUSTFLAGS="-C linker-plugin-lto" cargo run --locked --release \
  --target x86_64-unknown-linux-gnu --example pa_thread_cache \
  --features v8_enable_pointer_compression,moli_pa_thread_cache -- enabled
```

For a [local ThinLTO build](../../MOLI.md#building-the-thinlto-archive-locally),
set `RUSTY_V8_ARCHIVE` to the absolute path of the output directory.
Leave binding URL, path and mirror overrides unset. An explicit standalone
archive file does not advertise the capability.

To exercise the r7 fallback, run the example without linker plugin LTO or
a local override.

```sh
cargo run --locked --release --example pa_thread_cache \
  --features v8_enable_pointer_compression,moli_pa_thread_cache -- unavailable
```

## Startup and maintenance

On desktop, call [enable_thread_cache](../../src/partition_alloc.rs)
on the main thread before starting workers. This replaces startup roots once.
Existing allocations remain releasable. The macOS executable must own its PA
malloc zone. On mobile the cache starts during initialization and the API
acquires maintenance ownership. A second call returns `EnableError::AlreadyConfigured`.
Never configure another allocator or schedule purges against the same root.

The [Chromium foreground renderer policy](https://chromium.googlesource.com/chromium/src/+/refs/heads/main/base/allocator/partition_alloc_support.cc)
raises the maximum cached size to 32 KiB. Android devices reporting less
than 3.2 GiB of memory keep the 512-byte default. The bridge also keeps that
smaller limit when the memory query fails. Chromium field trials and dynamic
background and low-end device modes are outside this API.

Wait a minute before the first purge. After each `run_periodic_purge()`,
schedule the next call using `next_purge_delay()`. Use `request_purge()`
under memory pressure. Other threads drain their caches on subsequent activity.
Dropping the controller leaves the cache enabled.

When updating PA, review the startup defaults, allocator flags and cache
indices in `MainPartitionConstructor` and `ConfigurePartitions`. The
[example](../../examples/pa_thread_cache.rs) checks pre-existing allocations,
alignment, cross-thread frees, duplicate activation and both purge paths.
