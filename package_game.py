"""Pack the standard build folder: python package_game.py FOLDER OUT.zip

Large files use Zstandard, which launchers before 1.1.3 cannot unpack.
Needs the tar.exe of Windows 11 (libarchive with zstd).
"""
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import zlib

TAR = Path(os.environ["SystemRoot"]) / "System32/tar.exe"
# One thread and a 64 MB window: threads multiply the encoder's memory, the window is what players need.
ZSTD = "zstd:compression-level=19,zstd:long=26"
CHUNK = 1 << 20


def pack(path):
    """Return ZIP method, compressed data, CRC and size."""
    if path.is_dir():
        return 0, b"", 0, 0
    size = path.stat().st_size
    crc = 0
    if size <= 256 * 1024:
        data = path.read_bytes()
        deflate = zlib.compressobj(9, zlib.DEFLATED, -15)
        packed, method = deflate.compress(data) + deflate.flush(), 8
        crc = zlib.crc32(data)
    else:
        with path.open("rb") as f:
            while data := f.read(CHUNK):
                crc = zlib.crc32(data, crc)
        # Not through a pipe: tar pads that to a whole block and the decoder rejects the zeros.
        with tempfile.TemporaryDirectory() as tmp:
            frame = Path(tmp) / "frame"
            subprocess.run(
                [TAR, "--format", "raw", "--zstd", "--options", ZSTD, "-cf", frame, "-C", path.parent, path.name],
                check=True, creationflags=subprocess.BELOW_NORMAL_PRIORITY_CLASS,
            )
            packed, method = frame.read_bytes(), 93
    if len(packed) >= size:
        packed, method = path.read_bytes(), 0
    return method, packed, crc, size


def main():
    root, out = map(Path, sys.argv[1:])
    # Some mods expect their empty folders to exist.
    files = sorted((p for p in root.rglob("*") if p.is_file() or not any(p.iterdir())), key=lambda p: -p.stat().st_size)
    names = [p.relative_to(root).as_posix() + "/" * p.is_dir() for p in files]
    if len({n.lower() for n in names}) != len(names) or not all(n.isascii() for n in names):
        sys.exit("File names must be unique ASCII")
    central = []
    with out.open("xb") as f, ThreadPoolExecutor(3) as pool:
        for name, (method, data, crc, size) in zip(names, pool.map(pack, files)):
            # Version needed, flags, method, 1980-01-01, CRC, sizes, name and extra lengths.
            head = struct.pack("<5H3I2H", 63 if method == 93 else 20, 0, method, 0, 33, crc, len(data), size, len(name), 0)
            central.append(b"PK\1\2" + struct.pack("<H", 63) + head + struct.pack("<3H2I", 0, 0, 0, 0, f.tell()) + name.encode())
            f.write(b"PK\3\4" + head + name.encode() + data)
        start = f.tell()
        if start >= 2**32 - 1 or len(central) >= 65535:
            sys.exit("ZIP64 is not supported")
        f.write(b"".join(central))
        f.write(b"PK\5\6" + struct.pack("<4H2IH", 0, 0, len(central), len(central), f.tell() - start, start, 0))
    with out.open("rb") as f:
        sha256 = hashlib.file_digest(f, "sha256").hexdigest()
    url = f"https://dl.bw-p.net/gta-corp-{sha256[:16]}-pc.zip"
    print(json.dumps(dict(url=url, size=out.stat().st_size, sha256=sha256)))


main()
