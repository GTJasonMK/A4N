#!/usr/bin/env python3
"""Verify deploy-plan compares application inputs with the deployed source snapshot."""

from __future__ import annotations

import hashlib
import json
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]
PLAN = ROOT / "scripts/deploy/deploy-plan.rb"


class DeployPlanTest(unittest.TestCase):
    def setUp(self) -> None:
        self.temp_dir = tempfile.TemporaryDirectory(prefix="a4n-deploy-plan-")
        self.root = Path(self.temp_dir.name)
        package_dirs = {
            "a4n-admin-worker": self.root / "crates/admin/a4n-admin-worker",
            "a4n-agent-worker": self.root / "crates/agent/a4n-agent-worker",
            "a4n-control": self.root / "crates/host/a4n-control",
            "a4n-server": self.root / "crates/host/a4n-server",
            "a4n-theme-read-worker": self.root / "crates/theme/a4n-theme-read-worker",
            "a4n-worker-contract": self.root / "crates/process/a4n-worker-contract",
        }
        for path in [
            *(directory / "src" for directory in package_dirs.values()),
            self.root / "crates/process/a4n-process-catalog",
        ]:
            path.mkdir(parents=True)

        members = [directory.relative_to(self.root).as_posix() for directory in package_dirs.values()]
        (self.root / "Cargo.toml").write_text(
            f'[workspace]\nresolver = "3"\nmembers = {json.dumps(members)}\n'
            '[workspace.dependencies]\n'
            'a4n-worker-contract = { path = "crates/process/a4n-worker-contract" }\n'
            'a4n-agent-worker = { path = "crates/agent/a4n-agent-worker" }\n',
            encoding="utf-8",
        )
        (self.root / "rust-toolchain.toml").write_text('[toolchain]\nchannel = "1.95.0"\n', encoding="utf-8")
        (self.root / ".gitignore").write_text("metadata.json\nstate.json\nplan.json\n", encoding="utf-8")
        for package, package_dir in package_dirs.items():
            dependencies = (
                "\n[dependencies]\na4n-worker-contract = { workspace = true }\n"
                if package in {"a4n-agent-worker", "a4n-control", "a4n-server"}
                else ""
            )
            if package == "a4n-server":
                dependencies += ('a4n-agent-worker = { workspace = true, optional = true }\n'
                                 '\n[features]\ntest-embedded = ["dep:a4n-agent-worker"]\n')
            if package == "a4n-control":
                dependencies += '\n[dev-dependencies]\na4n-agent-worker = { workspace = true }\n'
            package_dir.joinpath("Cargo.toml").write_text(
                f'[package]\nname = "{package}"\nversion = "0.1.0"\nedition = "2024"\n{dependencies}',
                encoding="utf-8",
            )
            package_dir.joinpath("src/lib.rs").write_text("pub fn fixture() {}\n", encoding="utf-8")

        (self.root / "crates/process/a4n-process-catalog/worker-catalog.json").write_text(
            json.dumps(
                [
                    {
                        "name": name,
                        "binary": f"a4n-{name}",
                        "launcher": f"a4n-{name}",
                        "kind": "stateful_worker",
                        "contract_version": "worker-v1",
                        "capability_version": "fixture-v1",
                        "addr_env": "A4N_" + name.upper().replace("-", "_") + "_ADDR",
                        "default_addr": f"127.0.0.1:{port}",
                    }
                    for name, port in (("agent-worker", 47650), ("admin-worker", 47651), ("theme-read-worker", 47652))
                ]
            ),
            encoding="utf-8",
        )
        services = [
            {
                "name": name, "binary": f"a4n-{name}-service", "launcher": f"a4n-{name}-service",
                "capability_version": "fixture-v1", "addr_env": f"A4N_{key}_ADDR",
                "url_env": f"A4N_{key}_URL", "default_addr": f"127.0.0.1:{port}",
            }
            for name, key, port in (("prompt", "PROMPT", 4001), ("embedding-local", "EMBEDDING_LOCAL", 4002))
        ]
        (self.root / "crates/process/a4n-process-catalog/service-catalog.json").write_text(json.dumps(services))
        (self.root / "crates/process/a4n-process-catalog/release-tools.json").write_text(
            json.dumps(
                [
                    {"package": "a4n-control", "binary": "a4n-control"},
                ]
            ),
            encoding="utf-8",
        )
        packages = [
            {"id": "platform", "required": True, "tools": ["a4n-control"],
             "workers": ["admin-worker", "theme-read-worker"]},
            {"id": "agent", "workers": ["agent-worker"]},
            {"id": "prompt-llm-provider", "services": ["prompt"]},
            {"id": "embedding-local", "services": ["embedding-local"]},
            {"id": "qdrant-local", "external_binaries": ["qdrant"]},
        ]
        catalog = self.root / "crates/process/a4n-capability-catalog"
        catalog.mkdir()
        catalog.joinpath("capability-package-catalog.json").write_text(json.dumps({
            "schema_version": 3,
            "packages": [
                dict({"kind": "user", "required": False, "dependencies": [], "workers": [],
                      "services": [], "tools": [], "frontend": []}, **package)
                for package in packages
            ],
            "frontend_modules": [],
        }))
        (self.root / "scripts/lib").mkdir(parents=True)
        for script in ("scripts/release_manifest.rb", "scripts/lib/release-tools.rb", "scripts/lib/common.sh"):
            shutil.copy2(ROOT / script, self.root / script)

        subprocess.run(["cargo", "generate-lockfile", "--offline"], cwd=self.root, check=True,
                       capture_output=True)
        self.run_git("init", "-q")
        self.run_git("config", "user.email", "test@example.invalid")
        self.run_git("config", "user.name", "Deploy Plan Test")
        self.run_git("add", ".")
        self.run_git("commit", "-qm", "fixture")

        self.metadata = self.root / "metadata.json"
        self.metadata.write_bytes(subprocess.check_output(
            ["cargo", "metadata", "--no-deps", "--format-version", "1", "--locked", "--offline"],
            cwd=self.root,
        ))
        self.state = self.root / "state.json"
        self.state.write_text("{}\n", encoding="utf-8")
        self.record_deployment(self.plan("--mode", "full", "--package-set", "agent"))

    def tearDown(self) -> None:
        self.temp_dir.cleanup()

    def run_git(self, *args: str) -> None:
        subprocess.run(["git", *args], cwd=self.root, check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE)

    def record_deployment(self, plan: dict) -> None:
        plan_path = self.root / "plan.json"
        plan_path.write_text(json.dumps(plan), encoding="utf-8")
        subprocess.run(
            ["ruby", str(PLAN), "record", "--plan", str(plan_path), "--output", str(self.state),
             "--release-id", "previous", "--status", "active"],
            check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        )

    def plan(self, *extra: str) -> dict:
        output = self.root / "plan.json"
        subprocess.run(
            [
                "ruby",
                str(PLAN),
                "plan",
                "--root",
                str(self.root),
                "--metadata",
                str(self.metadata),
                "--state",
                str(self.state),
                "--output",
                str(output),
                "--mode",
                "auto",
                "--target",
                "linux-x86_64",
                "--builder",
                "fixture",
                "--cargo-offline",
                "true",
                *extra,
            ],
            check=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        return json.loads(output.read_text(encoding="utf-8"))

    def delta_manifest(self, plan: dict, previous: dict, manifest: dict) -> dict:
        plan_path = self.root / "delta-plan.json"
        manifest_path = self.root / "release-manifest.json"
        output = self.root / "delta.json"
        plan_path.write_text(json.dumps(plan), encoding="utf-8")
        manifest_path.write_text(json.dumps(manifest), encoding="utf-8")
        self.state.write_text(json.dumps({
            "release_id": plan["base_release_id"], "release_manifest": previous,
        }))
        subprocess.run(
            [
                "ruby", str(PLAN), "delta", "--plan", str(plan_path),
                "--manifest", str(manifest_path), "--state", str(self.state), "--output", str(output),
            ],
            check=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        return json.loads(output.read_text(encoding="utf-8"))

    def test_worker_change_rebuilds_only_the_worker(self) -> None:
        worker_source = self.root / "crates/agent/a4n-agent-worker/src/lib.rs"
        worker_source.write_text("pub fn fixture() { println!(\"changed\"); }\n", encoding="utf-8")

        plan = self.plan()

        self.assertEqual(plan["mode"], "delta")
        self.assertIsNone(plan["fallback_reason"])
        self.assertEqual(plan["build_packages"], ["a4n-agent-worker"])
        self.assertIn("bin/a4n-agent-worker", plan["artifact_paths"])
        self.assertEqual(plan["components"][0]["role"], "stateful_worker")
        self.assertEqual(plan["components"][0]["restart"], "component")

    def test_delta_compares_actual_file_hashes_and_rejects_cache_drift(self) -> None:
        database = "bin/services/liba4n_db.so"
        worker = "bin/a4n-agent-worker"
        def manifest(worker_hash, database_hash):
            return {"binaries": [{"path": worker, "sha256": worker_hash}], "tools": [],
                    "runtime_files": [{"path": database, "sha256": database_hash}]}

        plan = {
            "artifact_paths": [worker],
            "replaceable_runtime_paths": [],
            "payloads": [],
            "base_release_id": "base",
        }
        previous = manifest("a" * 64, "a" * 64)
        unchanged_db = self.delta_manifest(plan, previous, manifest("b" * 64, "a" * 64))
        self.assertEqual([entry["path"] for entry in unchanged_db["files"]], [worker])

        candidate = manifest("a" * 64, "b" * 64)
        with self.assertRaises(subprocess.CalledProcessError) as raised:
            self.delta_manifest(plan, previous, candidate)
        self.assertIn(b"outside the delta plan", raised.exception.stderr)
        plan["replaceable_runtime_paths"] = [database]
        changed_db = self.delta_manifest(plan, previous, candidate)
        self.assertEqual(
            changed_db["files"], [{"kind": "file", "path": database}],
        )

    def test_delta_file_list_is_the_complete_payload_selection(self) -> None:
        manifest = {"binaries": [], "tools": [], "runtime_files": []}
        plan = {"artifact_paths": [], "replaceable_runtime_paths": [], "payloads": ["static"],
                "base_release_id": "base"}
        delta = self.delta_manifest(plan, manifest, manifest)
        self.assertEqual(delta["files"], [{"kind": "directory", "path": "static"}])

    def test_old_linkage_requires_one_full_rebuild(self) -> None:
        state = json.loads(self.state.read_text())
        state.pop("runtime_layout_version")
        self.state.write_text(json.dumps(state))
        migrated = self.plan()
        self.assertEqual(migrated["mode"], "full")
        self.assertEqual(migrated["fallback_reason"], "cloud Rust runtime layout changed")
        self.record_deployment(migrated)
        self.assertEqual(self.plan()["mode"], "noop")

    def test_delta_cache_checks_only_artifacts_that_will_be_reused(self) -> None:
        state = json.loads(self.state.read_text())
        programs = self.plan()["release_paths"]
        paths = programs + ["bin/services/liba4n_db.so", "bin/services/libstd-fixture.so", "bin/services/qdrant"]
        entries = [{"path": path, "sha256": hashlib.sha256(path.encode()).hexdigest()} for path in paths]
        state["release_manifest"] = {"capability_packages": ["platform", "agent", "qdrant-local"],
                                     "binaries": entries[:len(programs)], "tools": [],
                                     "runtime_files": entries[len(programs):]}
        self.state.write_text(json.dumps(state))
        cache = self.root / "build-cache"
        (cache / "bin/services").mkdir(parents=True)
        (self.root / ".git/info/exclude").write_text("/build-cache/\n")
        for path in paths:
            if path != "bin/a4n-agent-worker":
                (cache / path).write_text(path)

        (self.root / "crates/agent/a4n-agent-worker/src/lib.rs").write_text("pub fn updated() {}\n")
        plan = self.plan("--build-cache", str(cache))
        self.assertEqual(plan["mode"], "delta")
        self.assertEqual(plan["build_packages"], ["a4n-agent-worker"])
        for path in ("bin/services/liba4n_db.so", "bin/services/qdrant"):
            with self.subTest(path=path):
                (cache / path).write_text("unexpected runtime bytes")
                plan = self.plan("--build-cache", str(cache))
                self.assertEqual(plan["mode"], "full")
                self.assertEqual(plan["fallback_reason"], "local build cache does not match the active release")
                (cache / path).write_text(path)

    def test_core_worker_change_keeps_the_shared_database_build_roots(self) -> None:
        worker_source = self.root / "crates/admin/a4n-admin-worker/src/lib.rs"
        worker_source.write_text("pub fn updated() {}\n")

        plan = self.plan()
        self.assertEqual(plan["mode"], "delta")
        self.assertEqual(plan["build_packages"], ["a4n-admin-worker", "a4n-theme-read-worker"])
        self.assertEqual(plan["replaceable_runtime_paths"], ["bin/services/liba4n_db.so"])

    def test_shared_worker_contract_change_is_full_for_protocol_compatibility(self) -> None:
        contract = self.root / "crates/process/a4n-worker-contract/src/lib.rs"
        contract.write_text("pub fn fixture() { println!(\"contract\"); }\n", encoding="utf-8")

        plan = self.plan()

        self.assertEqual(plan["mode"], "full")
        self.assertIn("full-restart package or protocol", plan["fallback_reason"])

    def test_rust_toolchain_change_rebuilds_the_release_as_one_abi_set(self) -> None:
        toolchain = self.root / "rust-toolchain.toml"
        toolchain.write_text('[toolchain]\nchannel = "1.96.0"\n', encoding="utf-8")

        plan = self.plan()

        self.assertEqual(plan["mode"], "full")
        self.assertIn("Rust toolchain changed", plan["fallback_reason"])

    def test_committed_worker_change_is_delta_from_the_deployed_content(self) -> None:
        source = self.root / "crates/agent/a4n-agent-worker/src/lib.rs"
        source.write_text('pub fn fixture() { println!("committed"); }\n', encoding="utf-8")
        self.run_git("add", ".")
        self.run_git("commit", "-qm", "change worker")

        plan = self.plan()

        self.assertEqual(plan["mode"], "delta")
        self.assertEqual(plan["build_packages"], ["a4n-agent-worker"])
        self.assertFalse(plan["dirty"])

    def test_deployed_dirty_content_can_be_committed_or_reverted(self) -> None:
        source = self.root / "crates/agent/a4n-agent-worker/src/lib.rs"
        original = source.read_text(encoding="utf-8")
        source.write_text('pub fn fixture() { println!("deployed dirty"); }\n', encoding="utf-8")
        deployed = self.plan()
        self.record_deployment(deployed)

        self.assertEqual(self.plan()["mode"], "noop")
        self.assertTrue(self.plan()["dirty"])
        self.run_git("add", ".")
        self.run_git("commit", "-qm", "commit already deployed content")
        self.assertEqual(self.plan()["mode"], "noop")

        source.write_text(original, encoding="utf-8")
        plan = self.plan()
        self.assertEqual(plan["mode"], "delta")
        self.assertEqual(plan["build_packages"], ["a4n-agent-worker"])

    def test_untracked_and_deleted_paths_are_compared_without_splitting_names(self) -> None:
        source = self.root / "crates/agent/a4n-agent-worker/src/extra space\nfile.rs"
        source.write_text("pub fn extra() {}\n", encoding="utf-8")
        plan = self.plan()
        self.assertEqual(plan["mode"], "delta")
        self.assertEqual(plan["build_packages"], ["a4n-agent-worker"])
        self.assertIn(str(source.relative_to(self.root)), plan["changed_paths"])
        self.record_deployment(plan)
        self.assertEqual(self.plan()["mode"], "noop")

        source.unlink()
        plan = self.plan()
        self.assertEqual(plan["mode"], "delta")
        self.assertIn(str(source.relative_to(self.root)), plan["changed_paths"])

    def test_committed_frontend_change_only_rebuilds_static_payload(self) -> None:
        source = self.root / "frontend/src/main.ts"
        source.parent.mkdir(parents=True)
        source.write_text('console.log("frontend");\n', encoding="utf-8")
        self.run_git("add", ".")
        self.run_git("commit", "-qm", "add frontend")

        plan = self.plan()
        self.assertEqual(plan["mode"], "delta")
        self.assertEqual(plan["build_packages"], [])
        self.assertEqual(plan["payloads"], ["static"])

    def test_documentation_and_test_changes_do_not_force_deployment(self) -> None:
        for relative in ("README.md", "docs/guide.md", "frontend/e2e/smoke.mjs", "scripts/tests/fixture.py"):
            with self.subTest(relative=relative):
                source = self.root / relative
                source.parent.mkdir(parents=True, exist_ok=True)
                source.write_text("fixture\n", encoding="utf-8")

                plan = self.plan()

                self.assertEqual(plan["mode"], "noop")
                self.assertNotIn(relative, plan["changed_paths"])

    def test_development_script_changes_do_not_force_cloud_deployment(self) -> None:
        watcher = self.root / "scripts/dev/watch-runtime-workers.sh"
        watcher.parent.mkdir(parents=True)
        watcher.write_text("echo development-only\\n", encoding="utf-8")

        plan = self.plan()

        self.assertEqual(plan["mode"], "noop")
        self.assertNotIn(str(watcher.relative_to(self.root)), plan["changed_paths"])

    def test_unknown_inputs_are_recorded_even_outside_the_old_fingerprint_scope(self) -> None:
        source = self.root / "frontend/vite.config.ts"
        source.parent.mkdir(parents=True)
        source.write_text("export default {};\n", encoding="utf-8")
        plan = self.plan()
        self.assertEqual(plan["mode"], "full")
        self.record_deployment(plan)
        self.assertEqual(self.plan()["mode"], "noop")

        source.write_text('export default { base: "/changed/" };\n', encoding="utf-8")
        self.run_git("add", ".")
        self.run_git("commit", "-qm", "change build input")
        self.assertEqual(self.plan()["mode"], "full")

    def test_old_deployment_state_requires_one_full_build(self) -> None:
        self.state.write_text(json.dumps({"release_id": "previous"}), encoding="utf-8")
        plan = self.plan()
        self.assertEqual(plan["mode"], "full")
        self.assertIn("source snapshot", plan["fallback_reason"])
        self.record_deployment(plan)
        self.assertEqual(self.plan()["mode"], "noop")

    def test_invalid_source_snapshot_fails_explicitly(self) -> None:
        state = json.loads(self.state.read_text(encoding="utf-8"))
        for snapshot in ({"Cargo.toml": "invalid-digest"}, {"../outside": "0" * 64}, []):
            with self.subTest(snapshot=snapshot):
                state["source_files"] = snapshot
                self.state.write_text(json.dumps(state), encoding="utf-8")
                with self.assertRaises(subprocess.CalledProcessError) as raised:
                    self.plan()
                self.assertIn(b"source snapshot", raised.exception.stderr)

    def test_missing_remote_state_seeds_full_release(self) -> None:
        self.state.write_text("{}\n", encoding="utf-8")

        plan = self.plan()

        self.assertEqual(plan["mode"], "full")
        self.assertEqual(plan["fallback_reason"], "remote deployment state is missing")
        self.assertEqual(plan["capability_packages"], ["platform"])
        self.assertEqual(plan["release_paths"], ["bin/a4n-admin-worker", "bin/a4n-control",
                                                 "bin/a4n-server", "bin/a4n-theme-read-worker"])
        self.assertEqual(plan["payloads"], ["static"])

    def test_existing_site_inherits_the_live_manifest_and_can_narrow_the_selection(self) -> None:
        state = json.loads(self.state.read_text())
        state["release_manifest"] = {"capability_packages": ["platform", "agent"]}
        state["capability_packages"] = ["platform"]
        state["installed_release_id"] = state["release_id"]
        self.state.write_text(json.dumps(state))

        self.assertEqual(self.plan()["mode"], "noop")
        narrowed = self.plan("--package-set", "core")
        self.assertEqual(narrowed["mode"], "full")
        self.assertEqual(narrowed["fallback_reason"], "capability package selection changed")
        self.assertNotIn("bin/a4n-agent-worker", narrowed["release_paths"])

    def test_legacy_site_keeps_processes_without_adding_unbundled_qdrant(self) -> None:
        state = json.loads(self.state.read_text())
        state["installed_release_id"] = state["release_id"]
        state["release_manifest"] = {"runtime_files": [{"name": "libonnxruntime.so.1"}]}
        self.state.write_text(json.dumps(state))

        plan = self.plan()

        self.assertEqual(plan["mode"], "full")
        self.assertEqual(plan["capability_packages"], ["platform", "agent", "prompt-llm-provider", "embedding-local"])
        self.assertEqual(plan["payloads"], ["static", "prompts", "onnxruntime"])

    def test_unselected_worker_and_runtime_inputs_do_not_trigger_a_deployment(self) -> None:
        self.record_deployment(self.plan("--package-set", "core"))
        for relative in ("crates/agent/a4n-agent-worker/src/lib.rs", "prompts/_registry.yaml",
                         "tools/onnxruntime/VERSION", "tools/qdrant/VERSION"):
            path = self.root / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("changed\n")

        self.assertEqual(self.plan()["mode"], "noop")
        self.assertEqual(self.plan("--package-set", "embedding-local")["payloads"], ["static", "onnxruntime"])

    def test_public_origin_change_is_full(self) -> None:
        self.state.write_text(
            json.dumps({"release_id": "previous", "public_app_url": "https://old.test/a4n"}),
            encoding="utf-8",
        )

        plan = self.plan("--public-app-url", "https://new.test/a4n")

        self.assertEqual(plan["mode"], "full")
        self.assertEqual(plan["fallback_reason"], "public app URL changed")


if __name__ == "__main__":
    unittest.main()
