#!/usr/bin/env python3
"""Build and verify a Gizlet OS Schema 3 `kind = "runtime"` .gzl package for OpenRunic.

Stages `bin/openrunic` (AArch64 ELF aligned with Runtime 1) and `usr/share/doc/openrunic/LICENSE`
into a zstd-compressed `runtime.sqfs`, generates Schema 3 `manifest.json` from `gizlet.toml`,
writes deterministic SHA-256 `CHECKSUMS`, and packages everything into
`<out>/<id>-<version>-<target>-<tier>.gzl`.
"""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import shutil
import struct
import subprocess
import sys
import tempfile
import zipfile

try:
    import tomllib  # Python 3.11+
except ModuleNotFoundError:  # pragma: no cover - fallback for macOS system Python 3.9/3.10
    tomllib = None  # type: ignore[assignment]


def _parse_toml_fallback(text: str) -> dict:
    """Minimal TOML parser for gizlet.toml when running on Python < 3.11 without tomllib."""
    import ast

    root: dict = {}
    cur: dict = root
    for raw in text.splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        if line.startswith("[[") and line.endswith("]]"):
            key = line[2:-2].strip()
            lst = root.setdefault(key, [])
            cur = {}
            lst.append(cur)
        elif line.startswith("[") and line.endswith("]"):
            key = line[1:-1].strip()
            cur = root.setdefault(key, {})
        elif "=" in line:
            k, v = line.split("=", 1)
            k = k.strip().strip('"')
            v = v.strip()
            if v == "true":
                val = True
            elif v == "false":
                val = False
            else:
                val = ast.literal_eval(v)
            cur[k] = val
    return root


def load_toml(path: Path) -> dict:
    text = path.read_text(encoding="utf-8")
    if tomllib is not None:
        return tomllib.loads(text)
    return _parse_toml_fallback(text)

ALLOWED_DT_NEEDED = {
    "libc.so.6",
    "libm.so.6",
    "libdl.so.2",
    "libpthread.so.0",
    "librt.so.1",
    "libgcc_s.so.1",
    "ld-linux-aarch64.so.1",
}


def verify_aarch64_elf(path: Path) -> None:
    data = path.read_bytes()[:64]
    if len(data) < 20 or data[:4] != b"\x7fELF":
        raise ValueError(f"{path} is not an ELF executable")
    if data[4] != 2 or data[5] != 1:
        raise ValueError(f"{path} is not a 64-bit little-endian ELF executable")
    e_type, e_machine = struct.unpack_from("<HH", data, 16)
    if e_type not in (2, 3) or e_machine != 183:
        raise ValueError(
            f"{path} is not an AArch64 ELF executable (type={e_type}, machine={e_machine})"
        )


def verify_runtime1_dynamic_deps(binary: Path) -> None:
    """When `readelf` is available (Linux CI), ensure no stray non-Runtime-1 DT_NEEDED libs."""
    readelf = shutil.which("readelf")
    if not readelf:
        return
    proc = subprocess.run(
        [readelf, "-d", str(binary)],
        check=True,
        capture_output=True,
        text=True,
    )
    bad = []
    for line in proc.stdout.splitlines():
        if "(NEEDED)" in line and "[" in line and "]" in line:
            soname = line.split("[", 1)[1].split("]", 1)[0]
            if soname not in ALLOWED_DT_NEEDED:
                bad.append(soname)
    if bad:
        raise ValueError(
            f"{binary} links unexpected shared libraries outside Gizlet Runtime 1: {bad}"
        )


def build_manifest(gizlet_toml: Path) -> dict:
    gizlet = load_toml(gizlet_toml)
    if gizlet.get("kind") != "runtime":
        raise ValueError(f"{gizlet_toml}: expected kind = 'runtime', got {gizlet.get('kind')!r}")
    packages = gizlet.get("packages", [])
    if len(packages) != 1:
        raise ValueError(f"{gizlet_toml}: expected exactly one [[packages]] entry, got {len(packages)}")
    pkg = packages[0]

    manifest: dict = {
        "schema": 3,
        "kind": "runtime",
    }
    for key in ("id", "name", "names", "version", "description", "descriptions", "color"):
        if key in gizlet:
            manifest[key] = gizlet[key]

    manifest["runtime"] = gizlet.get("runtime", 1)
    for key in ("target", "tier"):
        if key not in pkg:
            raise ValueError(f"{gizlet_toml}: [[packages]] missing {key}")
        manifest[key] = pkg[key]

    if "entry" in pkg:
        manifest["entry"] = pkg["entry"]

    if "rootfs" not in pkg:
        raise ValueError(f"{gizlet_toml}: [[packages]] missing rootfs")
    rootfs = PurePosixPath(pkg["rootfs"])
    if rootfs.is_absolute() or ".." in rootfs.parts or str(rootfs) == ".":
        raise ValueError(f"{gizlet_toml}: invalid rootfs path {pkg['rootfs']!r}")
    manifest["rootfs"] = str(rootfs)

    for key in ("runtimes", "mount_names"):
        if key in pkg:
            manifest[key] = list(pkg[key])

    return manifest


def write_deterministic_gzl(stage_dir: Path, output_gzl: Path) -> None:
    output_gzl.parent.mkdir(parents=True, exist_ok=True)
    checksums: list[str] = []
    with zipfile.ZipFile(output_gzl, "w", zipfile.ZIP_STORED, allowZip64=False) as archive:
        for path in sorted(stage_dir.rglob("*")):
            if not path.is_file() or path.name == "CHECKSUMS":
                continue
            if path.is_symlink():
                raise ValueError(f"symlinks are forbidden in .gzl packages: {path}")
            rel = path.relative_to(stage_dir).as_posix()
            data = path.read_bytes()
            digest = hashlib.sha256(data).hexdigest()
            checksums.append(f"{digest}  {rel}\n")

            info = zipfile.ZipInfo(rel, date_time=(1980, 1, 1, 0, 0, 0))
            mode = 0o100755 if (path.stat().st_mode & 0o111) else 0o100644
            info.external_attr = (mode & 0xFFFF) << 16
            info.create_system = 3
            archive.writestr(info, data, compress_type=zipfile.ZIP_STORED)

        chk_bytes = "".join(checksums).encode("utf-8")
        chk_info = zipfile.ZipInfo("CHECKSUMS", date_time=(1980, 1, 1, 0, 0, 0))
        chk_info.external_attr = (0o100644 & 0xFFFF) << 16
        chk_info.create_system = 3
        archive.writestr(chk_info, chk_bytes, compress_type=zipfile.ZIP_STORED)


def verify_gzl(gzl_path: Path, expected_manifest: dict) -> None:
    with zipfile.ZipFile(gzl_path, "r") as zf:
        names = set(zf.namelist())
        for req in ("manifest.json", "CHECKSUMS", expected_manifest["rootfs"]):
            if req not in names:
                raise ValueError(f"{gzl_path}: missing required file {req!r}")
        manifest = json.loads(zf.read("manifest.json").decode("utf-8"))
        if manifest != expected_manifest:
            raise ValueError(f"{gzl_path}: manifest.json mismatch")

        sqfs_head = zf.read(expected_manifest["rootfs"])[:4]
        if sqfs_head != b"hsqs":
            raise ValueError(f"{gzl_path}: rootfs does not start with SquashFS magic 'hsqs'")

        checksum_lines = zf.read("CHECKSUMS").decode("utf-8").splitlines()
        listed = {}
        for line in checksum_lines:
            digest, rel = line.split("  ", 1)
            listed[rel] = digest
        expected_files = sorted(n for n in names if n != "CHECKSUMS")
        if sorted(listed.keys()) != expected_files:
            raise ValueError(f"{gzl_path}: CHECKSUMS entries {sorted(listed.keys())} != {expected_files}")
        for rel, want in listed.items():
            got = hashlib.sha256(zf.read(rel)).hexdigest()
            if got != want:
                raise ValueError(f"{gzl_path}: SHA-256 mismatch for {rel}: {got} != {want}")


def package_runtime(repo_root: Path, binary: Path, out_dir: Path) -> Path:
    gizlet_toml = repo_root / "gizlet.toml"
    license_file = repo_root / "LICENSE"
    if not binary.is_file():
        raise FileNotFoundError(f"binary not found: {binary}")
    if not license_file.is_file():
        raise FileNotFoundError(f"LICENSE not found: {license_file}")

    verify_aarch64_elf(binary)
    verify_runtime1_dynamic_deps(binary)
    manifest = build_manifest(gizlet_toml)

    mksquashfs = shutil.which("mksquashfs")
    if not mksquashfs:
        raise RuntimeError("mksquashfs is required (install squashfs-tools)")

    entry_rel = PurePosixPath(manifest.get("entry", "bin/openrunic"))
    with tempfile.TemporaryDirectory(prefix="openrunic-runtime-") as tmp:
        tmp_path = Path(tmp)
        rootfs_dir = tmp_path / "rootfs"
        entry_dst = rootfs_dir / entry_rel
        entry_dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(binary, entry_dst)
        entry_dst.chmod(0o755)

        doc_dst = rootfs_dir / "usr" / "share" / "doc" / "openrunic" / "LICENSE"
        doc_dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(license_file, doc_dst)
        doc_dst.chmod(0o644)

        stage_dir = tmp_path / "stage"
        stage_dir.mkdir(parents=True, exist_ok=True)
        sqfs_path = stage_dir / manifest["rootfs"]
        subprocess.run(
            [
                mksquashfs,
                str(rootfs_dir),
                str(sqfs_path),
                "-comp",
                "zstd",
                "-Xcompression-level",
                "15",
                "-noappend",
                "-all-root",
                "-no-xattrs",
                "-no-progress",
            ],
            check=True,
            stdout=subprocess.DEVNULL,
        )
        sqfs_path.chmod(0o644)

        manifest_path = stage_dir / "manifest.json"
        manifest_path.write_text(
            json.dumps(manifest, ensure_ascii=False, indent=2) + "\n",
            encoding="utf-8",
        )
        manifest_path.chmod(0o644)

        gzl_name = "{id}-{version}-{target}-{tier}.gzl".format(**manifest)
        output_gzl = out_dir / gzl_name
        write_deterministic_gzl(stage_dir, output_gzl)
        verify_gzl(output_gzl, manifest)

        # Also verify `unsquashfs` lists the entry executable inside runtime.sqfs when available.
        unsquashfs = shutil.which("unsquashfs")
        if unsquashfs:
            listing = subprocess.run(
                [unsquashfs, "-ll", str(sqfs_path)],
                check=True,
                capture_output=True,
                text=True,
            ).stdout
            if f"squashfs-root/{entry_rel.as_posix()}" not in listing:
                raise ValueError(f"runtime.sqfs missing expected entry {entry_rel}")

        return output_gzl


def main() -> None:
    parser = argparse.ArgumentParser(description="Package OpenRunic Schema 3 Gizlet Runtime .gzl")
    parser.add_argument("--repo-root", type=Path, default=Path(__file__).resolve().parent.parent)
    parser.add_argument("--binary", type=Path, required=True, help="Path to AArch64 openrunic binary")
    parser.add_argument("--out", type=Path, default=Path("dist"), help="Output directory for .gzl")
    args = parser.parse_args()

    out = package_runtime(args.repo_root.resolve(), args.binary.resolve(), args.out.resolve())
    sha = hashlib.sha256(out.read_bytes()).hexdigest()
    print(f"Packaged {out} ({out.stat().st_size} bytes, sha256={sha})")


if __name__ == "__main__":
    try:
        main()
    except Exception as exc:
        print(f"error: {exc}", file=sys.stderr)
        sys.exit(1)
