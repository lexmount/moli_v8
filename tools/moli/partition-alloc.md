# PartitionAlloc and thread caches

All twelve mixed archives expose the `moli_pa_thread_cache` API. The
[release matrix](targets.txt) defines two ownership models.

| Targets | Allocator | Cache startup |
| --- | --- | --- |
| GNU/Linux glibc x64, ARM64, ARMv7 and macOS x64, ARM64 | Process-wide PA malloc shim | Main thread before workers |
| Windows MSVC x64, ARM64 | Private PA root for Rust | Main thread before workers |
| Android x64, ARM64, iOS ARM64 device and simulator, OHOS ARM64 | Private PA root for Rust | First allocation, before publishing the root |

Use the matching allocator in a private-root binary or SDK.

```rust
#[global_allocator]
static HEAP: v8::partition_alloc::Allocator = v8::partition_alloc::Allocator;
```

The private heap leaves host malloc, native V8 allocations and CRT ownership
unchanged. Allocate and free through the same Rust image. Alignments greater
than 512 KiB use the system allocator for both operations. The SDK must stay
loaded for the lifetime of threads using its heap.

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

With the malloc shim, call [enable_thread_cache](../../src/partition_alloc.rs)
on the main thread before starting workers. This replaces startup roots once.
Existing allocations remain releasable. The macOS executable must own its PA
malloc zone. On Windows the same startup call activates the private root's
cache. On mobile it only acquires maintenance ownership and configures the
renderer threshold. A second call returns `EnableError::AlreadyConfigured`.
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
