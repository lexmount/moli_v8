# PartitionAlloc thread cache for a standalone Moli process

The thread cache bridge supports the pointer-compressed, shared-cage V8 build for
x86_64 and arm64 on GNU/Linux and macOS. The executable must own the
process-wide PA malloc shim.
Adding the Cargo feature alone leaves the allocator unchanged. Published
r7 archives lack the bridge and report `EnableError::Unavailable`.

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

## Process ownership

Call the unsafe entry point from the main thread before starting workers,
V8 or other runtime systems. This replaces the startup roots exactly once.
Existing allocations remain releasable. Duplicate calls report
`EnableError::AlreadyConfigured`. Do not use this in a plugin or an embedder
that already configures PA. Dropping the controller leaves the cache enabled.

Moli renders in the CLI process. The bridge enables each malloc partition
and uses [Chromium's foreground renderer
limit](https://chromium.googlesource.com/chromium/src/+/refs/heads/main/base/allocator/partition_alloc_support.cc)
for the whole process. The pinned PA version sets that limit to 32 KiB.
On macOS the owning executable must have installed its PA malloc zone.
Other targets keep their existing allocators.

Keep the returned controller for the process lifetime. Wait at least one
minute before the first purge. After each `run_periodic_purge()`,
schedule the next call using `next_purge_delay()`. Use `request_purge()`
under memory pressure. Other threads drain their caches on later activity.

When updating PA, review the pinned startup defaults, allocator flags and
thread cache indices in `MainPartitionConstructor` and `ConfigurePartitions`.
Run the [standalone smoke test](../../examples/pa_thread_cache.rs) against
the newly built pair. It keeps allocations live across activation, moves
them between threads, and tests duplicate activation and both purge paths.
