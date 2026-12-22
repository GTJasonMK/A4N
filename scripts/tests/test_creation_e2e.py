import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

from run_creation_e2e import (
    BROWSER_FEATURE_SPECS, FULL_GENERATION_SUITES, ROOT, RunnerError, STAGES, acceptance_passed,
    acceptance_result, authorize_browser_mock_embedding, build_cache_paths, files_fingerprint, frontend_fingerprint,
    full_generation_matrix_report, read_all_workflows_report, read_suite_report,
    selected_browser_specs, should_clean_build_target, snapshot_source,
    selected_suites, source_fingerprint, stop_owned_workers, stop_postgres,
    process_tools, install_prebundled_fixture, verify_agent_host_boundary, REMOVED_AGENT_HOST_CALLBACKS,
    inject_optional_startup_failure, verify_optional_startup_isolation,
    verify_video_worker_lifecycle,
    refresh_snapshot_build_times,
)
from run_browser_full_project_e2e import secure_mkdir, stop_process, tail


class CreationAcceptanceTest(unittest.TestCase):
    def test_queued_snapshot_refreshes_compile_inputs_without_changing_bytes(self):
        source = self.scratch()
        path = source / "crates/fixture/src/lib.rs"
        path.parent.mkdir(parents=True)
        path.write_text("pub fn fixture() {}\n")
        os.utime(path, (1, 1))
        fingerprint = files_fingerprint(source, [path])
        refresh_snapshot_build_times(source)
        self.assertGreater(path.stat().st_mtime, 1)
        self.assertEqual(files_fingerprint(source, [path]), fingerprint)

    def test_video_acceptance_stops_the_director_and_preserves_media_playback(self):
        directory = self.scratch()
        video = directory / "fixture.mp4"
        video.write_bytes(b"video")
        responses = [{"id": 1}, {"video": {"id": 2}},
                     {"data_base64": "dmlkZW8=", "mime_type": "video/mp4"},
                     {"state": "completed", "operation_id": "disable"},
                     {"data_base64": "dmlkZW8=", "mime_type": "video/mp4"},
                     {"video": {"id": 3}},
                     {"data_base64": "dmlkZW8=", "mime_type": "video/mp4"},
                     {"state": "completed", "operation_id": "enable"}]
        with patch("run_creation_e2e.checked", side_effect=[({"data": value}, {}) for value in responses]) as request, \
             patch("run_creation_e2e.unique_process_id", side_effect=[42, 43, 43, 44, 43]), \
             patch("run_creation_e2e.process_ids", return_value=[]):
            report = verify_video_worker_lifecycle(Mock(), directory, video)
        self.assertTrue(report["success"])
        self.assertEqual(report["video_pid"], 42)
        self.assertEqual(report["media_pid"], 43)
        self.assertEqual(report["restarted_video_pid"], 44)
        self.assertEqual(report["disable_operation"], "disable")
        self.assertEqual(report["enable_operation"], "enable")
        self.assertEqual(report["imported_while_disabled"], 3)
        self.assertEqual([call.args[1][1] for call in request.call_args_list].count("load_video_playback_data"), 3)

    def test_startup_failure_wrapper_requires_explicit_repair_and_preserves_arguments(self):
        directory = self.scratch() / "worker's files"
        directory.mkdir()
        binary = directory / "worker with spaces.sh"
        binary.write_text('#!/bin/sh\nprintf "%s\\n" "$@"\n')
        binary.chmod(0o700)
        wrapper, marker = inject_optional_startup_failure(directory, binary)
        failed = subprocess.run([str(wrapper)], capture_output=True, text=True)
        self.assertEqual(failed.returncode, 71)
        self.assertIn("injected source-snapshot-worker", failed.stderr)
        marker.write_text("repaired\n")
        repaired = subprocess.run([str(wrapper), "a b", "$(false)"], capture_output=True, text=True)
        self.assertEqual(repaired.returncode, 0)
        self.assertEqual(repaired.stdout, "a b\n$(false)\n")

    def test_startup_acceptance_rejects_false_health_and_checks_repair_admission(self):
        failed = {"package_id": "lineage-view", "host_state": "disabled", "health": "unhealthy", "required": False,
                  "lifecycle": {"state": "failed", "error": "source-snapshot-worker exit 71"}}
        recovered = {**failed, "host_state": "enabled", "health": "healthy"}
        required = {"package_id": "platform", "host_state": "enabled", "required": True}
        responses = [[failed, required], [{"available": False, "reason_code": "disabled"}], {"state": "completed"},
                     [recovered], [{"available": True}]]
        fixtures = [("lineage-view", "source-snapshot-worker", self.scratch() / "marker")]
        with patch("run_creation_e2e.checked", side_effect=[({"data": value}, {}) for value in responses]):
            self.assertTrue(verify_optional_startup_isolation(Mock(), fixtures)["success"])
        with patch("run_creation_e2e.checked", return_value=({"data": [{**failed, "health": "healthy"}]}, {})):
            with self.assertRaisesRegex(RunnerError, "没有隔离"):
                verify_optional_startup_isolation(Mock(), fixtures)

    def test_host_callback_removal_preserves_authentication_and_rejects_returning_routes(self):
        import threading
        from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

        class Handler(BaseHTTPRequestHandler):
            legacy_status = 404
            package_status = 401

            def do_POST(self):
                self.send_response(self.legacy_status if self.path.removeprefix("/internal") in REMOVED_AGENT_HOST_CALLBACKS else 418)
                self.end_headers()

            def do_GET(self):
                self.send_response(self.package_status)
                self.end_headers()

            def log_message(self, *args):
                pass

        server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        try:
            url = f"http://127.0.0.1:{server.server_port}"
            self.assertEqual(verify_agent_host_boundary(url)["removed_callbacks"], 38)
            Handler.legacy_status = 401
            with self.assertRaisesRegex(RunnerError, "expected 404"):
                verify_agent_host_boundary(url)
            Handler.legacy_status = 404
            Handler.package_status = 200
            with self.assertRaisesRegex(RunnerError, "expected 401"):
                verify_agent_host_boundary(url)
        finally:
            server.shutdown()
            server.server_close()
            thread.join()

    def test_optional_feature_acceptance_runs_real_agent_workflows(self):
        command = ["python3", str(ROOT / "scripts/tests/run_creation_e2e.py"), "--list", "--stage", "inspiration"]
        default = json.loads(subprocess.check_output(command, text=True))
        features = json.loads(subprocess.check_output([*command, "--browser-feature-flows"], text=True))
        self.assertNotIn("agent_delegation", default["cli_suites"])
        self.assertIn("agent_delegation", features["cli_suites"])

    def test_independent_process_inventory_and_prebundled_installation_agree(self):
        tools = process_tools()
        workers = json.loads((ROOT / "crates/process/a4n-process-catalog/worker-catalog.json").read_text())
        names = {tool["binary"] for tool in tools}
        self.assertEqual(len(names), len(tools))
        self.assertTrue({worker["binary"] for worker in workers}.issubset(names))
        self.assertTrue({"a4n-control", "a4n-edge"}.issubset(names))
        data = self.scratch()
        install_prebundled_fixture(ROOT, data)
        lock = json.loads((data / "packages/installed-packages.json").read_text())
        installed = {entry["id"] for entry in lock["packages"]}
        catalog = json.loads((ROOT / "crates/process/a4n-capability-catalog/capability-package-catalog.json").read_text())
        self.assertEqual(installed, {package["id"] for package in catalog["packages"]})
        for package in catalog["packages"]:
            self.assertTrue(set(package["dependencies"]).issubset(installed))

    def test_browser_mock_authorizes_only_the_selected_embedding_service(self):
        provider = {"id": "openai", "revision": 7, "services": [
            {"id": "chat", "adapter": "llm-chat-completions", "default_base_url": "https://example.test/v1", "trusted_internal_origin": False},
            {"id": "embedding", "adapter": "embedding-api", "default_base_url": "https://example.test/v1", "trusted_internal_origin": False},
        ]}
        cli = Mock()
        with patch("run_creation_e2e.checked", return_value=({"data": {"providers": [provider]}}, {})) as request:
            authorize_browser_mock_embedding(cli, "http://127.0.0.1:1234/v1")
            arguments = request.call_args.args
            self.assertEqual(arguments[1], ["call", "admin_update_model_provider", "--args", "-"])
            saved = json.loads(arguments[3])["input"]
            self.assertEqual(saved["revision"], 7)
            self.assertEqual(saved["services"][0], {"id": "chat", "adapter": "llm-chat-completions", "default_base_url": "https://example.test/v1", "trusted_internal_origin": False})
            self.assertEqual(saved["services"][1]["default_base_url"], "http://127.0.0.1:1234/v1")
            self.assertTrue(saved["services"][1]["trusted_internal_origin"])
            request.reset_mock()
            with self.assertRaisesRegex(RunnerError, "loopback"):
                authorize_browser_mock_embedding(cli, "https://example.test/v1")
            request.assert_not_called()

    def test_correction_budget_is_checked_per_logical_subject(self):
        from run_analysis_anchor_cli_e2e import assert_single_correction_per_subject
        task = "character_sync_evidence_events"
        assert_single_correction_per_subject([(task,"one",False),(task,"two",False),(task,"one",True),(task,"two",True)], task)
        for details in (
            [(task,"one",False)],
            [(task,"one",False),(task,"one",True),(task,"one",True)],
            [(task,"one",False),(task,"one",True),(task,"two",False)],
            [],
        ):
            with self.assertRaises(AssertionError):
                assert_single_correction_per_subject(details, task)

    def scratch(self):
        parent = ROOT / "data"
        parent.mkdir(exist_ok=True)
        return Path(self.enterContext(tempfile.TemporaryDirectory(prefix="creation-check-", dir=parent)))

    def test_unreadable_evidence_and_unprotected_report_directories_fail_explicitly(self):
        directory = self.scratch()
        with self.assertRaises(FileNotFoundError):
            tail(directory / "missing.log")
        with patch.object(Path, "chmod", side_effect=PermissionError("private directory denied")), self.assertRaises(PermissionError):
            secure_mkdir(directory)

    def test_empty_unknown_and_missing_checks_cannot_pass(self):
        for selection in (set(), {"nonexistent"}):
            with self.assertRaises(RunnerError):
                selected_suites(selection)
        result = acceptance_result(set(STAGES), {}, {})
        self.assertEqual(set(result), set(STAGES))
        self.assertTrue(all(row["status"] == "blocked" for row in result.values()))

    def test_stage_requires_both_business_assertions_and_real_browser_result(self):
        suites = {"authoring": {"success": True, "checks": [{"stage": "inspiration", "name": "flow"}], "stages": {"inspiration": {"status": "passed"}}}}
        browser = {"inspiration": {"status": "passed"}}
        self.assertEqual(acceptance_result({"inspiration"}, suites, browser)["inspiration"]["status"], "failed")
        suites["provider_access"] = {"success": True, "checks": ["account model dispatch verified"]}
        self.assertEqual(acceptance_result({"inspiration"}, suites, browser)["inspiration"]["status"], "passed")
        browser["inspiration"]["status"] = "failed"
        self.assertEqual(acceptance_result({"inspiration"}, suites, browser)["inspiration"]["status"], "failed")
        browser["inspiration"]["status"] = "passed"
        suites["authoring"]["checks"] = []
        self.assertEqual(acceptance_result({"inspiration"}, suites, browser)["inspiration"]["status"], "failed")
        suites["authoring"]["stages"] = {}
        self.assertEqual(acceptance_result({"inspiration"}, suites, browser)["inspiration"]["status"], "failed")

    def test_later_stage_failure_does_not_erase_a_completed_earlier_stage(self):
        suites = {"authoring": {"success": False, "checks": [{"stage": "inspiration", "name": "flow"}], "stages": {"inspiration": {"status": "passed"}, "blueprint": {"status": "failed"}}}}
        suites["provider_access"] = {"success": True, "checks": ["account model dispatch verified"]}
        browser = {"inspiration": {"status": "passed"}}
        self.assertEqual(acceptance_result({"inspiration"}, suites, browser)["inspiration"]["status"], "passed")
        self.assertNotIn("director", selected_suites({"inspiration"}))

    def test_later_stages_require_the_actual_authoring_prefix(self):
        authoring_stages = STAGES[:5]
        suites = {name: {"success": True, "checks": ["verified"]} for name in selected_suites(set(STAGES))}
        suites["authoring"].update(
            checks=[{"stage": stage} for stage in authoring_stages],
            stages={stage: {"status": "passed"} for stage in authoring_stages},
        )
        browser = {stage: {"status": "passed"} for stage in STAGES}
        result = acceptance_result(set(STAGES), suites, browser)
        self.assertTrue(all(row["status"] == "passed" for row in result.values()), result)
        suites["authoring"]["stages"]["chapter"]["status"] = "failed"
        result = acceptance_result({"director"}, suites, browser)
        self.assertEqual(result["director"]["status"], "failed")
        suites["authoring"]["stages"]["chapter"]["status"] = "passed"
        suites["authoring"]["checks"].pop()
        self.assertEqual(acceptance_result({"director"}, suites, browser)["director"]["status"], "failed")

    def test_full_run_selects_every_generation_suite_and_single_stage_does_not(self):
        selected = selected_suites(set(STAGES))
        self.assertTrue(set(FULL_GENERATION_SUITES).issubset(selected))
        self.assertFalse(set(FULL_GENERATION_SUITES) & set(selected_suites({"inspiration"})))
        for script in FULL_GENERATION_SUITES.values():
            self.assertTrue((ROOT / "scripts/tests" / script).is_file(), script)
        self.assertIn("analysis_anchors", selected_suites({"analysis"}))
        self.assertNotIn("analysis_anchors", selected_suites({"chapter"}))
        self.assertIn("custom_outputs", selected_suites({"blueprint"}))
        self.assertIn("custom_outputs", selected_suites({"outline"}))
        self.assertNotIn("custom_outputs", selected_suites({"inspiration"}))

    def test_browser_feature_flows_extend_the_creation_browser_path(self):
        default = selected_browser_specs(False)
        complete = selected_browser_specs(True)
        self.assertEqual(default, ["./e2e/full-project/generation-stages.e2e.mjs"])
        self.assertEqual(complete, [*default, *BROWSER_FEATURE_SPECS])
        self.assertTrue(all((ROOT / "frontend" / spec.removeprefix("./")).is_file() for spec in complete))

    def test_browser_feature_flow_sources_are_registered_and_have_setup(self):
        source = (ROOT / "scripts/tests/run_creation_e2e.py").read_text()
        self.assertIn("media-authoring-workspaces", source)
        self.assertIn("specialized-agent-workspace", source)
        self.assertIn("shot-sync-workspace", source)
        self.assertIn('A4N_MEDIA_AUTHORING_CLI_REPORT', source)
        self.assertIn('A4N_SPECIALIZED_FIXTURE', source)
        self.assertIn('A4N_SHOT_SYNC_FIXTURE', source)

    def test_full_generation_matrix_fails_if_any_suite_is_missing_or_failed(self):
        passed = {name: {"success": True} for name in FULL_GENERATION_SUITES}
        self.assertEqual(full_generation_matrix_report(passed)["status"], "passed")
        del passed["all_workflows"]
        self.assertIn("all_workflows", full_generation_matrix_report(passed)["failed_suites"])
        passed["all_workflows"] = {"success": False}
        self.assertIn("all_workflows", full_generation_matrix_report(passed)["failed_suites"])

    def test_all_workflows_report_requires_every_declared_fixture_path(self):
        from run_all_workflows_e2e import FIXTURE_PATHS

        path = self.scratch() / "all-workflows.json"
        report = {
            "success": True,
            "mode": "fixture_only",
            "fixtures": {
                "enabled": True,
                "only": True,
                "paths": {
                    "complete": True,
                    "paths": {name: {"status": "passed"} for name in FIXTURE_PATHS},
                },
            },
        }
        path.write_text(json.dumps(report))
        self.assertTrue(read_all_workflows_report(path, 0)["success"])
        paths = report["fixtures"]["paths"]["paths"]
        paths["manga"] = None
        path.write_text(json.dumps(report))
        self.assertFalse(read_all_workflows_report(path, 0)["success"])
        paths["manga"] = {"status": "passed"}
        paths.pop("manga")
        path.write_text(json.dumps(report))
        self.assertFalse(read_all_workflows_report(path, 0)["success"])
        report["fixtures"]["paths"]["paths"] = {name: {"status": "passed"} for name in FIXTURE_PATHS}
        report["fixtures"]["paths"]["paths"]["manga"]["status"] = "failed"
        path.write_text(json.dumps(report))
        self.assertFalse(read_all_workflows_report(path, 0)["success"])
        report["fixtures"]["paths"]["paths"]["manga"]["status"] = "passed"
        report["fixtures"]["paths"]["complete"] = False
        path.write_text(json.dumps(report))
        self.assertFalse(read_all_workflows_report(path, 0)["success"])
        report["fixtures"]["paths"]["complete"] = True
        report["fixtures"]["only"] = False
        path.write_text(json.dumps(report))
        self.assertFalse(read_all_workflows_report(path, 0)["success"])

    def test_suite_exit_failure_cannot_be_hidden_by_completed_stage_rows(self):
        report = {"browser": {"exit_code": 0}, "stages": {"inspiration": {"status": "passed"}}, "suites": {"authoring": {"success": False}}}
        self.assertFalse(acceptance_passed(report))
        report["suites"]["authoring"]["success"] = True
        self.assertTrue(acceptance_passed(report))
        report["browser"]["exit_code"] = 1
        self.assertFalse(acceptance_passed(report))
        self.assertFalse(acceptance_passed({}))

    def test_malformed_and_missing_suite_reports_are_explicit_failures(self):
        path = self.scratch() / "suite.json"
        self.assertFalse(read_suite_report(path, 0)["success"])
        for value in ("{", '[]', '{"success":true,"checks":"not checks"}'):
            path.write_text(value)
            result = read_suite_report(path, 0)
            self.assertFalse(result["success"])
            self.assertIn("error", result)
        path.write_text(json.dumps({"success": True, "checks": ["verified"], "stages": {"inspiration": {"status": "passed"}}}))
        self.assertTrue(read_suite_report(path, 0)["success"])
        failed = read_suite_report(path, 124)
        self.assertFalse(failed["success"])
        self.assertEqual(failed["stages"]["inspiration"]["status"], "passed")

    def test_build_resources_and_version_files_invalidate_reuse(self):
        root = self.scratch()
        for name in ("Cargo.toml", "Cargo.lock", "tools/onnxruntime/VERSION", "scripts/cargo.sh", "scripts/lib/common.sh", "crates/model/prompt.md", ".cargo/config.toml", "frontend/src/main.ts", "frontend/public/icon.svg", "frontend/package.json", "frontend/package-lock.json"):
            path = root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("original")
        for name in ("tools/onnxruntime/VERSION", "crates/model/prompt.md", ".cargo/config.toml", "scripts/lib/common.sh"):
            before = source_fingerprint(root)
            (root / name).write_text("changed")
            self.assertNotEqual(source_fingerprint(root), before, name)
        before = frontend_fingerprint(root)
        (root / "frontend/public/icon.svg").write_text("changed")
        self.assertNotEqual(frontend_fingerprint(root), before)
        (root / "a").write_text("bc")
        (root / "ab").write_text("c")
        self.assertNotEqual(files_fingerprint(root, [root / "a"]), files_fingerprint(root, [root / "ab"]))

    def test_application_source_snapshot_includes_checkout_root_files_but_not_environment_files(self):
        root = self.scratch()
        application = root / "application"
        (application / "frontend").mkdir(parents=True)
        (application / "Cargo.toml").write_text("[workspace]\n")
        os.utime(application / "Cargo.toml", (1, 1))
        (application / ".env.production").write_text("secret=value\n")
        (application / "frontend/package.json").write_text("{}\n")
        (application / ".github/workflows").mkdir(parents=True)
        (application / ".github/workflows/models.yml").write_text("name: Models\n")

        snapshot = snapshot_source(root / "report", application)

        self.assertEqual((snapshot / "Cargo.toml").read_text(), "[workspace]\n")
        self.assertGreater((snapshot / "Cargo.toml").stat().st_mtime, 1)
        self.assertEqual((snapshot / "frontend/package.json").read_text(), "{}\n")
        self.assertEqual((snapshot / ".github/workflows/models.yml").read_text(), "name: Models\n")
        self.assertFalse((snapshot / ".env.production").exists())
        self.assertTrue((snapshot / ".env").is_file())

    def test_checkout_fingerprint_uses_the_same_nonignored_files_as_the_snapshot(self):
        root=self.scratch()
        subprocess.run(["git","init","-q",str(root)],check=True)
        (root/".gitignore").write_text("frontend/e2e/ui-page-audit/media/\nscripts/deploy/*.env\n")
        for name in ("Cargo.toml","Cargo.lock","tools/onnxruntime/VERSION","scripts/cargo.sh","scripts/lib/common.sh","frontend/package.json","frontend/package-lock.json","scripts/tests/test_current.py"):
            path=root/name;path.parent.mkdir(parents=True,exist_ok=True);path.write_text("current input")
        before=source_fingerprint(root)
        for name in ("frontend/e2e/ui-page-audit/media/clip.mp4","scripts/deploy/deploy-cloud.env"):
            path=root/name;path.parent.mkdir(parents=True,exist_ok=True);path.write_text("ignored local runtime data")
        self.assertEqual(source_fingerprint(root),before)
        fixture=root/"scripts/tests/fixtures/model.png";fixture.parent.mkdir(parents=True);fixture.write_text("real fixture")
        self.assertNotEqual(source_fingerprint(root),before)

    def test_ci_build_cache_stays_inside_checkout_and_uses_a_private_lock(self):
        target = ROOT / "target" / "creation-e2e"
        with patch.dict("os.environ", {"A4N_E2E_CARGO_TARGET_DIR": str(target)}):
            self.assertEqual(
                build_cache_paths(),
                (target.resolve(), ROOT / "target" / ".creation-e2e-build.lock"),
            )

    def test_debug_default_uses_its_persistent_target_and_shared_build_lock(self):
        repository = self.scratch()
        checkout = repository / "work/debug"
        with patch.dict(
            "os.environ",
            {"A4N_E2E_CARGO_TARGET_DIR": "", "CARGO_TARGET_DIR": ""},
        ), patch("run_creation_e2e.ROOT", checkout), patch("run_creation_e2e.subprocess.check_output", return_value=str(repository / ".git")):
            target, lock = build_cache_paths()
        self.assertEqual(target, checkout / "target")
        self.assertEqual(lock, repository / "work/.debug-build.lock")
        self.assertFalse(should_clean_build_target(target))

    def test_shared_cargo_target_root_is_not_cleaned(self):
        target = (ROOT / "target").resolve()
        self.assertFalse(should_clean_build_target(target))
        self.assertTrue(should_clean_build_target(target / "creation-e2e"))

    def test_build_cache_override_rejects_paths_outside_checkout(self):
        with patch.dict("os.environ", {"A4N_E2E_CARGO_TARGET_DIR": "/tmp/external-target"}):
            with self.assertRaisesRegex(RunnerError, "必须是 checkout/target 下"):
                build_cache_paths()

        with patch.dict("os.environ", {"A4N_E2E_CARGO_TARGET_DIR": str(ROOT / "target")}):
            with self.assertRaisesRegex(RunnerError, "必须是 checkout/target 下"):
                build_cache_paths()

    def test_cargo_target_dir_override_is_preserved(self):
        target = ROOT / "target" / "caller-selected"
        with patch.dict(
            "os.environ",
            {"A4N_E2E_CARGO_TARGET_DIR": "", "CARGO_TARGET_DIR": str(target)},
        ):
            self.assertEqual(build_cache_paths()[0], target.resolve())

    def test_failed_process_shutdown_is_not_swallowed_and_closes_its_log(self):
        process, log = Mock(pid=123), Mock()
        process.poll.return_value = None
        with patch("run_browser_full_project_e2e.os.killpg", side_effect=PermissionError("denied")), self.assertRaises(PermissionError):
            stop_process(process, log)
        log.close.assert_called_once()
        log.reset_mock()
        process.wait.side_effect = subprocess.TimeoutExpired("test process", 10)
        with patch("run_browser_full_project_e2e.os.killpg"), self.assertRaises(RunnerError):
            stop_process(process, log)
        log.close.assert_called_once()

    def test_worker_cleanup_tolerates_process_exit_during_environment_read(self):
        root = self.scratch()
        process = root / "proc" / "12345"
        process.mkdir(parents=True)
        (process / "cmdline").write_bytes(b"/usr/bin/chromium\0")
        binary_dir = root / "bin"
        binary_dir.mkdir()
        browser_artifacts = root / "browser"
        browser_artifacts.mkdir()
        original_iterdir = Path.iterdir
        original_read_bytes = Path.read_bytes

        def iter_processes(path):
            if path == Path("/proc"):
                return iter((process,))
            return original_iterdir(path)

        def read_process_file(path):
            if path == process / "environ":
                raise ProcessLookupError("process exited during cleanup")
            return original_read_bytes(path)

        with patch("run_creation_e2e.Path.iterdir", iter_processes), patch(
            "run_creation_e2e.Path.read_bytes", read_process_file
        ):
            stop_owned_workers(binary_dir, browser_artifacts)

    def test_postgres_is_removed_even_when_its_log_cannot_be_opened(self):
        path = self.scratch() / "missing" / "postgres.log"
        with patch("run_creation_e2e.subprocess.run") as run, self.assertRaises(FileNotFoundError):
            stop_postgres("owned-test-container", path)
        run.assert_called_once_with(["docker", "rm", "-f", "owned-test-container"], stdout=subprocess.DEVNULL, check=True, timeout=30)


if __name__ == "__main__":
    unittest.main()
