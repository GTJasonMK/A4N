import base64
import copy
import hashlib
import json
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
from zipfile import ZIP_STORED, ZIP_ZSTANDARD, ZipFile

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
import release_capabilities as release


class CapabilityReleaseTest(unittest.TestCase):
    def test_native_inventory_reads_core_library_names_on_macos_and_windows(self):
        for target, output, required in (
            ("aarch64-apple-darwin", ["service:\n\t@rpath/liba4n_db.dylib (compatibility version 0.0.0, current version 0.0.0)\n\t/usr/lib/libSystem.B.dylib (compatibility version 1.0.0, current version 1.0.0)"], {"liba4n_db.dylib"}),
            ("x86_64-pc-windows-msvc", ["C:/rust\n", "Import {\n  Name: Std-123ABC.dll\n}\nDelayImport {\n  Name: a4n_db.dll\n}\nImport {\n  Name: bcrypt.dll\n}\n"], {"std-123abc.dll", "a4n_db.dll"}),
        ):
            with self.subTest(target=target), patch.object(release.subprocess, "check_output", side_effect=output):
                self.assertEqual(release.runtime_dependencies(target, Path("service")), required)

    def test_delivery_counts_one_archive_per_owner_and_checks_each_installer_format(self):
        target = "x86_64-unknown-linux-gnu"
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            installers = root / "installers"
            installers.mkdir()
            (installers / "a4n.deb").write_bytes(b"deb")
            (installers / "a4n.rpm").write_bytes(b"rpm!")
            offline = installers / "offline"
            offline.mkdir()
            (offline / "a4n-offline.deb").write_bytes(b"full deb")
            (offline / "a4n-offline.rpm").write_bytes(b"full rpm")
            sizes = {}
            for owner in release.plan_for(target, "full")["packages"]:
                archive = root / f"capability-{target}-{owner}.zip"
                with ZipFile(archive, "w") as bundle:
                    bundle.writestr(owner, owner)
                sizes[owner] = {"archive": release.archive_info(archive), "file_bytes": len(owner)}
            (root / f"capability-sizes-{target}.json").write_text(json.dumps(sizes), encoding="utf-8")

            old_format = release.measure_delivery(target, installers, root)
            report = release.measure_delivery(target, installers, root, offline)
            self.assertEqual(release.check_delivery_growth(report, old_format), [])
            with self.assertRaisesRegex(ValueError, "full offline installer size baseline"):
                release.check_delivery_growth(old_format, report)
            self.assertEqual(report["full_offline_installers"]["deb"]["bytes"], len(b"full deb"))
            selections = report["selections"]
            self.assertEqual(selections["core"]["download_bytes"], {"deb": 3, "rpm": 4})
            self.assertEqual(selections["novel"], selections["core"])
            self.assertEqual(selections["full"]["optional_zip_bytes"],
                             sum(size["archive"]["bytes"] for size in sizes.values()))
            self.assertEqual(selections["video"]["optional_owners"].count("source-snapshot-reader"), 1)
            self.assertNotIn("lineage-view", selections["video"]["optional_owners"])
            self.assertEqual(selections["video"]["download_bytes"]["rpm"],
                             4 + selections["video"]["optional_zip_bytes"])

            changed = copy.deepcopy(report)
            changed["selections"]["full"]["download_bytes"]["rpm"] += 1024**2
            self.assertEqual(release.check_delivery_growth(changed, report), [])
            changed["selections"]["full"]["download_bytes"]["rpm"] += 1
            self.assertRegex(release.check_delivery_growth(changed, report)[0], r"^full \(rpm\):")
            changed = copy.deepcopy(report)
            changed["full_offline_installers"]["deb"]["bytes"] += 1024**2 + 1
            self.assertRegex(release.check_delivery_growth(changed, report)[0], r"^full-offline \(deb\):")
            (root / f"capability-{target}-video.zip").write_bytes(b"incomplete")
            with self.assertRaisesRegex(ValueError, "does not match.*video.zip"):
                release.measure_delivery(target, installers, root)

    def test_full_offline_installer_must_contain_every_signed_archive(self):
        for target, library in [
            ("x86_64-unknown-linux-gnu", "liba4n_db.so"),
            ("x86_64-pc-windows-msvc", "a4n_db.dll"),
            ("aarch64-apple-darwin", "liba4n_db.dylib"),
        ]:
            with self.subTest(target=target), tempfile.TemporaryDirectory() as directory:
                runtime = Path(directory)
                assets = runtime / "assets"
                embedded = runtime / "capabilities"
                assets.mkdir()
                embedded.mkdir()
                (runtime / library).write_bytes(b"core database")
                digest = hashlib.sha256(b"core database").hexdigest()
                index = f"capabilities-{target}.json"
                video = f"capability-{target}-video.zip"
                owners = release.plan_for(target, "full")["packages"]
                index_data = json.dumps({"packages": [
                    {"id": owner, "required_core_libraries": {library: digest} if owner == "video" else {}}
                    for owner in owners
                ]}).encode()
                files = {f"capability-{target}-{owner}.zip": owner.encode() for owner in owners}
                files.update({index: index_data, f"{index}.sig": b"signature"})
                for name, data in files.items():
                    (assets / name).write_bytes(data)
                    if name != video:
                        (embedded / name).write_bytes(data)
                def verify():
                    release.verify_full_offline_files(target, embedded, assets, runtime)

                with self.assertRaisesRegex(ValueError, "full offline capability layout"):
                    verify()
                (embedded / video).write_bytes(b"wrong archive")
                with self.assertRaisesRegex(ValueError, "differs from the signed offline payload"):
                    verify()
                (embedded / video).write_bytes(files[video])
                verify()
                (runtime / library).write_bytes(b"other database")
                with self.assertRaisesRegex(ValueError, f"video requires a different Core library: {library}"):
                    verify()

    def test_release_checks_core_and_offline_installers_with_versioned_signatures(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            assets = root / "assets"
            assets.mkdir()
            notes, migrations, latest = (root / name for name in ("notes.md", "migrations.json", "latest.json"))
            notes.write_text("release\n", encoding="utf-8")
            migrations.write_text("[]\n", encoding="utf-8")
            config, public, secret = (root / name for name in ("tauri.json", "test.pub", "test.key"))
            subprocess.run(["minisign", "-G", "-W", "-p", public, "-s", secret], check=True, capture_output=True)
            config.write_text(json.dumps({"plugins": {"updater": {
                "pubkey": base64.b64encode(public.read_bytes()).decode(), "requireSignedVersion": True,
            }}}), encoding="utf-8")

            def sign(asset, comment):
                signature = asset.with_name(f"{asset.name}.sig")
                subprocess.run(["minisign", "-S", "-s", secret, "-m", asset, "-x", signature, "-t", comment],
                               check=True, capture_output=True)
                signature.write_bytes(base64.b64encode(signature.read_bytes()))

            for suffix in (".deb", ".rpm", ".app.tar.gz", ".msi", ".dmg",
                           "-offline.deb", "-offline.rpm", "-offline.msi", "-offline.dmg"):
                asset = assets / f"a4n{suffix}"
                asset.write_bytes(asset.name.encode())
                sign(asset, f"timestamp:1\tfile:{asset.name}\tversion:1.2.3")
            generate = [
                "ruby", ROOT / "scripts/release_update_manifest.rb", "--version", "1.2.3", "--tag", "v1.2.3",
                "--repository", "a4n/project", "--assets", assets, "--notes", notes, "--migrations", migrations,
                "--output", latest,
            ]
            check = [
                "ruby", ROOT / "scripts/checks/check-updater-release.rb", "--version", "1.2.3", "--tag", "v1.2.3",
                "--repository", "a4n/project", "--assets", assets, "--manifest", latest, "--tauri-config", config,
            ]
            subprocess.run(generate, check=True)
            platforms = json.loads(latest.read_text())["platforms"]
            self.assertEqual({platform: row["url"].rsplit("/", 1)[-1] for platform, row in platforms.items()}, {
                "windows-x86_64-msi": "a4n.msi", "darwin-aarch64-app": "a4n.app.tar.gz",
                "linux-x86_64-deb": "a4n.deb", "linux-x86_64-rpm": "a4n.rpm",
            })
            subprocess.run(check, check=True, capture_output=True)

            def rejected(message):
                result = subprocess.run(check, text=True, capture_output=True)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(message, result.stderr)

            offline = assets / "a4n-offline.msi"
            offline.unlink()
            rejected("expected one offline .msi installer")
            offline.write_bytes(b"modified")
            rejected("signature verification failed for a4n-offline.msi")
            offline.write_bytes(offline.name.encode())

            deb = assets / "a4n.deb"
            sign(deb, "timestamp:1\tfile:a4n.deb")
            subprocess.run(generate, check=True)
            rejected("signature version mismatch for a4n.deb")

    def test_stage_and_seal_share_providers_and_publish_only_complete_archives(self):
        target = "x86_64-unknown-linux-gnu"
        package_set = "video,canvas,vector-rag,qdrant-local,embedding-api,embedding-local"
        plan = release.plan_for(target, package_set)
        with tempfile.TemporaryDirectory(dir=ROOT, prefix="capability-release-") as directory:
            root = Path(directory)
            binaries = root / "binaries"
            binaries.mkdir()
            modules = root / "modules"
            for owner in plan["packages"].values():
                for name in release.binary_payloads(owner, target, plan["binary_extension"]).values():
                    path = binaries / name
                    self.assertFalse(path.exists(), name)
                    path.write_bytes(name.encode())
                for module in owner["frontend"]:
                    path = modules / f"frontend/{module}/module.js"
                    path.parent.mkdir(parents=True)
                    path.write_text("export default function Page() {}\n", encoding="utf-8")

            payloads = root / "payloads"
            database = "liba4n_db.so"
            standard = "libstd-a4f.so"
            core_libraries = {}
            for name in (database, standard):
                (binaries / name).write_bytes(name.encode())
                core_libraries[name] = hashlib.sha256(name.encode()).hexdigest()

            def fixture_imports(_target, path):
                if path.name.startswith("a4n-video-record-worker-"):
                    return {database}
                return {standard} if path.name == database else set()

            with (patch.object(release, "runtime_dependencies", fixture_imports),
                  patch.object(release, "verify_linux_runtime_links")):
                release.stage(plan, target, binaries, payloads)
            assets = root / "assets"

            def sign_fixture(path, _key):
                Path(f"{path}.sig").write_text("fixture signature\n", encoding="utf-8")

            def seal(output=assets, *, store_for_installer=False):
                release.seal(
                    plan, target, package_set, payloads, modules, output,
                    "https://packages.example.invalid", root / "fixture.pub", 4_102_444_800,
                    store_for_installer=store_for_installer,
                )

            video = modules / "frontend/video/module.js"
            module_bytes = video.read_bytes()
            video.unlink()
            with patch.object(release, "sign_file", sign_fixture):
                with self.assertRaisesRegex(ValueError, "video/module.js"):
                    seal()
                self.assertEqual(list(assets.iterdir()), [])
                video.write_bytes(module_bytes)
                seal()

            index = json.loads((assets / f"capabilities-{target}.json").read_text())
            packages = {record["id"]: record for record in index["packages"]}
            self.assertEqual(set(packages), set(plan["packages"]))
            self.assertIn("video-provider", packages)
            self.assertNotIn("lineage-view", packages)
            for owner, runtime in [
                ("source-snapshot-reader", {"bin/a4n-source-snapshot-worker"}),
                ("video-provider", {"bin/a4n-video-service"}),
                ("embedding-api-provider", {"bin/a4n-embedding-service"}),
                ("embedding-local-provider", {
                    "bin/a4n-embedding-local-service", "bin/services/libonnxruntime.so.1",
                }),
                ("rag-provider", {"bin/a4n-rag-service"}),
                ("qdrant-local", {"bin/services/qdrant", "licenses/qdrant.txt"}),
            ]:
                with ZipFile(assets / f"capability-{target}-{owner}.zip") as bundle:
                    self.assertEqual(set(bundle.namelist()), runtime | {
                        release.MANIFEST, f"{release.MANIFEST}.sig",
                    })
            for package_id, record in packages.items():
                owner = plan["packages"][package_id]
                archive = assets / f"capability-{target}-{package_id}.zip"
                self.assertEqual(record["archive_sha256"], hashlib.sha256(archive.read_bytes()).hexdigest())
                with ZipFile(archive) as bundle:
                    manifest_bytes = bundle.read(release.MANIFEST)
                    self.assertEqual(record["manifest_sha256"], hashlib.sha256(manifest_bytes).hexdigest())
                    manifest = json.loads(manifest_bytes)
                    self.assertEqual(manifest["package_ids"], [package_id])
                    expected_libraries = core_libraries if package_id == "video" else {}
                    self.assertEqual(manifest["required_core_libraries"], expected_libraries)
                    self.assertEqual(record["required_core_libraries"], expected_libraries)
                    self.assertCountEqual(bundle.namelist(), [
                        release.MANIFEST, f"{release.MANIFEST}.sig",
                        *(entry["path"] for entry in manifest["files"]),
                    ])
                    for entry in bundle.infolist():
                        self.assertTrue(stat.S_ISREG(entry.external_attr >> 16))
                        self.assertEqual(entry.compress_type, ZIP_ZSTANDARD)
                    for file in manifest["files"]:
                        self.assertEqual(hashlib.sha256(bundle.read(file["path"])).hexdigest(), file["sha256"])
                    extension = plan["binary_extension"]
                    for binary in owner["binaries"]:
                        entry = bundle.getinfo(f"bin/{binary}{extension}")
                        self.assertEqual(stat.S_IMODE(entry.external_attr >> 16), 0o755)
                    for binary in owner["external_binaries"]:
                        entry = bundle.getinfo(f"bin/services/{binary}{extension}")
                        self.assertEqual(stat.S_IMODE(entry.external_attr >> 16), 0o755)

            installer_assets = root / "installer-assets"
            with patch.object(release, "sign_file", sign_fixture):
                seal(installer_assets, store_for_installer=True)
            installer_index = json.loads((installer_assets / f"capabilities-{target}.json").read_text())
            self.assertCountEqual((entry["id"] for entry in installer_index["packages"]), packages)
            for entry in installer_index["packages"]:
                package_id = entry["id"]
                name = f"capability-{target}-{package_id}.zip"
                stored = installer_assets / name
                self.assertEqual(entry["archive_sha256"], release.archive_info(stored)["sha256"])
                self.assertEqual(entry["manifest_sha256"], packages[package_id]["manifest_sha256"])
                with ZipFile(stored) as offline, ZipFile(assets / name) as online:
                    self.assertEqual(offline.namelist(), online.namelist())
                    for member in offline.infolist():
                        self.assertEqual(member.compress_type, ZIP_STORED)
                        self.assertEqual(member.external_attr, online.getinfo(member.filename).external_attr)
                        self.assertEqual(offline.read(member), online.read(member.filename))

            core = root / "core"
            core_bin = core / "bin"
            core_bin.mkdir(parents=True)
            selection = json.loads(release.release_manifest("selection", "--package-set", "core", capture=True))
            for binary in selection["tools"]:
                (core_bin / binary).write_bytes(binary.encode())
            libraries = core_bin / "services"
            libraries.mkdir()
            for name in core_libraries:
                (libraries / name).write_bytes(name.encode())
            release.release_manifest(
                "generate", "--package-root", core, "--package-set", "core",
                "--package", "a4n-server", "--target", "linux-x86_64",
                "--output", core / "release-manifest.json",
            )
            archive = assets / f"capability-{target}-video.zip"
            valid_archive = archive.read_bytes()
            archive.write_bytes(valid_archive + b"corrupt")
            with patch.object(release, "verify_file"):
                with self.assertRaisesRegex(ValueError, "archive hash"):
                    release.embed_offline(target, assets, core, root / "fixture.pub")
                self.assertFalse((core / "capabilities").exists())
                archive.write_bytes(valid_archive)
                release.embed_offline(target, assets, core, root / "fixture.pub")
            self.assertEqual((core / "capabilities" / archive.name).read_bytes(), valid_archive)
            self.assertCountEqual((item.name for item in (core / "capabilities").iterdir()), [
                f"capabilities-{target}.json", f"capabilities-{target}.json.sig",
                *(f"capability-{target}-{package_id}.zip" for package_id in packages),
            ])
            self.assertCountEqual((item.name for item in core_bin.iterdir() if item.is_file()), selection["tools"])
            desktop = root / "desktop"
            desktop.mkdir()
            with patch.object(release, "verify_file"):
                with self.assertRaisesRegex(ValueError, "incompatible"):
                    release.stage_offline(target, assets, desktop / "capabilities", root / "fixture.pub",
                                          {**plan, "protocol_version": plan["protocol_version"] + 1}, core_libraries)
                with self.assertRaisesRegex(ValueError, "video requires a different Core library"):
                    release.stage_offline(target, assets, desktop / "capabilities", root / "fixture.pub",
                                          plan, {**core_libraries, database: "0" * 64})
                self.assertEqual(list(desktop.iterdir()), [])
                release.stage_offline(target, assets, desktop / "capabilities", root / "fixture.pub",
                                      release.plan_for(target, "core"), core_libraries)
            self.assertEqual(
                {item.name: item.read_bytes() for item in (desktop / "capabilities").iterdir()},
                {item.name: item.read_bytes() for item in (core / "capabilities").iterdir()},
            )

            selected = root / "selected"
            with patch.object(release, "verify_file"):
                with self.assertRaisesRegex(ValueError, "selected optional dependency closure"):
                    release.stage_offline(target, assets, selected, root / "fixture.pub", plan, core_libraries, "agent")
                self.assertFalse(selected.exists())
                # An unselected archive is not needed to prepare the offline selection.
                (assets / f"capability-{target}-qdrant-local.zip").unlink()
                release.stage_offline(target, assets, selected, root / "fixture.pub", plan, core_libraries, "video")
            self.assertEqual((selected / f"capabilities-{target}.json").read_bytes(),
                             (assets / f"capabilities-{target}.json").read_bytes())
            owners = release.plan_for(target, "video")["packages"]
            self.assertEqual(json.loads((selected / "selection.json").read_text()), sorted(owners))
            self.assertCountEqual((item.name for item in selected.glob("*.zip")), [
                f"capability-{target}-{owner}.zip" for owner in owners
            ])

    def test_capability_manifest_rejects_core_process_and_shared_runtime_duplicates(self):
        target = "x86_64-unknown-linux-gnu"
        for relative in ("bin/a4n-server", "bin/services/liba4n_db.so"):
            with self.subTest(relative=relative), tempfile.TemporaryDirectory(
                dir=ROOT, prefix="capability-core-duplicate-"
            ) as directory:
                root = Path(directory)
                package = root / "package"
                path = package / relative
                path.parent.mkdir(parents=True)
                path.write_bytes(b"Core artifact")
                result = subprocess.run(
                    [
                        "ruby", ROOT / "scripts/release_manifest.rb", "bundle-manifest",
                        "--package-root", package, "--package-set", "video",
                        "--target", target, "--capability-only", "--owned-package", "video",
                        "--version", "0.1.0", "--output", package / release.MANIFEST,
                    ], cwd=ROOT, text=True, capture_output=True,
                )
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("capability bundle contains Core artifacts", result.stderr)

    def test_seal_update_releases_one_owner_against_its_signed_base_index(self):
        target = "x86_64-unknown-linux-gnu"
        package_set = "lineage-view"
        owner = "source-snapshot-reader"
        plan = release.plan_for(target, package_set)
        index_name = f"capabilities-{target}.json"
        with tempfile.TemporaryDirectory(dir=ROOT / "target") as directory:
            root = Path(directory)
            payloads = root / "payloads"
            baseline = root / "baseline"
            updated = root / "updated"
            requirements = {"liba4n_db.so": "a" * 64}
            for package in plan["packages"]:
                work = payloads / package
                work.mkdir(parents=True)
                (work / release.REQUIRED_CORE_LIBRARIES).write_text(json.dumps(
                    requirements if package == owner else {},
                ))
            program = payloads / owner / "bin/a4n-source-snapshot-worker"
            program.parent.mkdir()
            program.write_bytes(b"original program")
            public_key = root / "fixture.pub"

            def sign_fixture(path, _key):
                path.with_name(f"{path.name}.sig").write_text("fixture signature\n")

            def seal(output, update=None):
                release.seal(plan, target, package_set, payloads, root / "modules", output,
                             "https://packages.example.invalid", public_key, 4_102_444_800,
                             update=update)

            with (patch.object(release, "sign_file", sign_fixture),
                  patch.object(release, "verify_file") as verify):
                seal(baseline)
                previous_bytes = (baseline / index_name).read_bytes()
                previous = json.loads(previous_bytes)
                program.write_bytes(b"updated program")
                update = (baseline / index_name, owner, "0.1.1")
                seal(updated, update)
                verify.assert_called_once()
                self.assertEqual(verify.call_args.args[2], public_key)

                after = json.loads((updated / index_name).read_bytes())
                self.assertEqual(after["core_version"], previous["core_version"])
                self.assertGreater(after["generated_at"], previous["generated_at"])
                before_packages = {row["id"]: row for row in previous["packages"]}
                after_packages = {row["id"]: row for row in after["packages"]}
                self.assertEqual(after_packages.keys(), before_packages.keys())
                self.assertEqual(after_packages["lineage-view"], before_packages["lineage-view"])
                record = after_packages[owner]
                self.assertEqual(record["version"], "0.1.1")
                self.assertEqual(record["required_core_libraries"], requirements)
                archive, = updated.glob("*.zip")
                self.assertEqual({path.name for path in updated.iterdir()}, {
                    index_name, f"{index_name}.sig", archive.name, f"{archive.name}.sig",
                })
                self.assertTrue(archive.name.endswith(f"-{record['archive_sha256']}.zip"))
                self.assertTrue(record["archive_url"].endswith(f"/{archive.name}"))
                with ZipFile(archive) as bundle:
                    self.assertEqual(bundle.read("bin/a4n-source-snapshot-worker"), b"updated program")
                self.assertEqual((baseline / index_name).read_bytes(), previous_bytes)

                rejected = root / "incompatible"
                (payloads / owner / release.REQUIRED_CORE_LIBRARIES).write_text(json.dumps(
                    {"liba4n_db.so": "b" * 64},
                ))
                with self.assertRaises(subprocess.CalledProcessError):
                    seal(rejected, update)
                self.assertEqual(list(rejected.iterdir()), [])

                verify.side_effect = subprocess.CalledProcessError(1, "minisign")
                with self.assertRaises(subprocess.CalledProcessError):
                    seal(rejected, update)
                self.assertEqual(list(rejected.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
