import json
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts/release_manifest.rb"


class CapabilityIndexReleaseTest(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="capability-index-test-")
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)

    def run_manifest(self, *args):
        return subprocess.run(["ruby", str(SCRIPT), *map(str, args)], capture_output=True, text=True, timeout=15)

    def receipt(self, package_id="lineage-view"):
        bundle = self.root / package_id
        bundle.mkdir(exist_ok=True)
        manifest = bundle / "package-manifest.json"
        manifest.write_text(json.dumps({"schema_version": 2, "package_ids": [package_id],
                                        "version": "2.0.0", "required_core_libraries": {}, "files": []}))
        archive = bundle / "bundle.zip"
        archive.write_bytes(b"fixture archive; publisher does not validate ZIP contents")
        Path(str(archive) + ".sig").write_text("fixture archive signature")
        Path(str(manifest) + ".sig").write_text("fixture manifest signature")
        return {"manifest": str(manifest), "archive": str(archive), "url": f"https://packages.example.invalid/{package_id}.zip"}

    def generate_index(self, receipts, *extra):
        receipt_path = self.root / "receipts.json"
        receipt_path.write_text(json.dumps(receipts))
        return self.run_manifest("capability-index", "--manifest", receipt_path, "--version", "0.1.0",
                                 "--target", "x86_64-unknown-linux-gnu", "--generated-at", "100", "--expires-at", "200",
                                 "--output", self.root / "index.json", *extra)

    def test_single_owner_bundle_excludes_core_ownership(self):
        (self.root / "worker").write_bytes(b"fixture")
        module = self.root / "frontend/video/module.js"
        module.parent.mkdir(parents=True)
        module.write_text("export default function VideoModule() { return null; }\n")
        output = self.root / "package-manifest.json"
        result = self.run_manifest("bundle-manifest", "--package-root", self.root, "--package-set", "video",
                                   "--capability-only", "--owned-package", "video", "--require-frontend-modules",
                                   "--version", "2.0.0", "--output", output)
        self.assertEqual(result.returncode, 0, result.stderr)
        manifest = json.loads(output.read_text())
        self.assertEqual(manifest["package_ids"], ["video"])
        self.assertEqual({entry["path"] for entry in manifest["files"]}, {"worker", "frontend/video/module.js"})

    def test_publisher_hashes_archive_and_uses_catalog_dependencies(self):
        import hashlib
        receipt = self.receipt()
        result = self.generate_index([receipt, self.receipt("source-snapshot-reader")])
        self.assertEqual(result.returncode, 0, result.stderr)
        index = json.loads((self.root / "index.json").read_text())
        self.assertEqual(index["core_version"], "0.1.0")
        self.assertEqual(index["generated_at"], 100)
        self.assertEqual(index["expires_at"], 200)
        package = next(package for package in index["packages"] if package["id"] == "lineage-view")
        self.assertEqual(package["archive_sha256"], hashlib.sha256(Path(receipt["archive"]).read_bytes()).hexdigest())
        self.assertEqual(package["dependencies"], ["novel-management", "source-snapshot-reader"])

    def test_publisher_rejects_duplicates_missing_dependencies_and_invalid_sources(self):
        receipt = self.receipt()
        self.assertNotEqual(self.generate_index([receipt, receipt]).returncode, 0)
        self.assertNotEqual(self.generate_index([self.receipt("video")]).returncode, 0)
        receipt["url"] = "https://user:secret@example.invalid/archive.zip"
        result = self.generate_index([receipt])
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("secret", result.stderr)


if __name__ == "__main__":
    unittest.main()
