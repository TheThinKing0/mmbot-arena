#!/usr/bin/env python3
"""Build the Windows package from this source archive. Offline, Python standard library only.

    python build.py --core <patched MegaMek checkout> --libs <folder with the library JARs> --jdk <JDK 21> --out <new folder>

SOURCE.md explains how to obtain the inputs.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

HERE = Path(__file__).resolve().parent
SEAT = "megamek/client/bot/princess/LeagueSeat.java"
CARGO_BIN = "bot-turn.exe"


def require(ok, why):
    if not ok:
        raise SystemExit("build: " + why)


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def files(root: Path) -> dict[str, Path]:
    return {p.relative_to(root).as_posix(): p for p in sorted(root.rglob("*")) if p.is_file()}


def jar_members(path: Path) -> dict[str, bytes]:
    with ZipFile(path) as jar:
        names = [i.filename for i in jar.infolist() if not i.is_dir()]
        require(len(names) == len(set(names)), f"duplicate entry in {path}")
        return {n: jar.read(n) for n in names}


def core_member_hash(name: str, data: bytes) -> str:
    """SHA-256 of a member. The manifest's build date does not count."""
    if name == "META-INF/MANIFEST.MF":
        data = re.sub(rb"(?m)^Build-Date: .*\r?\n", b"", data)
    return sha256(data)


def build_bot(spec: dict, role: str, work: Path, cargo: str, jobs: int) -> bytes:
    src = work / "rust" / role
    shutil.copytree(HERE / "rust", src)
    main = src / "src/main.rs"
    text = main.read_text(encoding="utf-8")
    for old, new in spec["replacements"]:
        require(text.count(old) == 1, f"{role}: expected one match for {old!r}")
        text = text.replace(old, new)
    main.write_text(text, encoding="utf-8", newline="\n")
    env = dict(os.environ, CARGO_BUILD_JOBS=str(jobs), CARGO_NET_OFFLINE="true")
    env.pop("CARGO_TARGET_DIR", None)
    subprocess.run([cargo, "build", "--release", "--offline"], cwd=src, env=env, check=True)
    exe = src / "target/release" / CARGO_BIN
    identity = subprocess.run([str(exe), "--identity"], capture_output=True, text=True, check=True).stdout.strip()
    require(identity == spec["identity"], f"{role}: unexpected identity {identity!r}")
    return exe.read_bytes()


def javac(jdk: Path, folder: Path, sources: Path, classpath: list[Path]) -> dict[str, Path]:
    out = folder / "classes"
    out.mkdir(parents=True)
    args = folder / "sources.args"
    args.write_text("\n".join('"' + p.as_posix() + '"' for p in files(sources).values() if p.suffix == ".java"), encoding="utf-8")
    subprocess.run([str(jdk / "bin/javac.exe"), "-J-XX:ActiveProcessorCount=2", "-proc:none", "--release", "21",
                    "-encoding", "UTF-8", "-cp", os.pathsep.join(map(str, classpath)), "-d", str(out),
                    "@" + str(args)], check=True)
    return files(out)


def layer(base: Path, classes: dict[str, Path], out: Path) -> None:
    """MegaMek's JAR plus the compiled classes; every class of a recompiled source file comes from the new build."""
    units = {n.removesuffix(".class").split("$")[0] for n in classes}
    with ZipFile(base) as old, ZipFile(out, "w", ZIP_DEFLATED) as new:
        for info in old.infolist():
            name = info.filename
            stale = name.endswith(".class") and name.removesuffix(".class").split("$")[0] in units
            if name not in classes and not stale:
                new.writestr(info, old.read(name))
        for name, path in classes.items():
            new.write(path, name)


def repin(text: str, pins: dict[str, str]) -> str:
    for wire, sha in pins.items():
        text, count = re.subn(rf'("{wire}", ")[0-9a-f]{{64}}(")', rf"\g<1>{sha}\g<2>", text)
        require(count == 1, f"LeagueSeat.java: expected one digest for {wire}")
    return text


def build(args, inputs: dict) -> None:
    core_jar = args.core / "megamek/build/libs/MegaMek.jar"
    require(core_jar.is_file(), f"missing {core_jar}: run the Gradle step of SOURCE.md first")
    libs = [args.libs / name for name in inputs["libraries"]]
    for lib in libs:
        require(lib.is_file(), f"missing library {lib.name}")
        if sha256(lib.read_bytes()) != inputs["libraries"][lib.name]:
            require(args.allow_differences, f"library {lib.name} is not the pinned file")
    actual = {n: core_member_hash(n, d) for n, d in jar_members(core_jar).items()}
    changed = sorted(n for n in actual.keys() | inputs["core_members"].keys()
                     if actual.get(n) != inputs["core_members"].get(n))
    print(f"MegaMek.jar: {len(actual)} members, {len(changed)} different from the original build", flush=True)
    require(not changed or args.allow_differences, "MegaMek.jar differs (use --allow-differences for your own "
            "changes): " + ", ".join(changed[:10]))

    work, kit = args.out / "build", args.out / "package"
    (kit / "bots").mkdir(parents=True)
    pins, bots = {}, {}
    for exe, spec in inputs["bots"].items():
        data = build_bot(spec, exe.removesuffix(".exe"), work, args.cargo, args.jobs)
        (kit / "bots" / exe).write_bytes(data)
        pins[spec["wire_role"]] = bots["bots/" + exe] = sha256(data)
        print(exe, bots["bots/" + exe], flush=True)

    src = work / "java"
    shutil.copytree(HERE / "java", src)
    seat = src / SEAT
    seat.write_text(repin(seat.read_text(encoding="utf-8"), pins), encoding="utf-8", newline="\n")
    classes = javac(args.jdk, work / "javac", src, [core_jar, *libs])
    classes |= {n: p for n, p in files(src).items() if p.suffix != ".java"}
    jar = kit / inputs["jar"]
    layer(core_jar, classes, jar)

    (kit / "lib").mkdir()
    for lib in libs:
        shutil.copyfile(lib, kit / "lib" / lib.name)
    for name, path in files(HERE / "package").items():
        (kit / name).parent.mkdir(exist_ok=True)
        shutil.copyfile(path, kit / name)
    for name in inputs["runtime_config"]:
        target = kit / "Runtime" / name
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(args.core / "megamek" / name, target)
    manifest = {"capabilities": inputs["capabilities"], "version": inputs["release"], "jar": jar.name, "jar_sha256": sha256(jar.read_bytes()), "bots": bots,
                "dependencies": [{"name": n, "sha256": sha256((args.libs / n).read_bytes())}
                                 for n in inputs["libraries"]],
                "game_data": inputs["game_data"]}
    (kit / "manifest.json").write_text(json.dumps(manifest, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print("Built", kit)


def main() -> None:
    folder = lambda text: Path(text).resolve()
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--core", type=folder, required=True)
    parser.add_argument("--out", type=folder, required=True)
    parser.add_argument("--libs", type=folder, required=True)
    parser.add_argument("--jdk", type=folder, required=True)
    parser.add_argument("--cargo", default="cargo")
    parser.add_argument("--jobs", type=int, default=2)
    parser.add_argument("--allow-differences", action="store_true", help="accept your own MegaMek.jar or libraries")
    args = parser.parse_args()
    require(not args.out.exists(), f"{args.out} exists; name a new folder")
    inputs = json.loads((HERE / "inputs.json").read_text(encoding="utf-8"))
    build(args, inputs)


if __name__ == "__main__":
    main()
