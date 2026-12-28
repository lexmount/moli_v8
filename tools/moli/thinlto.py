"""Replace the GN bridges and add missing PA objects to a verified V8 release."""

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


def run(*args, cwd=None):
    return subprocess.check_output(args, cwd=cwd, encoding="utf-8", errors="replace").strip()


def llvm_version(command):
    version = run(command, "--version")
    match = re.search(r"version (\d+)\.", version)
    if not match:
        raise ValueError(f"Cannot identify LLVM version of {command}")
    return match[1]


def check_tools():
    rust = run(os.environ.get("RUSTC", "rustc"), "-vV")
    major = re.search(r"LLVM version: (\d+)\.", rust)[1]
    clang = Path(os.environ.get("MOLI_BINDINGS_CLANG") or
                 Path(os.environ["CLANG_BASE_PATH"]) / "bin" / "clang")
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


def exports(path):
    # Restrict to C entry points. COFF reports C++ COMDATs as strong symbols.
    output = run("llvm-nm", "-g", "--defined-only", "--format=posix", path)
    return {
        name for name, kind, *_ in map(str.split, output.splitlines())
        if kind in "TDBRS" and re.fullmatch(r"_?[a-zA-Z][a-zA-Z0-9_]*", name)
        and not name.startswith(("_Z", "__Z"))
        # The x64 MSVC headers emit this selectany CRT fallback in native
        # COFF. It is not an entry point of the V8 binding.
        and not (path.suffix == ".obj" and name == "_Avx2WmemEnabledWeakValue")
    }


def remove_ios_pa(archive, names):
    # r7 has PA without the Apple shim. Changing the buildflags requires
    # replacing allocator_base and allocator_core too. Match their exact
    # contiguous block in both pinned slices. Darwin permits duplicates,
    # including time.o and cpu.o outside this block.
    first = names.index("check.o")
    end = names.index("empty.o", first) + 1
    old = names[first:end]
    digest = hashlib.sha256("\n".join(old).encode()).hexdigest()
    if digest != "596751f911cdd73d5669e0db51b43eac4d2359b45f427c39aef7165540255ec0":
        raise ValueError("Unexpected PA objects in the iOS engine")
    groups = {}
    for name in old:
        groups.setdefault(names[:first].count(name) + 1, []).append(name)
    for occurrence, group in groups.items():
        subprocess.run(["llvm-ar", "dN", str(occurrence), archive, *group], check=True)
    del names[first:end]


def rebuild(target, gn, out):
    config, = (entry for entry in matrix() if entry["target"] == target)
    compressed = "true" if config["variant"] == "ptrcomp" else "false"
    args = (gn / "args.gn").read_text(encoding="utf-8")
    if f"v8_enable_pointer_compression = {compressed}" not in args:
        raise ValueError(f"Wrong pointer compression mode for {target}")
    major = check_tools()
    win = target.endswith("-windows-msvc")
    library = "rusty_v8.lib" if win else "librusty_v8.a"
    native = out / "native" / library
    names = run("llvm-ar", "t", native).replace("\\", "/").splitlines()
    # GN already emitted the per-source paths with --ide=json. Human-readable
    # 'gn desc' output can also contain toolchain warnings on cross builds.
    project = json.loads((gn / "project.json").read_text(encoding="utf-8"))
    def object_files(label):
        outputs = project["targets"][label]["source_outputs"]
        return [name.replace("\\", "/") for files in outputs.values() for name in files
                if name.endswith((".o", ".obj"))]

    objects = object_files("//:rusty_v8")
    # The verified r7 engine has the allocator on macOS, iOS and glibc
    # x64/ARM64. Only add native objects to archives without a PA implementation.
    engine_pa = target.endswith(("-unknown-linux-gnu", "-apple-darwin", "-apple-ios", "-apple-ios-sim"))
    if ("partition_root.o" in names) != engine_pa or ("thread_cache.o" in names) != engine_pa:
        raise ValueError("Unexpected PartitionAlloc contents in the pinned engine")
    extra = []
    ios = "-apple-ios" in target
    if not engine_pa or ios:
        parts = ["allocator_base", "allocator_core"]
        if config["allocator"] == "shim":
            parts.append("allocator_shim")
        for part in parts:
            extra.extend(object_files("//third_party/partition_alloc/src/partition_alloc:" + part))
        if not any(Path(obj).stem == "thread_cache" for obj in extra):
            raise ValueError("No native thread cache implementation")

    pa = "obj/rusty_v8/partition_alloc_thread_cache.obj" if win else "partition_alloc_thread_cache.o"
    members = objects if win else [Path(obj).name for obj in objects]
    if pa not in members:
        raise ValueError("Missing PartitionAlloc thread cache bridge")
    missing = [name for name in members if names.count(name) != int(name != pa)]
    if len(members) != 14 or len(set(members)) != len(members) or missing:
        raise ValueError(f"Unexpected GN objects {members}, incorrect archive entries: {missing}")
    subprocess.run([os.environ.get("NINJA", "ninja"), "-C", gn, "-j",
                    os.environ.get("NUM_JOBS", "4"), *objects, *extra], check=True)
    with tempfile.TemporaryDirectory(dir=out) as tmp:
        archive = Path(tmp) / library
        shutil.copyfile(native, archive)
        if ios:
            remove_ios_pa(archive, names)
        for name, obj in zip(members, objects):
            path = gn / obj
            ir = run("llvm-dis", "-o", "-", path)
            triple = re.search(r'^target triple = "([^"]+)"', ir, re.M)[1]
            validate_triple(target, triple)
            if not re.search(r"^\^\d+ = module:", ir, re.M):
                raise ValueError(f"Missing ThinLTO summary in {obj}")
            if name == pa:
                prefix = "_" if "-apple-" in target else ""
                before = {f"{prefix}moli_v8_pa_{op}_v1" for op in
                          ("enable", "next_purge_us", "periodic_purge", "purge_all")}
                if win or ios or config["allocator"] == "private":
                    before.update(f"{prefix}moli_v8_pa_{op}_v1" for op in ("alloc", "free"))
                names.append(name)
            else:
                old = Path(tmp) / Path(name).name
                old.write_bytes(subprocess.check_output(["llvm-ar", "p", native, name]))
                before = exports(old)
            after = exports(path)
            if before != after or not before:
                raise ValueError(f"Changed C exports in {name}: {before ^ after}")
            print(f"{name} {triple} {len(after)} C exports")
        # llvm-ar matches full paths in COFF archives, then writes basenames.
        subprocess.run(["llvm-ar", "rcsDP" if win else "rcsD", archive, *objects],
                       cwd=gn, check=True)
        expected = [Path(x).name if x in members else x for x in names]
        if extra:
            # Prefix native members so names like check.o cannot replace
            # unrelated objects already present in the verified engine.
            files = []
            for obj in extra:
                path = Path(tmp) / ("moli_pa_" + Path(obj).name)
                if path.name in expected:
                    raise ValueError(f"Duplicate PA member {path.name}")
                shutil.copyfile(gn / obj, path)
                files.append(path.name)
                expected.append(path.name)
            subprocess.run(["llvm-ar", "qsD", archive, *files], cwd=tmp, check=True)
        if run("llvm-ar", "t", archive).replace("\\", "/").splitlines() != expected:
            raise ValueError("Archive membership or order changed")
        for obj in objects:
            actual = subprocess.check_output(["llvm-ar", "p", archive, Path(obj).name])
            if actual != (gn / obj).read_bytes():
                raise ValueError(f"Incorrect archive member {obj}")
        archive.replace(out / library)
    print(f"Prepared {target} with {len(objects)} LLVM {major} ThinLTO objects")


def package(target, messages):
    config, = (entry for entry in matrix() if entry["target"] == target)
    runs = [json.loads(line) for line in messages.read_text(encoding="utf-8").splitlines()]
    out, = (Path(item["out_dir"]) for item in runs
            if item.get("reason") == "build-script-executed"
            and (Path(item["out_dir"]) / "native").is_dir())
    dest = Path("target/thinlto") / target / "dist"
    # Never upload leftovers from a previous variant or a failed package.
    # Build on the same filesystem and keep the last good output until ready.
    with tempfile.TemporaryDirectory(dir=dest.parent) as temp:
        stage = Path(temp) / "dist"
        stage.mkdir()
        write_package(config, out, stage)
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


def write_package(config, out, dest):
    binding, archive = assets(config, thinlto=True)
    library = "rusty_v8.lib" if config["target"].endswith("-windows-msvc") else "librusty_v8.a"
    shutil.copyfile(out / "src_binding.rs", dest / binding)
    marker = f"// moli-v8: pa-thread-cache-v1 {config['allocator']}"
    with (dest / binding).open("ab") as f:
        f.write(f"\n{marker}\n".encode())
    subprocess.run(["zstd", "-q", "--single-thread", "-19", "-f",
                    out / library, "-o", dest / archive], check=True)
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
        rebuild(sys.argv[1], Path(sys.argv[2]).resolve(), Path(sys.argv[3]).resolve())
