#!/usr/bin/env python3
"""Unit tests for OpenRunic Schema 3 Gizlet Runtime packaging."""

from __future__ import annotations

import importlib.util
from pathlib import Path
import struct
import tempfile
import unittest

REPO_ROOT = Path(__file__).resolve().parent.parent
SPEC = importlib.util.spec_from_file_location(
    "package_runtime", REPO_ROOT / "scripts" / "package-runtime.py"
)
assert SPEC and SPEC.loader
MOD = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MOD)


class PackageRuntimeTests(unittest.TestCase):
    def test_gizlet_toml_produces_valid_schema3_runtime_manifest(self) -> None:
        manifest = MOD.build_manifest(REPO_ROOT / "gizlet.toml")
        self.assertEqual(manifest["schema"], 3)
        self.assertEqual(manifest["kind"], "runtime")
        self.assertEqual(manifest["id"], "io.gizlet.openrunic")
        self.assertEqual(manifest["runtime"], 1)
        self.assertEqual(manifest["target"], "aarch64-unknown-linux-gnu")
        self.assertEqual(manifest["tier"], "lite")
        self.assertEqual(manifest["entry"], "bin/openrunic")
        self.assertEqual(manifest["rootfs"], "runtime.sqfs")
        self.assertEqual(manifest["mount_names"], ["openrunic.squashfs"])
        # Runtimes must never carry app-only fields.
        for forbidden in ("category", "subcategories", "platform", "assets", "runner"):
            self.assertNotIn(forbidden, manifest)

    def test_verify_aarch64_elf_accepts_arm64_and_rejects_x86_64(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp) / "bin"
            # Minimal valid 64-bit LE AArch64 PIE ELF header (e_type=3, e_machine=183)
            hdr = b"\x7fELF\x02\x01\x01" + b"\x00" * 9 + struct.pack("<HH", 3, 183) + b"\x00" * 44
            p.write_bytes(hdr)
            MOD.verify_aarch64_elf(p)

            # Reject x86_64 (e_machine=62)
            bad = b"\x7fELF\x02\x01\x01" + b"\x00" * 9 + struct.pack("<HH", 3, 62) + b"\x00" * 44
            p.write_bytes(bad)
            with self.assertRaises(ValueError):
                MOD.verify_aarch64_elf(p)

    def test_deterministic_gzl_roundtrip_and_checksums(self) -> None:
        manifest = MOD.build_manifest(REPO_ROOT / "gizlet.toml")
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            stage = t / "stage"
            stage.mkdir()
            (stage / "manifest.json").write_text(
                MOD.json.dumps(manifest, ensure_ascii=False, indent=2) + "\n",
                encoding="utf-8",
            )
            (stage / "runtime.sqfs").write_bytes(b"hsqs" + b"\x00" * 60)

            out1 = t / "a.gzl"
            out2 = t / "b.gzl"
            MOD.write_deterministic_gzl(stage, out1)
            MOD.write_deterministic_gzl(stage, out2)
            self.assertEqual(out1.read_bytes(), out2.read_bytes())
            MOD.verify_gzl(out1, manifest)


if __name__ == "__main__":
    unittest.main()
