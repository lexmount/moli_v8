#!/usr/bin/env bash
# GN prefixes both target and host commands with this wrapper. The objects
# exported to Rust must match rustc. Bootstrapping tools use Chromium Clang.
set -eu
for arg in "$@"; do
    case $arg in
        obj/rusty_v8/*.o)
            shift
            exec "$MOLI_BINDINGS_CLANG" "$@" -Wno-unknown-warning-option
            ;;
    esac
done
exec "$@"
