"""Check the complete GN archive and package it with its generated Rust bindings."""


import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

from release import assets, matrix


def run(*args):
    return subprocess.check_output(args, encoding="utf-8", errors="replace").strip()


def llvm_version(command):
    version = run(command, "--version")
    match = re.search(r"version (\d+)\.", version)
    if not match:
        raise ValueError(f"Cannot identify LLVM version of {command}")
    return match[1]


def check_tools():
    rust = run(os.environ.get("RUSTC", "rustc"), "-vV")
    major = re.search(r"LLVM version: (\d+)\.", rust)[1]
    clang = Path(os.environ["MOLI_LLVM"]) / "bin" / "clang"
    for tool in (clang, "llvm-ar", "llvm-dis", "llvm-nm"):
        if llvm_version(tool) != major:
            raise ValueError(f"{tool} must match rustc's LLVM {major}")
    if major != "23":
        raise ValueError("This release packages LLVM 23 bitcode")
    return major


def validate_triple(target, triple):
    # Clang includes SDK versions and can omit the vendor in the triple.
    arch = target.split("-")[0]
    cpu = {"aarch64": r"(?:arm64|aarch64)", "armv7": r"(?:arm|thumb)v7\w*"}.get(arch, arch)
    system = {
        "unknown-linux-gnu": r"linux-gnu",
        "unknown-linux-gnueabihf": r"linux-gnueabihf",
        "apple-darwin": r"apple-(?:macosx|darwin)[.0-9]*",
        "apple-ios": r"apple-ios[.0-9]*",
        "apple-ios-sim": r"apple-ios[.0-9]*-simulator",
        "pc-windows-msvc": r"(?:pc-)?windows-msvc[.0-9]*",
        "linux-android": r"linux-android[0-9]*",
        "unknown-linux-ohos": r"linux-ohos",
    }[target.split("-", 1)[1]]
    if not re.fullmatch(rf"{cpu}-(?:unknown-)?{system}", triple):
        raise ValueError(f"Expected {target}, got LLVM triple {triple}")


def verify_archive(config, gn, library):
    target = config["target"]
    win = target.endswith("-windows-msvc")
    project = json.loads((gn / "project.json").read_text(encoding="utf-8"))
    bridge = project["targets"]["//:rusty_v8"]
    if "//v8:v8" not in bridge["deps"]:
        raise ValueError("The complete V8 engine must be a dependency of rusty_v8")

    # MSVC library members include the path. ELF and Mach-O use basenames.
    objects = [Path(name.replace("\\", "/")) for files in bridge["source_outputs"].values()
               for name in files if name.endswith((".o", ".obj"))]
    names = run("llvm-ar", "t", library).replace("\\", "/").splitlines()
    stems = {Path(name).stem for name in names}
    pa = "partition_alloc_thread_cache"
    if len(objects) != 13 + config["pa"] or (pa in stems) != config["pa"]:
        raise ValueError(f"Unexpected bridge objects for {target}: {objects}")
    if config["pa"] and not {"partition_root", "thread_cache"} <= stems:
        raise ValueError("Missing native PartitionAlloc implementation")
    if win and "allocator_shim_win_static" not in stems:
        raise ValueError("Missing static UCRT shim")

    for obj in objects:
        member = obj.as_posix() if win else obj.name
        if names.count(member) != 1:
            raise ValueError(f"Expected one {member} in {library}")
        actual = subprocess.check_output(["llvm-ar", "p", library, member])
        path = gn / obj
        if actual != path.read_bytes():
            raise ValueError(f"Incorrect archive member {member}")
        ir = run("llvm-dis", "-o", "-", path)
        triple = re.search(r'^target triple = "([^"]+)"', ir, re.M)[1]
        validate_triple(target, triple)
        if not re.search(r"^\^\d+ = module:", ir, re.M):
            raise ValueError(f"Missing ThinLTO summary in {obj}")
        symbols = run("llvm-nm", "-g", "--defined-only", "--format=posix", path)
        exports = {name for name, kind, *_ in map(str.split, symbols.splitlines())
                   if kind == "T" and re.fullmatch(r"_?[a-zA-Z][a-zA-Z0-9_]*", name)
                   and not name.startswith(("_Z", "__Z"))}
        if not exports:
            raise ValueError(f"No C exports in {obj}")
        if obj.stem == pa:
            prefix = "_" if "-apple-" in target else ""
            ops = ["enable", "next_purge_us", "periodic_purge", "purge_all"]
            if win:
                ops.extend(["alloc", "free"])
            expected = {f"{prefix}moli_v8_pa_{op}_v1" for op in ops}
            if expected != exports:
                raise ValueError(f"Incorrect PA exports: {expected ^ exports}")
        print(f"{member} {triple} {len(exports)} C exports")


def package(target, gn):
    config, = (entry for entry in matrix() if entry["target"] == target)
    lib = gn / "obj" / ("rusty_v8.lib" if target.endswith("-windows-msvc") else "librusty_v8.a")
    verify_archive(config, gn, lib)
    dest = Path("target/moli-" + target) / "dist"
    # Never upload leftovers from a previous variant or a failed package.
    # Build on the same filesystem and keep the last good output until ready.
    with tempfile.TemporaryDirectory(dir=dest.parent) as temp:
        stage = Path(temp) / "dist"
        stage.mkdir()
        write_package(config, gn, lib, stage)
        previous = Path(temp) / "previous"
        if dest.exists():
            dest.rename(previous)
        try:
            stage.rename(dest)
        except OSError:
            if previous.exists():
                previous.rename(dest)
            raise
    print(f"Prepared {dest}")


def write_package(config, gn, library, dest):
    binding, archive = assets(config)
    shutil.copyfile(gn / "src_binding.rs", dest / binding)
    if config["pa"]:
        with (dest / binding).open("ab") as file:
            file.write(b"\n// moli-v8: pa-thread-cache-v1\n")
    subprocess.run(["zstd", "-q", "--single-thread", "-19", "-f",
                    library, "-o", dest / archive], check=True)
    with (dest / "SHA256SUMS").open("w", encoding="utf-8", newline="\n") as sums:
        for name in (binding, archive):
            with (dest / name).open("rb") as f:
                print(hashlib.file_digest(f, "sha256").hexdigest(), name, sep="  ", file=sums)


if __name__ == "__main__":
    if sys.argv[1] == "--package":
        package(sys.argv[2], Path(sys.argv[3]))
    elif sys.argv[1] == "--check-tools":
        print(f"Using LLVM {check_tools()}")
    else:
        sys.exit("Expected --check-tools or --package TARGET GN_OUT")
