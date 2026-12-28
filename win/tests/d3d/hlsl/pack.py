"""Packs what WARP and Windows's compiler said into win/d3d/hlsl/tests/data, for tests without Windows.

    python pack.py <facts.txt> <mistakes.txt> <folder of the judge>...
    python pack.py --random <folder of random.py>       only random shaders, one behind the other

Of each shader and model it keeps one record, without bytecode, and only if every way to
compile it gave the same. README.md has the formats.
"""
import struct
import sys
import zlib
from pathlib import Path

DATA = Path(__file__).resolve().parents[4] / "win/d3d/hlsl/tests/data"


def cases(data):
    """Each case: its stage, name, whether it may be inexact, the bytes of its head and tail, its chunks."""
    at = 0
    while at < len(data):
        assert data[at:at + 4] == b"CASE"
        length, = struct.unpack_from("<H", data, at + 4)
        name = data[at + 6:at + 6 + length].decode()
        at += 6 + length
        head = data[at:at + 4]
        size, = struct.unpack_from("<I", data, at + 4)
        at += 8 + size
        first, chunks = at, {}
        count, = struct.unpack_from("<I", data, at)
        at += 4
        for _ in range(count):
            kind, size = data[at:at + 2], struct.unpack_from("<I", data, at + 4)[0]
            chunks[kind] = data[at + 8:at + 8 + size]
            at += 8 + size
        yield name, head, data[first:at], chunks


def same(a, b, inexact):
    """Whether two ways to compile a shader gave the same: every bit, or nearly."""
    if a == b:
        return True
    if not inexact or a.keys() != b.keys() or any(len(a[k]) != len(b[k]) for k in a):
        return False
    for k in a:
        n = len(a[k]) // 4 * 4
        for x, y in zip(struct.iter_unpack("<f", a[k][:n]), struct.iter_unpack("<f", b[k][:n])):
            if abs(x[0] - y[0]) > 1e-4 * max(abs(x[0]), abs(y[0]), 0.01):
                return False
    return True


def warp(folders):
    """One record for each shader and model, those of a shader side by side."""
    of = {}
    for f in folders:
        for name, head, tail, chunks in cases((f / "records.bin").read_bytes()):
            shader, model, _ = name.split(" ")
            of.setdefault((head[0], shader, model), []).append((head, tail, chunks))
    out, left = b"", []
    for (stage, shader, model), ways in sorted(of.items()):
        head, tail, chunks = ways[len(ways) // 2]
        if all(same(chunks, other, head[2]) for _, _, other in ways):
            name = f"{shader} {model}".encode()
            out += b"CASE" + struct.pack("<H", len(name)) + name + head + struct.pack("<I", 0) + tail
        else:
            left.append(f"{shader} {model}")
    print(len(of) - len(left), "cases", *(f"\nleft out, its variants differ: {x}" for x in left))
    return out


def store(name, data):
    packed = struct.pack("<I", len(data)) + zlib.compress(data, 9)
    (DATA / f"{name}.z").write_bytes(packed)
    print(f"{name}: {len(data)} bytes, packed {len(packed)}")


def main():
    if sys.argv[1] == "--random":
        return store("random", b"\0".join(f.read_bytes().replace(b"\r\n", b"\n") for f in sorted(Path(sys.argv[2]).glob("*.hlsl"))))
    facts, mistakes, *folders = map(Path, sys.argv[1:])
    text = lambda path: path.read_bytes().replace(b"\r\n", b"\n")
    DATA.mkdir(parents=True, exist_ok=True)
    for name, data in ("warp", warp(folders)), ("facts.txt", text(facts)), ("mistakes.txt", text(mistakes)):
        store(name, data)


if __name__ == "__main__":
    main()
