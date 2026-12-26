#!/usr/bin/env python3
"""Cross-build Queen and Council for Linux and macOS on Windows, from ../windows/bots_src/rust, or in the source archive
from ../rust.

Needs a Rust toolchain with the three targets and Zig, whose C compiler links. Both can sit in folders of their own:

    set RUSTUP_HOME and CARGO_HOME, then
    python -B build_unix_bots.py --zig <zig.exe> --toolchain 1.100.1-x86_64-pc-windows-gnu --out <new folder>
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from check_program import check_program  # noqa: E402
from names import KIT_TOOLS, SOURCE_ARCHIVE  # noqa: E402

BOTS = ("queen", "council")
# Of each program: its name and the strings of src/main.rs that differ.
if SOURCE_ARCHIVE:
    RUST_TREE = HERE.parent / "rust"
    PROGRAMS = {exe.removesuffix(".exe"): spec["replacements"] for exe, spec in
                json.loads((HERE.parent / "inputs.json").read_text(encoding="utf-8"))["bots"].items()}
else:
    sys.path.append(str(KIT_TOOLS))
    from build_persistent_bots import BUILD_SPECS, RUST_TREE
    PROGRAMS = {exe.removesuffix(".exe"): replacements for _, _, exe, replacements in BUILD_SPECS}
PROGRAMS = {name: PROGRAMS[name] for name in BOTS}

# Folder in the kit: (Rust target, Zig target). The Zig target names the oldest glibc or macOS that will do.
TARGETS = {
    "linux-x86_64": ("x86_64-unknown-linux-gnu", "x86_64-linux-gnu.2.17"),
    "macos-arm64": ("aarch64-apple-darwin", "aarch64-macos.11.0"),
    "macos-x86_64": ("x86_64-apple-darwin", "x86_64-macos.11.0"),
}


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def tree_files(tree: Path) -> dict[str, Path]:
    found = {p.relative_to(tree).as_posix(): p for p in tree.rglob("*") if p.is_file()}
    return {n: found[n] for n in sorted(found) if n.split("/")[0] != "target"}


def tree_sha256(tree: Path) -> str:
    """One hash for the names and bytes of the Rust tree."""
    return hashlib.sha256("".join(f"{sha256_file(p)}  {n}\n" for n, p in tree_files(tree).items()).encode()).hexdigest()


def copy_rust_tree(tree: Path, dest: Path) -> None:
    for name, path in tree_files(tree).items():
        (dest / name).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(path, dest / name)


def patch_main_rs(path: Path, replacements: list) -> None:
    text = path.read_text(encoding="utf-8")
    for old, new in replacements:
        if text.count(old) != 1:
            raise RuntimeError(f"{path}: expected one match for {old!r}")
        text = text.replace(old, new)
    path.write_text(text, encoding="utf-8", newline="\n")


def use_steady_atan2(src: Path) -> None:
    """Direction ties hang on the last bit of atan2, which differs between systems."""
    path = src / "sim/src/hex.rs"
    text = path.read_text(encoding="utf-8")
    if text.count(".atan2(") != 2:  # the angle between two hexes and the line between them; both fill tables
        raise RuntimeError(f"{path}: expected two calls of atan2")
    text = text.replace(".atan2(", ".steady_atan2(") + (HERE / "steady_atan2.rs").read_text(encoding="utf-8")
    path.write_text(text, encoding="utf-8", newline="\n")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--zig", type=Path, required=True)
    parser.add_argument("--toolchain", required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--tree", type=Path, default=RUST_TREE)
    parser.add_argument("--jobs", type=int, default=2)
    args = parser.parse_args()
    out = args.out.resolve()
    if out.exists():
        raise FileExistsError(f"Refusing to build over {out}; name a new --out")
    out.mkdir(parents=True)
    source = tree_sha256(args.tree)
    receipt = {"source_sha256": source, "toolchain": args.toolchain, "programs": {}}
    receipt["zig"] = subprocess.run([str(args.zig), "version"], capture_output=True, text=True, check=True).stdout.strip()

    env = {k: v for k, v in os.environ.items() if k not in ("RUSTFLAGS", "CARGO_TARGET_DIR")}
    src = out / "src"
    flags = [f"--remap-path-prefix={src}=bots", f"--remap-path-prefix={Path(os.environ['RUSTUP_HOME'])}=rust"]
    env.update(CARGO_ENCODED_RUSTFLAGS="\x1f".join(flags), CARGO_BUILD_JOBS=str(args.jobs), MACOSX_DEPLOYMENT_TARGET="11.0",
               ZIG_GLOBAL_CACHE_DIR=str(out / "zig-cache"), ZIG_LOCAL_CACHE_DIR=str(out / "zig-cache"))
    command = ["cargo", f"+{args.toolchain}", "build", "--release", "--offline"]
    for folder, (rust_target, zig_target) in TARGETS.items():
        linker = out / f"link-{folder}.cmd"
        strip = " -s" if folder.startswith("linux") else ""
        linker.write_text(f'@"{args.zig.resolve()}" cc -target {zig_target}{strip} %*\n', encoding="utf-8")
        env[f"CARGO_TARGET_{rust_target.upper().replace('-', '_')}_LINKER"] = str(linker)
        command += ["--target", rust_target]

    # The programs differ only in main.rs, so the other crates are built once.
    copy_rust_tree(args.tree, src)
    use_steady_atan2(src)
    main_rs = (src / "src/main.rs").read_bytes()
    for name, replacements in PROGRAMS.items():
        (src / "src/main.rs").write_bytes(main_rs)
        patch_main_rs(src / "src/main.rs", replacements)
        subprocess.run(command, cwd=src, env=env, check=True)
        for folder, (rust_target, _) in TARGETS.items():
            dest = out / "bots" / folder / name
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(src / "target" / rust_target / "release/bot-turn", dest)
            if f"{name.capitalize()} v".encode() not in dest.read_bytes():
                raise RuntimeError(f"{dest} is not {name}")
            receipt["programs"][f"{folder}/{name}"] = {
                "sha256": sha256_file(dest), "bytes": dest.stat().st_size, "format": check_program(dest, folder)}
            print(folder, name, receipt["programs"][f"{folder}/{name}"], flush=True)
    if tree_sha256(args.tree) != source:
        raise RuntimeError(f"{args.tree} changed during the build")
    (out / "receipt.json").write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
