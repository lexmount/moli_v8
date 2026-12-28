"""Generate the Actions matrix and check the complete rusty_v8 release set."""

import argparse
import hashlib
import json
from pathlib import Path

TARGETS = Path(__file__).with_name("targets.txt")


def matrix():
    configs = []
    for line in TARGETS.read_text().splitlines():
        target, runner, variant, *options = line.split()
        if options and (options != ["pa"] or variant != "ptrcomp"):
            raise ValueError(f"Unsupported release options for {target}: {options}")
        if variant not in ("ptrcomp", "default"):
            raise ValueError(f"Unknown variant {variant}")
        configs.append(dict(target=target, runner=runner, variant=variant, pa="pa" in options))
    if len({c["target"] for c in configs}) != len(configs):
        raise ValueError("Duplicate release target")
    return configs


def assets(config, *, thinlto=False):
    target = config["target"]
    suffix = "_ptrcomp" if config["variant"] == "ptrcomp" else ""
    stem = f"{suffix}_release_{target}"
    yield f"src_binding{stem}.rs"
    if thinlto:
        stem = f"{suffix}_release_llvm23_{target}"
    if target.endswith("-windows-msvc"):
        yield f"rusty_v8{stem}.lib.zst"
    else:
        yield f"librusty_v8{stem}.a.zst"


def verify(folder):
    engine = TARGETS.with_name("engine-tag").read_text().strip()
    thinlto = engine != TARGETS.with_name("release-tag").read_text().strip()
    expected = {name for config in matrix() for name in assets(config, thinlto=thinlto)}
    actual = {f.name for f in folder.iterdir() if f.is_file()}
    if expected != actual:
        raise SystemExit(f"Missing {expected - actual}, unexpected {actual - expected}")
    with (folder / "SHA256SUMS").open("w") as sums:
        for name in sorted(expected):
            if not (folder / name).stat().st_size:
                raise SystemExit(f"Empty asset {name}")
            with (folder / name).open("rb") as file:
                checksum = hashlib.file_digest(file, "sha256").hexdigest()
            print(f"{checksum}  {name}", file=sums)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--verify", type=Path)
    args = parser.parse_args()
    if args.verify:
        verify(args.verify)
    else:
        print(json.dumps({"include": matrix()}, separators=(",", ":")))
