# Validate both GN settings and the Mach-O platform in each archive member.
"$GN" --script-executable="$PYTHON" args "$gn" --list --short > "$work/effective-gn-args.txt"
python3 - "$gn/args.gn" "$work/effective-gn-args.txt" "$platform" <<'PY'
import pathlib
import re
import sys

required = {
    'target_os': '"ios"',
    'target_environment': f'"{sys.argv[3]}"',
    'target_cpu': '"arm64"',
    'use_custom_libcxx': 'true',
    'cppgc_enable_caged_heap': 'false',
    'is_debug': 'false',
    'v8_enable_sandbox': 'false',
    'v8_enable_v8_checks': 'false',
    'v8_jitless': 'true',
    'v8_enable_webassembly': 'true',
    'v8_enable_drumbrake': 'true',
    'v8_enable_drumbrake_tracing': 'true',
    'v8_drumbrake_bounds_checks': 'true',
    'v8_enable_pointer_compression': 'true',
    'v8_enable_pointer_compression_shared_cage': 'true',
    'v8_enable_31bit_smis_on_64bit_arch': 'true',
    'v8_use_external_startup_data': 'false',
    'v8_enable_sparkplug': 'false',
    'v8_enable_maglev': 'false',
    'v8_enable_turbofan': 'false',
}
for filename in sys.argv[1:3]:
    actual = dict(re.findall(r'(?m)^\s*(\w+)\s*=\s*(\S+)', pathlib.Path(filename).read_text()))
    for key, value in required.items():
        if actual.get(key) != value:
            sys.exit(f'{filename}: {key}: expected {value}, found {actual.get(key)}')
PY

cd "$gn/obj"
# Inspect every object because the simulator can also report arm64.
# LLVM skips the bitcode members here. thinlto.py checks their triples.
llvm-objdump --macho --private-headers librusty_v8.a > "$work/v8-load-commands.log"
awk -v target="$platform" '
    $1 ~ /^MH_MAGIC/ && $2 != "ARM64" { invalid++ }
    $2 ~ /^LC_VERSION_MIN_/ && (target != "device" || $2 != "LC_VERSION_MIN_IPHONEOS") { invalid++ }
    $1 == "platform" {
        seen++
        if (target == "device" && toupper($2) != "IOS" && $2 != "2") invalid++
        if (target == "simulator" && toupper($2) != "IOSSIMULATOR" && $2 != "7") invalid++
    }
    END { exit (!seen || invalid) }
' "$work/v8-load-commands.log"
llvm-nm --defined-only --demangle librusty_v8.a > "$work/v8-symbols.log"
grep 'WasmInterpreterRuntime::ContinueExecution(' "$work/v8-symbols.log"
grep 'Snapshot::DefaultSnapshotBlob()' "$work/v8-symbols.log"
