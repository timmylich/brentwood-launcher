"""Fail closed on unreviewed imports, including API sets, ordinals and delay loads."""
from pathlib import Path
import struct
import sys


def imports(path):
    data = Path(path).read_bytes()

    def unpack(fmt, offset):
        return struct.unpack_from("<" + fmt, data, offset)

    pe, = unpack("I", 60)
    magic, machine, count, size = unpack("4sHH12xH", pe)
    opt = pe + 24
    if magic != b"PE\0\0" or machine != 0x8664 or unpack("H", opt) != (0x20B,):
        raise ValueError("Expected x64 PE32+")
    if unpack("HH", opt + 48) > (6, 1):
        raise ValueError("Subsystem version newer than Windows 7")
    directories = opt + 112
    if unpack("II", directories + 13 * 8) != (0, 0):
        raise ValueError("Unexpected delay imports")
    sections = [unpack("III", opt + size + i * 40 + 12) for i in range(count)]

    def offset(rva):
        for start, length, raw in sections:
            if start <= rva < start + length:
                return raw + rva - start
        raise ValueError(f"Invalid RVA {rva:x}")

    def string(rva):
        start = offset(rva)
        return data[start:data.index(b"\0", start)].decode("ascii")

    desc = offset(unpack("I", directories + 8)[0])
    while True:
        lookup, name, first = unpack("I8xII", desc)
        if not (lookup or name or first):
            return
        dll = string(name).lower()
        thunk = offset(lookup or first)
        while (entry := unpack("Q", thunk)[0]):
            if entry >> 63:
                raise ValueError(f"Ordinal import from {dll}")
            yield f"{dll}!{string(entry + 2)}"
            thunk += 8
        desc += 20


if __name__ == "__main__":
    # Reviewed against https://github.com/learn-more/winexports/tree/master/data/exports/nt61_x64
    allowed = set(Path(__file__).with_name("win7-imports.txt").read_text().split())
    used = set(imports(sys.argv[1]))
    if not used or used - allowed:
        sys.exit("Unverified Windows 7 imports:\n" + "\n".join(sorted(used - allowed)))
    print(f"Windows 7 SP1 x64: {len(used)} distinct imports checked")
