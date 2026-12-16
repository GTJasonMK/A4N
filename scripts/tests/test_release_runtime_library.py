#!/usr/bin/env python3
"""Verify installed libraries omit compiler data and still execute through the loader."""

import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]
COMMON = ROOT / "scripts/lib/common.sh"


class ReleaseRuntimeLibraryTest(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="release-runtime-")
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        source = self.root / "fixture.c"
        source.write_text("int installed_answer(void) { return 42; }\n")
        self.library = self.root / "build.so"
        subprocess.run(["cc", "-shared", "-fPIC", "-g", str(source), "-o", str(self.library)], check=True)
        metadata = self.root / "metadata"
        metadata.write_bytes(b"compiler metadata\0" * 65536)
        subprocess.run(["objcopy", "--add-section", f".rustc={metadata}", str(self.library)], check=True)
        self.original = self.library.read_bytes()

    def copy(self, source, destination, target="x86_64-unknown-linux-gnu"):
        return subprocess.run(["bash", "-c", 'set -euo pipefail; source "$1"; copy_release_runtime_library "$2" "$3" "$4"',
                               "copy-runtime", str(COMMON), str(source), str(destination), target],
                              cwd=ROOT, text=True, capture_output=True, timeout=10)

    def test_installed_copy_executes_without_compiler_metadata_or_debug_data(self):
        destination = self.root / "installed library.so"
        result = self.copy(self.library, destination)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.library.read_bytes(), self.original)
        self.assertLess(destination.stat().st_size, len(self.original) - 1024 * 1024)
        sections = subprocess.check_output(["readelf", "-SW", str(destination)], text=True)
        self.assertNotIn(".rustc", sections)
        self.assertNotIn(".debug_info", sections)
        loaded = subprocess.run([sys.executable, "-c",
            "import ctypes,sys; assert ctypes.CDLL(sys.argv[1]).installed_answer() == 42", str(destination)],
            capture_output=True, text=True, timeout=10)
        self.assertEqual(loaded.returncode, 0, loaded.stderr)
        first = hashlib.sha256(destination.read_bytes()).hexdigest()
        self.assertEqual(self.copy(self.library, destination).returncode, 0)
        self.assertEqual(hashlib.sha256(destination.read_bytes()).hexdigest(), first)

    def test_copy_cannot_strip_a_build_input_via_same_path_symlink_or_hardlink(self):
        symlink = self.root / "symlink.so"
        symlink.symlink_to(self.library)
        hardlink = self.root / "hardlink.so"
        hardlink.hardlink_to(self.library)
        for destination in [self.library, symlink, hardlink]:
            with self.subTest(destination=destination.name):
                result = self.copy(self.library, destination)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("不能覆盖编译输入", result.stderr)
                self.assertEqual(self.library.read_bytes(), self.original)

    def test_tauri_prepare_copies_the_actual_standard_library_and_strips_only_staged_libraries(self):
        target = "x86_64-unknown-linux-gnu"
        profile = self.root / target / "release"
        (profile / "deps").mkdir(parents=True)
        shutil.copy2(self.library, profile / "deps/liba4n_db.so")
        selection = json.loads(subprocess.check_output(
            ["ruby", "scripts/release_manifest.rb", "selection", "--package-set", "core"], cwd=ROOT, text=True))
        for binary in selection["tools"]:
            (profile / binary).write_text("fixture executable\n")
        migration = self.root / "migration.c"
        migration.write_text("int installed_answer(void);\nint main(void) { return installed_answer() != 42; }\n")
        subprocess.run(["cc", str(migration), "-L", str(profile / "deps"), "-la4n_db",
                        "-o", str(profile / "a4n-migration")], check=True)
        rustlib = Path(subprocess.check_output(["rustc", "--target", target, "--print", "target-libdir"], text=True).strip())
        libraries = list(rustlib.glob("libstd-*.so"))
        self.assertEqual(len(libraries), 1)
        original_std = hashlib.sha256(libraries[0].read_bytes()).hexdigest()
        env = dict(os.environ, CARGO_TARGET_DIR=str(self.root))
        result = subprocess.run(["bash", "scripts/dev/prepare-tauri-external-bin.sh", "--release", "--no-build",
            "--target", target, "--package-set", "core"], cwd=ROOT, env=env, capture_output=True, text=True, timeout=30)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        staged = self.root / "tauri-sidecars"
        self.assertTrue((staged / libraries[0].name).is_file())
        self.assertEqual(hashlib.sha256(libraries[0].read_bytes()).hexdigest(), original_std)
        self.assertEqual((profile / "deps/liba4n_db.so").read_bytes(), self.original)
        for path in [staged / libraries[0].name, staged / "liba4n_db.so"]:
            sections = subprocess.check_output(["readelf", "-SW", str(path)], text=True)
            self.assertNotIn(".rustc", sections)
            self.assertNotIn(".debug_info", sections)
        subprocess.run([staged / f"a4n-migration-{target}"],
                       env=dict(os.environ, LD_LIBRARY_PATH=str(staged)), check=True, timeout=10)

    def test_non_linux_targets_keep_the_original_bytes_and_invalid_linux_input_fails(self):
        for target in ["aarch64-apple-darwin", "x86_64-pc-windows-msvc"]:
            destination = self.root / target
            result = self.copy(self.library, destination, target)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(destination.read_bytes(), self.original)
        invalid = self.root / "invalid.so"
        invalid.write_bytes(b"not an ELF library")
        self.assertNotEqual(self.copy(invalid, self.root / "rejected.so").returncode, 0)


if __name__ == "__main__":
    unittest.main()
