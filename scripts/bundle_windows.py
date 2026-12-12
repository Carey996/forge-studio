"""Produce a portable x64 Windows zip and optional MSI with the CPUI app and both workers."""
import argparse
import os
from pathlib import Path
import struct
import subprocess
import zipfile

root = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser()
parser.add_argument("--target", choices=("x86_64-pc-windows-msvc", "x86_64-pc-windows-gnu"),
                    default="x86_64-pc-windows-msvc")
parser.add_argument("--msi", action="store_true", help="also build the installer with wixl")
args = parser.parse_args()
target = args.target
subprocess.run(["cargo", "build", "--locked", "--release", "--bins", "--features",
                "pipeline", "--target", target], cwd=root, check=True)
release = Path(os.environ.get("CARGO_TARGET_DIR", root / "target"))
release = root / release / target / "release"
name = "ForgeStudio-Windows-x64"
dest = root / "dist" / (name + ".zip")
dest.parent.mkdir(exist_ok=True)
tmp = dest.with_suffix(".tmp")
with zipfile.ZipFile(tmp, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
    for stem in ("forge-studio", "forge-mcp", "forge-pipeline"):
        binary = release / (stem + ".exe")
        with binary.open("rb") as handle:
            handle.seek(0x3C)
            handle.seek(struct.unpack("<I", handle.read(4))[0])
            if handle.read(6) != b"PE\0\0\x64\x86":
                raise ValueError(f"{binary} is not an x64 PE image")
        archive.write(binary, name + "/" + binary.name)
    for entry in sorted((root / "cloud").rglob("*")):
        if entry.is_file() and not entry.name.startswith("."):
            archive.write(entry, name + "/" + entry.relative_to(root).as_posix())
    archive.write(root / "README.md", name + "/README.md")
    if os.environ.get("FORGE_NOTICES"):
        archive.write(os.environ["FORGE_NOTICES"], name + "/THIRD-PARTY-NOTICES.txt")
with zipfile.ZipFile(tmp) as archive:
    if archive.testzip() is not None:
        raise ValueError("zip validation failed")
tmp.replace(dest)
print(dest)

if args.msi:
    import json
    from windows_msi import build_msi

    metadata = subprocess.check_output(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version=1"], cwd=root)
    version = next(p["version"] for p in json.loads(metadata)["packages"]
                   if p["name"] == "forge-studio")
    build_msi(dest, version, root / "assets/AppIcon.ico")
