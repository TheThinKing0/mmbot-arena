#!/usr/bin/env python3
"""Make the .tar.gz for macOS and Linux from a staged Windows kit and the bot programs of build_unix_bots.py.

Three classes of the kit's JAR are compiled again: LeagueSeat accepts the Linux and macOS programs, UnifiedNativeBot
looks for programs without .exe, and GameLogCapture saves in the installed folder. Everything else is the kit's.
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import io
import json
import os
import re
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from build_unix_bots import BOTS, TARGETS, RUST_TREE, tree_sha256  # noqa: E402
from check_program import check_program  # noqa: E402
from names import ARCHIVE, ARCHIVE_ROOT, JAR, KIT_TOOLS, SOURCE_ARCHIVE, fill, product  # noqa: E402

SCRIPTS = ("install.sh", "play.sh", "common.sh")
PACKAGE = "megamek/client/bot/princess/"
CLASSES = ("LeagueSeat", "UnifiedNativeBot", "GameLogCapture")
WINDOWS_LICENCES = {"gcc-runtime-exception.txt", "mingw-w64-runtime-12.txt", "winpthreads-12.txt"}
# Approximate .tar.gz sizes in MiB. GitHub does not announce a size.
DOWNLOAD_MB = {
    "8780a2d67bca66c4dde64255a7fc6b241eb67795": 541,
    "09e533ba8696a7ab031ae510250f4f455b52d620": 541,
    "611d880e2cca14405c64be92f08261b85564150e": 541,
}


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def replace(text: str, old: str, new: str) -> str:
    if text.count(old) != 1:
        raise ValueError(f"expected one match, found {text.count(old)}: {old}")
    return text.replace(old, new)


def unix_sources(src: Path, windows_pins: dict[str, str], pins: dict[str, list[str]]) -> None:
    seat = (src / PACKAGE / "LeagueSeat.java").read_text(encoding="utf-8")
    seat = replace(seat, "Map<String, String> VERIFIED_EXE_SHA256", "Map<String, Set<String>> VERIFIED_EXE_SHA256")
    for bot in BOTS:
        accepted = ",\n                ".join(f'"{sha}"' for sha in pins[bot])
        seat = replace(seat, f'"{windows_pins[bot + ".exe"]}"', f"Set.of(\n                {accepted})")
    seat = replace(seat, "String expected = VERIFIED_EXE_SHA256", "Set<String> expected = VERIFIED_EXE_SHA256")
    seat = replace(seat, "!expected.equalsIgnoreCase(actual)", "!expected.contains(actual)")
    (src / PACKAGE / "LeagueSeat.java").write_text(seat, encoding="utf-8", newline="\n")

    path = src / PACKAGE / "UnifiedNativeBot.java"
    bot = path.read_text(encoding="utf-8")
    for name in BOTS:
        if bot.count(f'{name}.exe"') != 2:
            raise ValueError(f"expected two candidates for {name}")
        bot = bot.replace(f'{name}.exe"', f'{name}"')
    path.write_text(bot, encoding="utf-8", newline="\n")

    path = src / PACKAGE / "GameLogCapture.java"
    log = path.read_text(encoding="utf-8")
    log = replace(log, 'System.getenv("LOCALAPPDATA")', 'System.getProperty("megamek.gamelog.home")')
    log = replace(log, "Windows local application data is unavailable.", "The Game Log folder is not set.")
    log = replace(log, "Expected a local Windows application-data folder.", "The Game Log folder must be absolute.")
    log = replace(log, "Windows local application data is redirected to a network path.", "The Game Log folder is on a network path.")
    log = replace(log, "Windows local Game log storage is unavailable.", "The Game Log folder is unavailable.")
    log = replace(log, f'Path kit = root.resolve("{product.NAME}");', "Path kit = root;")
    path.write_text(log, encoding="utf-8", newline="\n")


def java_sources(scratch: Path, windows_pins: dict[str, str]) -> Path:
    """The three classes as the Windows kit has them."""
    if SOURCE_ARCHIVE:
        source = HERE.parent / "java"
    else:
        sys.path.append(str(KIT_TOOLS))
        import stage_unified
        source = stage_unified.generate_sources(scratch, stage_unified.DEFAULT_CORE_SRC, windows_pins)
    out = scratch / "unix-src"
    (out / PACKAGE).mkdir(parents=True)
    for name in CLASSES:
        text = (source / PACKAGE / f"{name}.java").read_text(encoding="utf-8")
        if name == "LeagueSeat":
            for bot in BOTS:
                text, n = re.subn(rf'("{bot}", )"[0-9a-f]{{64}}"', rf'\1"{windows_pins[bot + ".exe"]}"', text)
                if n != 1:
                    raise ValueError(f"LeagueSeat: expected one pin for {bot}")
        (out / PACKAGE / f"{name}.java").write_text(text, encoding="utf-8", newline="\n")
    return out


def compile_java(java_home: Path, classpath: str, out: Path, files: list[Path]) -> dict[str, bytes]:
    out.mkdir()
    subprocess.run([str(java_home / "bin/javac"), "-J-XX:ActiveProcessorCount=1", "-J-Xmx2g", "-proc:none", "--release", "21",
                    "-encoding", "UTF-8", "-cp", classpath, "-d", str(out), *map(str, files)], check=True)
    return {p.relative_to(out).as_posix(): p.read_bytes() for p in sorted(out.rglob("*.class"))}


def build_jar(kit: Path, manifest: dict, pins: dict[str, list[str]], java_home: Path, scratch: Path) -> bytes:
    kit_jar = kit / manifest["jar"]
    if sha256(kit_jar.read_bytes()) != manifest["jar_sha256"]:
        raise ValueError("the kit's JAR is not its manifest's")
    windows_pins = {n.removeprefix("bots/"): s for n, s in manifest["bots"].items()}
    src = java_sources(scratch, windows_pins)
    files = [src / PACKAGE / f"{name}.java" for name in CLASSES]
    classpath = os.pathsep.join([str(kit_jar), *(str(kit / "lib" / d["name"]) for d in manifest["dependencies"])])

    # The untouched sources must give exactly the kit's classes, else they are not the sources of this kit.
    with ZipFile(kit_jar) as jar:
        for name, data in compile_java(java_home, classpath, scratch / "same", files).items():
            if jar.read(name) != data:
                raise ValueError(f"{name} of the kit was not made from the present sources")
    unix_sources(src, windows_pins, pins)
    classes = compile_java(java_home, classpath, scratch / "classes", files)
    ours = tuple(f"{PACKAGE}{name}" for name in CLASSES)
    buffer = io.BytesIO()
    with ZipFile(kit_jar) as old, ZipFile(buffer, "w", ZIP_DEFLATED) as new:
        for info in old.infolist():
            if not (info.filename.endswith(".class") and info.filename.removesuffix(".class").split("$")[0] in ours):
                new.writestr(info, old.read(info.filename))
        for name, data in classes.items():
            new.writestr(name, data)
    return buffer.getvalue()


def notices(kit: Path) -> bytes:
    text = (kit / "THIRD-PARTY-NOTICES.txt").read_text(encoding="utf-8")
    text = replace(text, "queen.exe and council.exe contain", "queen and council contain")
    start = text.index("GCC 14.2.0 support library")
    if "winpthreads" not in text[start:] or text.count("\n----", start):
        raise ValueError("unexpected end of THIRD-PARTY-NOTICES.txt")
    return (text[:start] + """LLVM libunwind and Zig compiler_rt, from Zig 0.17.1 (https://ziglang.org/)
    Apache-2.0 with LLVM exceptions; MIT
    Text: licenses/llvm-libunwind.txt and licenses/zig-0.17.1.txt
""").encode()


def readme(kit_manifest: dict, game_data: dict) -> bytes:
    """README.txt with the sections that are the same as in the Windows README."""
    if SOURCE_ARCHIVE:
        kit = (HERE.parent / "package/README.txt").read_text(encoding="utf-8")
    else:
        from build_release_zip import readme as kit_readme
        kit = kit_readme(kit_manifest).decode("utf-8").replace("\r\n", "\n")

    def between(start: str, end: str) -> str:
        if kit.count(start) != 1 or kit.count(end) != 1:
            raise ValueError(f"Windows README: no section from {start!r} to {end!r}")
        return kit[kit.index(start) + len(start):kit.index(end)].strip("\n") + "\n"

    text = fill((HERE / "README.txt").read_text(encoding="utf-8"))
    for name, part in {
        "@INTRO@\n": between(re.match(r".* for Windows\n=+\n", kit)[0], "You need\n--------\n"),
        "@GAME_LOG@\n": replace(between("Game Log (optional)\n-------------------\n", "Licenses and source\n"),
                               f"{product.PLAY} -NoGameLog", "play.sh --no-game-log"),
        "@DOWNLOAD_MB@": str(game_data["download_mb"]),
        "@UNPACKED_MB@": str(game_data["bytes"] >> 20),
    }.items():
        text = replace(text, name, part)
    if hit := re.search(r"@\w+@|Windows|\.cmd|\.exe|%\w+%", text):
        raise ValueError(f"README.txt contains {hit.group()}")
    return text.encode()


def scan(entries: dict[str, bytes]) -> None:
    """Look for private strings with the Windows kit's patterns."""
    if SOURCE_ARCHIVE:
        return


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kit", type=Path, required=True, help="staged Windows kit")
    parser.add_argument("--bots", type=Path, required=True, help="output folder of build_unix_bots.py")
    parser.add_argument("--zig", type=Path, required=True, help="Zig's folder, for its licences")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--java-home", type=Path, required=True, help="JDK 21; the one the kit was made with")
    parser.add_argument("--windows-test", action="store_true",
                        help="also accept the kit's Windows programs, to test the JAR on Windows; not for release")
    args = parser.parse_args()
    kit, out = args.kit.resolve(strict=True), args.out.resolve()
    manifest = json.loads((kit / "manifest.json").read_text(encoding="utf-8"))
    receipt = json.loads((args.bots / "receipt.json").read_text(encoding="utf-8"))

    if manifest["version"] != product.VERSION or receipt["source_sha256"] != tree_sha256(RUST_TREE):
        raise ValueError("kit version or Unix bot sources differ from this release")
    entries: dict[str, bytes] = {}
    pins: dict[str, list[str]] = {bot: [] for bot in BOTS}
    for folder in TARGETS:
        for bot in BOTS:
            path = args.bots / "bots" / folder / bot
            check_program(path, folder)
            data = path.read_bytes()
            if sha256(data) != receipt["programs"][f"{folder}/{bot}"]["sha256"]:
                raise ValueError(f"{path} is not the built program")
            entries[f"bots/{folder}/{bot}"] = data
            pins[bot].append(sha256(data))
    if args.windows_test:
        for bot in BOTS:
            pins[bot].append(manifest["bots"][f"bots/{bot}.exe"])

    out.mkdir(parents=True)
    with tempfile.TemporaryDirectory(dir=out) as tmp:
        entries[JAR] = build_jar(kit, manifest, pins, args.java_home, Path(tmp))
    for dep in manifest["dependencies"]:
        entries[f"lib/{dep['name']}"] = data = (kit / "lib" / dep["name"]).read_bytes()
        if sha256(data) != dep["sha256"]:
            raise ValueError(f"{dep['name']} is not the pinned library")
    for path in sorted((kit / "Runtime/mmconf").rglob("*")):
        if path.is_file():
            entries[path.relative_to(kit).as_posix()] = path.read_bytes()
    for path in sorted((kit / "licenses").iterdir()):
        if path.name not in WINDOWS_LICENCES:
            entries[f"licenses/{path.name}"] = path.read_bytes()
    entries["licenses/llvm-libunwind.txt"] = (args.zig / "lib/libunwind/LICENSE.TXT").read_bytes()
    entries["licenses/zig-0.17.1.txt"] = (args.zig / "LICENSE").read_bytes()
    for name in ("LICENSE-GPLv3.txt", "LIBRARIES.md", "BOT_SUPPORT.md"):
        entries[name] = (kit / name).read_bytes()
    entries["THIRD-PARTY-NOTICES.txt"] = notices(kit)
    for name in SCRIPTS:
        entries[name] = fill((HERE / name).read_text(encoding="utf-8")).encode()

    game_data = manifest["game_data"]
    unix_manifest = {
        "version": manifest["version"],
        "files": {name: sha256(data) for name, data in sorted(entries.items())},
        "game_data": {
            "commit": game_data["commit"], "download_mb": DOWNLOAD_MB[game_data["commit"]],
            "files": game_data["files"], "bytes": game_data["bytes"],
            "sha256": {f"data/{name}": sha for name, sha in game_data["sha256"].items()},
        },
    }
    entries["README.txt"] = readme(manifest, unix_manifest["game_data"])
    entries["manifest.json"] = (json.dumps(unix_manifest, indent=2, ensure_ascii=False) + "\n").encode()
    scan(entries)

    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w", format=tarfile.USTAR_FORMAT) as tar:
        for name, data in sorted(entries.items()):
            info = tarfile.TarInfo(f"{ARCHIVE_ROOT}/{name}")
            info.size, info.mtime = len(data), 1797811200
            info.mode = 0o755 if name in ("install.sh", "play.sh") or name.startswith("bots/") else 0o644
            tar.addfile(info, io.BytesIO(data))
    (out / ARCHIVE).write_bytes(gzip.compress(buffer.getvalue(), 9, mtime=0))
    digest = sha256((out / ARCHIVE).read_bytes())
    (out / "SHA256SUMS-unix.txt").write_text(f"{digest}  {ARCHIVE}\n", encoding="ascii", newline="\n")
    print(json.dumps({"archive": str(out / ARCHIVE), "sha256": digest, "bytes": (out / ARCHIVE).stat().st_size,
                      "files": len(entries), "jar_sha256": sha256(entries[JAR]),
                      "windows_test": args.windows_test}, indent=2))


if __name__ == "__main__":
    main()
