import fnmatch
import hashlib
import json
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
import publish_capability_registry as publication
import release_capabilities as release


class CapabilityRegistryPublicationTest(unittest.TestCase):
    def test_publication_keeps_the_old_index_until_a_verified_update_is_public(self):
        repo = "a4n/fixture"
        core = "v0.1.0"
        target = "x86_64-unknown-linux-gnu"
        owner = "source-snapshot-reader"
        update_tag = "capability-fixture-update"
        index_name = f"capabilities-{target}.signed.json"
        with tempfile.TemporaryDirectory(dir=ROOT, prefix="capability-registry-") as directory:
            root = Path(directory)
            remote = root / "registry.git"
            real_run = publication.run
            real_run("git", "init", "--bare", "--quiet", remote)
            releases = {}
            edits = []

            def signature(path):
                return hashlib.sha256(path.read_bytes()).hexdigest().encode()

            def sign(path, _public_key):
                Path(f"{path}.sig").write_bytes(signature(path))

            def verify(path, signed, _public_key):
                if signed.read_bytes() != signature(path):
                    raise subprocess.CalledProcessError(1, "minisign")

            def run(*command, cwd=None, capture=False):
                if command[:4] == ("git", "remote", "add", "origin"):
                    return real_run(*command[:4], remote, cwd=cwd, capture=capture)
                if command[:2] != ("gh", "release"):
                    return real_run(*command, cwd=cwd, capture=capture)
                action, tag = command[2:4]
                record, files = releases[tag]
                if action == "view":
                    return json.dumps({**record, "assets": [{"name": p.name} for p in files.iterdir()]})
                if action == "edit":
                    self.assertIn("--draft=false", command)
                    self.assertIn("--latest=false", command)
                    self.assertTrue(record["isPrerelease"] and record["isDraft"])
                    record["isDraft"] = False
                    edits.append(tag)
                    return None
                self.assertEqual(action, "download")
                destination = Path(command[command.index("--dir") + 1])
                patterns = [pattern for flag, pattern in zip(command, command[1:]) if flag == "--pattern"]
                for asset in files.iterdir():
                    if any(fnmatch.fnmatchcase(asset.name, pattern) for pattern in patterns):
                        shutil.copyfile(asset, destination / asset.name)
                return None

            def seal(platform, tag, assets, update=None):
                plan = release.plan_for(platform, "lineage-view")
                payloads = root / f"payloads-{tag}-{platform}"
                for entry in plan["packages"]:
                    package = payloads / entry
                    package.mkdir(parents=True)
                    (package / release.REQUIRED_CORE_LIBRARIES).write_text("{}\n")
                binary = payloads / owner / f"bin/a4n-source-snapshot-worker{plan['binary_extension']}"
                binary.parent.mkdir()
                binary.write_bytes(tag.encode())
                release.seal(plan, platform, "lineage-view", payloads, root / "modules", assets,
                             f"https://github.com/{repo}/releases/download/{tag}", release.PUBLIC_KEY,
                             int(time.time()) + 86_400, update=update)

            def revision():
                return real_run("git", f"--git-dir={remote}", "rev-parse", publication.REGISTRY_REF, capture=True).strip()

            def snapshot(platform):
                name = f"capabilities-{platform}.signed.json"
                return real_run("git", f"--git-dir={remote}", "show", f"{publication.REGISTRY_REF}:{core}/{name}", capture=True)

            def promote(label, *, update=False):
                stage = root / label
                stage.mkdir()
                publication.publish(repo, core, ROOT, stage,
                                    update_tag=update_tag if update else None, target=target if update else None)

            original = root / "original"
            changes = root / "changes"
            releases[core] = ({"tagName": core, "isDraft": False, "isPrerelease": False}, original)
            releases[update_tag] = ({"tagName": update_tag, "isDraft": True, "isPrerelease": True}, changes)
            with (patch.object(release, "sign_file", sign), patch.object(release, "verify_file", verify),
                  patch.object(publication, "run", run)):
                for platform in release.TARGET_PLATFORMS:
                    seal(platform, core, original)
                promote("bootstrap")
                original_revision = revision()
                baseline_values = {platform: snapshot(platform) for platform in release.TARGET_PLATFORMS}
                baseline_file = root / index_name
                baseline_file.write_text(baseline_values[target], encoding="utf-8")
                seal(target, update_tag, changes, (baseline_file, owner, "0.1.1"))

                archive, = changes.glob("*.zip")
                archive_bytes = archive.read_bytes()
                archive.write_bytes(archive_bytes + b"tampered")
                with self.assertRaises(subprocess.CalledProcessError):
                    promote("tampered", update=True)
                self.assertEqual(revision(), original_revision)
                self.assertEqual(edits, [])
                archive.write_bytes(archive_bytes)

                hook = remote / "hooks/pre-receive"
                hook.write_text("#!/bin/sh\nexit 1\n", encoding="utf-8")
                hook.chmod(0o700)
                with self.assertRaises(subprocess.CalledProcessError):
                    promote("interrupted", update=True)
                self.assertEqual(revision(), original_revision)
                self.assertEqual(edits, [update_tag])
                self.assertEqual(snapshot(target), baseline_values[target])
                hook.unlink()

                promote("resume", update=True)
                updated_revision = revision()
                self.assertNotEqual(updated_revision, original_revision)
                index = json.loads(json.loads(snapshot(target))["index"])
                original_index = json.loads(json.loads(baseline_values[target])["index"])
                before = {entry["id"]: entry for entry in original_index["packages"]}
                after = {entry["id"]: entry for entry in index["packages"]}
                self.assertEqual(after[owner]["version"], "0.1.1")
                self.assertEqual(after["lineage-view"], before["lineage-view"])
                for platform in release.TARGET_PLATFORMS.keys() - {target}:
                    self.assertEqual(snapshot(platform), baseline_values[platform])
                promote("rerun", update=True)
                promote("rerun-core")
                self.assertEqual(revision(), updated_revision)
                self.assertEqual(edits, [update_tag])


if __name__ == "__main__":
    unittest.main()
