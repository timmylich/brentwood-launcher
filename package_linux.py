"""Package the native Linux build for extraction under ~/.local."""
from pathlib import Path
import sys
import tarfile
import tomllib

version = tomllib.loads(Path("Cargo.toml").read_text())["package"]["version"]
exe = Path(sys.argv[1] if len(sys.argv) > 1 else "target/release/sfrp")
with exe.open("rb") as f:
    header = f.read(20)
if header[:6] != b"\x7fELF\x02\x01" or header[18:20] != b"\x3e\x00":
    sys.exit("Expected x86_64 Linux ELF")
dest = Path("dist")
dest.mkdir(exist_ok=True)
with tarfile.open(dest / f"sfrp-{version}-linux-x86_64.tar.gz", "w:gz") as tar:
    for src, name in [
        (exe, "bin/sfrp"),
        (Path("sfrp.desktop"), "share/applications/sfrp.desktop"),
        (Path("assets/icon-512.png"), "share/icons/hicolor/512x512/apps/sfrp.png"),
        (Path("assets/sfrp.png"), "share/icons/hicolor/32x32/apps/sfrp.png"),
        (Path("assets/Manrope-OFL.txt"), "share/doc/sfrp/OFL.txt"),
    ]:
        info = tarfile.TarInfo(name)
        info.size = src.stat().st_size
        info.mode = 0o755 if src == exe else 0o644
        with src.open("rb") as f:
            tar.addfile(info, f)
