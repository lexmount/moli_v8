"""GN cc_wrapper for a single mixed native and ThinLTO build."""

import os
import subprocess
import sys

bridge, compiler, *args = sys.argv[1:]
# Clang uses "-o obj/..." and clang-cl uses "/Foobj/...". Leave the
# compiler for V8, PartitionAlloc and all host tools untouched.
if any(arg.replace("\\", "/").removeprefix("/Fo").startswith("obj/rusty_v8/")
       and arg.endswith((".o", ".obj")) for arg in args):
    compiler = bridge
    args.append("-Wno-unknown-warning-option")

if os.name == "nt":
    sys.exit(subprocess.call([compiler, *args]))
os.execvp(compiler, [compiler, *args])
