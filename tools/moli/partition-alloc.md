# PartitionAlloc thread cache for a standalone Moli process

This experiment supports the pointer-compressed, shared-cage V8 build for
x86-64 GNU/Linux. The executable must own the process-wide PA malloc shim.
Adding the Cargo feature alone leaves the allocator unchanged. Published
r7 archives lack the bridge and report `EnableError::Unavailable`.

## Build and verify a local archive

Use a dedicated, clean checkout and the host prerequisites of the
[Linux release build](../../.github/workflows/moli-release.yml).
The build script checks out the pinned submodules, prepares ICU, and
generates a matched archive and Rust bindings. It verifies all four C
exports before marking the generated bindings. No release tag is needed.

```sh
tools/moli/build.sh x86_64-unknown-linux-gnu
(cd dist && sha256sum *.zst *.rs > SHA256SUMS)
export RUSTY_V8_ARCHIVE="$PWD/dist"
cargo run --locked --release --example pa_thread_cache \
  --features v8_enable_pointer_compression,moli_pa_thread_cache -- enabled
```

Point consuming Cargo builds at the same absolute directory. Leave
`RUSTY_V8_SRC_BINDING_PATH`, binding URL and mirror overrides unset.
The release loader checks both files against the manifest. An explicit
standalone archive file does not advertise the capability.

To exercise the fallback, start from the same sources using the stock
r7 release with the local archive override removed.

```sh
unset RUSTY_V8_ARCHIVE
cargo run --locked --release --example pa_thread_cache \
  --features v8_enable_pointer_compression,moli_pa_thread_cache -- unavailable
```

## Process ownership

Call the unsafe entry point from the main thread before starting workers,
V8 or other runtime systems. This replaces the startup roots exactly once.
Existing allocations remain releasable. Duplicate calls report
`EnableError::AlreadyConfigured`. Do not use this in a plugin or an embedder
that already configures PA. Dropping the controller leaves the cache enabled.

Keep the returned controller for the process lifetime. Delay the first
purge until startup has completed. After each `run_periodic_purge()`,
schedule the next call using `next_purge_delay()`. Use `request_purge()`
under memory pressure. Other threads drain their caches on later activity.

When updating PA, review the pinned startup defaults, allocator flags and
thread cache indices in `MainPartitionConstructor` and `ConfigurePartitions`.
Run the [standalone smoke test](../../examples/pa_thread_cache.rs) against
the newly built pair. It keeps allocations live across activation, moves
them between threads, and tests duplicate activation and both purge paths.
