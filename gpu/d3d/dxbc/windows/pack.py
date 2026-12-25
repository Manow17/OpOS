"""Packs what judge.exe recorded into tests/data, for tests without Windows.

    python pack.py <out folder> <folder of the judge>...

Of each shader it keeps the lowest model and the two highest, optimized, and the
highest not optimized; the same bytecode only once.
"""
import re
import struct
import sys
import zlib
from pathlib import Path


def cases(data):
    """Each case: its stage and name, its bytecode, all its bytes."""
    at = 0
    while at < len(data):
        start = at
        assert data[at:at + 4] == b"CASE"
        length, = struct.unpack_from("<H", data, at + 4)
        name = data[at + 6:at + 6 + length].decode()
        at += 6 + length
        stage = data[at]
        size, = struct.unpack_from("<I", data, at + 4)
        code = data[at + 8:at + 8 + size]
        at += 8 + size
        count, = struct.unpack_from("<I", data, at)
        at += 4
        for _ in range(count):
            at += 8 + struct.unpack_from("<I", data, at + 4)[0]
        yield (stage, name), code, data[start:at]


def chosen(names):
    """Which of the names of one shader to keep."""
    of = {}
    for name in names:
        found = re.search(r" (\d_\d) (O\w)$", name)
        if not found:
            return set(names)
        of.setdefault(found[1], {})[found[2]] = name
    models = sorted(of)
    keep = {of[m].get("O1") for m in models[:1] + models[-2:]}
    return keep | {of[models[-1]].get("Od")}


def main():
    out, folders = Path(sys.argv[1]), [Path(f) for f in sys.argv[2:]]
    worlds = {(f / "world.bin").read_bytes() for f in folders}
    assert len(worlds) == 1, "the folders have different worlds"
    shaders, seen, records = {}, set(), b""
    for f in folders:
        for (stage, name), code, whole in cases((f / "records.bin").read_bytes()):
            shaders.setdefault((stage, name.split(" ")[0]), {})[name] = (code, whole)
    count = 0
    for of in shaders.values():
        keep = chosen(of)
        for name, (code, whole) in of.items():
            if name in keep and code not in seen:
                seen.add(code)
                records += whole
                count += 1
    out.mkdir(exist_ok=True)
    for name, data in ("world", worlds.pop()), ("records", records):
        packed = struct.pack("<I", len(data)) + zlib.compress(data, 9)
        (out / f"{name}.z").write_bytes(packed)
        print(f"{name}: {len(data)} bytes, packed {len(packed)}")
    print(count, "cases")


if __name__ == "__main__":
    main()
