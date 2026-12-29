"""Generate the release key once, or sign a built launcher."""
from pathlib import Path
import hashlib, json, re, sys, tomllib
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

key = Path("signing.key")
public = Path("assets/update.pub")
if sys.argv[1:] == ["init"]:
    private = Ed25519PrivateKey.generate()
    with key.open("xb") as f:
        f.write(private.private_bytes_raw())
    with public.open("xb") as f:
        f.write(private.public_key().public_bytes_raw())
else:
    version = tomllib.loads(Path("Cargo.toml").read_text())["package"]["version"]

    def checked_binary(path):
        data = path.read_bytes()
        # User-Agent literal from src/feed/sources.rs. Any bytes may follow it in the binary.
        if f"Brentwood-Launcher/{version}".encode() not in data:
            sys.exit(f"Refusing to sign {path}: expected embedded Brentwood-Launcher/{version}")
        return data

    exe = checked_binary(Path("target/release/sfrp.exe"))
    binary = None
    if len(sys.argv) == 3 and sys.argv[1] == "--linux":
        binary = checked_binary(Path(sys.argv[2]))
        if binary[:6] != b"\x7fELF\x02\x01" or binary[18:20] != b"\x3e\x00":
            sys.exit("Expected x86_64 Linux ELF")
        # Installed launchers update in place, so older distributions must keep working.
        if max(int(v) for v in re.findall(rb"GLIBC_2\.(\d+)", binary)) > 28:
            sys.exit("Linux binary needs glibc newer than 2.28")
    elif sys.argv[1:]:
        sys.exit("Usage: sign.py [--linux PATH]")
    private = Ed25519PrivateKey.from_private_bytes(key.read_bytes())
    if private.public_key().public_bytes_raw() != public.read_bytes():
        sys.exit("Key mismatch")
    dest = Path("dist")
    dest.mkdir(exist_ok=True)
    name = f"sfrp-{version}.exe"
    (dest/name).write_bytes(exe)
    log = json.loads(Path("assets/changelog.json").read_text("utf8"))
    if log[0]["version"] != version:
        sys.exit("Describe this version in assets/changelog.json")
    notes = log[0]["notes"]
    release = dict(version=version, size=len(exe), sha256=hashlib.sha256(exe).hexdigest(), notes=notes)
    payload = json.dumps(release, separators=(",", ":"), ensure_ascii=False)
    signature = private.sign(payload.encode()).hex()
    manifest = dict(payload=payload, signature=signature)
    if binary is not None:
        (dest/f"sfrp-{version}-linux-x86_64").write_bytes(binary)
        linux = dict(version=version, size=len(binary), sha256=hashlib.sha256(binary).hexdigest(), notes=notes)
        payload = json.dumps(dict(linux_x86_64=linux), separators=(",", ":"), ensure_ascii=False)
        manifest["linux_x86_64"] = dict(payload=payload, signature=private.sign(payload.encode()).hex())
    data = json.dumps(manifest, ensure_ascii=False).encode()
    if len(data) > 8192:  # Limit of every published launcher.
        sys.exit("Shorten the changelog")
    (dest/"launcher.json").write_bytes(data)
