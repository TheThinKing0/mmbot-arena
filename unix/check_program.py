"""Check a Linux or macOS bot program by its headers: processor, system version, libraries, and on macOS the signature."""

from __future__ import annotations

import hashlib
import re
import struct
import sys
from pathlib import Path


def _elf(data: bytes) -> dict:
    if data[:6] != b"\x7fELF\x02\x01" or struct.unpack_from("<H", data, 18)[0] != 62:
        raise ValueError("not a 64-bit x86 ELF program")
    versions = {tuple(int(n) for n in v.split(b".")) for v in re.findall(rb"GLIBC_(2(?:\.\d+)+)", data)}
    newest = max(versions)
    if newest > (2, 17):
        raise ValueError(f"needs glibc {newest}")
    return {"kind": "ELF x86_64", "glibc": ".".join(map(str, newest))}


def _macho(data: bytes, cpu: int) -> dict:
    magic, cputype, _, filetype, ncmds = struct.unpack_from("<5I", data, 0)
    if magic != 0xFEEDFACF or cputype != cpu or filetype != 2:
        raise ValueError("not a Mach-O program for this processor")
    at, libraries, minimum, signature = 32, [], None, None
    for _ in range(ncmds):
        cmd, size = struct.unpack_from("<2I", data, at)
        if cmd in (0xC, 0x80000018):
            start = at + struct.unpack_from("<I", data, at + 8)[0]
            libraries.append(data[start:data.index(b"\0", start)].decode())
        elif cmd == 0x32:
            v = struct.unpack_from("<I", data, at + 12)[0]
            minimum = f"{v >> 16}.{v >> 8 & 255}"
        elif cmd == 0x24:
            v = struct.unpack_from("<I", data, at + 8)[0]
            minimum = f"{v >> 16}.{v >> 8 & 255}"
        elif cmd == 0x1D:
            signature = struct.unpack_from("<2I", data, at + 8)
        at += size
    return {"kind": "Mach-O", "macos": minimum, "libraries": libraries,
            "signature": _signature(data, *signature) if signature else None}


def _signature(data: bytes, offset: int, size: int) -> str:
    """Recompute the page hashes of the code directory; Apple silicon runs nothing whose hashes are wrong."""
    blob = data[offset:offset + size]
    magic, _, count = struct.unpack_from(">3I", blob, 0)
    if magic != 0xFADE0CC0:
        raise ValueError("broken signature")
    for i in range(count):
        kind, start = struct.unpack_from(">2I", blob, 12 + 8 * i)
        if kind != 0:
            continue
        cd = blob[start:]
        magic, _, _, flags, hashes, _, _, slots, limit = struct.unpack_from(">9I", cd, 0)
        hash_size, hash_type, _, page_log = struct.unpack_from("4B", cd, 36)
        if magic != 0xFADE0C02 or hash_type != 2 or limit != offset:
            raise ValueError("unexpected code directory")
        page = 1 << page_log
        for n in range(slots):
            want = cd[hashes + n * hash_size:hashes + (n + 1) * hash_size]
            if hashlib.sha256(data[n * page:min((n + 1) * page, limit)]).digest() != want:
                raise ValueError(f"signature does not match page {n}")
        if slots != -(-limit // page):
            raise ValueError("signature does not cover the program")
        return f"{'ad hoc' if flags & 2 else 'signed'}, {slots} pages match"
    raise ValueError("no code directory")


def check_program(path: Path, folder: str) -> dict:
    data = path.read_bytes()
    if re.search(rb"[Uu]sers[\\/]\w+", data):
        raise ValueError(f"{path} holds a private path")
    if folder == "linux-x86_64":
        return _elf(data)
    found = _macho(data, {"macos-arm64": 0x0100000C, "macos-x86_64": 0x01000007}[folder])
    if folder == "macos-arm64" and not found["signature"]:
        raise ValueError(f"{path} has no signature; Apple silicon will not run it")
    return found


if __name__ == "__main__":
    print(check_program(Path(sys.argv[1]), sys.argv[2]))
