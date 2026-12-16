#!/usr/bin/env python3
"""Unit tests for disposable test database command construction."""

from __future__ import annotations

import json
import base64
import subprocess
import tempfile
import unittest
from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
from unittest.mock import Mock, patch

from runner_support import ReportDirectoryError, private_file, safe_report_dir
from run_with_test_database import (
    build_database_url,
    container_command,
    main,
    remove_container_command,
    wait_until_ready,
)


class TestDatabaseRunnerTest(unittest.TestCase):
    def test_readiness_requires_tcp_instead_of_the_temporary_init_socket(self) -> None:
        with patch("run_with_test_database.subprocess.run") as run:
            run.return_value = subprocess.CompletedProcess([], 0)
            wait_until_ready("test-postgres", StringIO(), 1)
        command = run.call_args.args[0]
        self.assertIn("-h", command)
        self.assertEqual(command[command.index("-h") + 1], "127.0.0.1")

    def test_database_url_contains_only_the_redacted_host_path_shape(self) -> None:
        self.assertEqual(
            build_database_url(54321, "pass word"),
            "postgres://a4n_test:pass%20word@127.0.0.1:54321/a4n_test",
        )

    def test_container_command_uses_a_unique_host_port_and_fixed_test_identity(self) -> None:
        command = container_command("a4n-test", 54321, "postgres:16")
        self.assertIn("--shm-size=256m", command)
        self.assertIn("127.0.0.1:54321:5432", command)
        self.assertIn("POSTGRES_PASSWORD", command)
        self.assertIn("POSTGRES_USER=a4n_test", command)
        self.assertIn("POSTGRES_DB=a4n_test", command)
        self.assertEqual(command[-1], "postgres:16")
        self.assertNotIn("a4n", command[-3:])

    def test_removal_drops_the_anonymous_postgres_volume(self) -> None:
        self.assertEqual(
            remove_container_command("a4n-test"),
            ["docker", "rm", "--volumes", "--force", "a4n-test"],
        )

    def test_report_directory_is_private_and_existing_evidence_is_preserved(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "run"
            safe_report_dir(path)
            self.assertEqual(path.stat().st_mode & 0o777, 0o700)
            with private_file(path / "secret.log") as output:
                output.write(b"private")
            self.assertEqual((path / "secret.log").stat().st_mode & 0o777, 0o600)
            with self.assertRaisesRegex(ReportDirectoryError, "必须为空"):
                safe_report_dir(path)

    def test_timeout_records_failure_and_removes_container_volume(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            report_dir = Path(directory) / "run"
            child = Mock()
            child.wait.side_effect = subprocess.TimeoutExpired(["true"], 1)
            commands = []

            def docker_run(command, **_kwargs):
                commands.append(command)
                return subprocess.CompletedProcess(command, 0, stderr="")

            with (
                patch.dict("run_with_test_database.os.environ", {"A4N_PORTABLE_HOME": "/isolated-home"}, clear=True),
                patch("run_with_test_database.shutil.which", return_value="/usr/bin/docker"),
                patch("run_with_test_database.free_port", return_value=54321),
                patch("run_with_test_database.subprocess.run", side_effect=docker_run),
                patch("run_with_test_database.subprocess.Popen", return_value=child) as spawn,
                patch("run_with_test_database.terminate_process") as terminate,
                patch(
                    "sys.argv",
                    ["run_with_test_database.py", "--report-dir", str(report_dir), "--timeout", "1", "--", "true"],
                ),
            ):
                with redirect_stdout(StringIO()):
                    self.assertEqual(main(), 1)

            report = json.loads((report_dir / "database.json").read_text(encoding="utf-8"))
            self.assertEqual(report["status"], "timeout")
            self.assertEqual(report["exit_code"], 124)
            credential_key = spawn.call_args.kwargs["env"]["A4N_PROVIDER_CREDENTIAL_KEY"]
            self.assertEqual(len(base64.b64decode(credential_key, validate=True)), 32)
            self.assertNotIn(credential_key, json.dumps(report))
            self.assertEqual(
                spawn.call_args.kwargs["env"]["A4N_PROMPT_SERVICE_PROMPTS_DIR"],
                str(Path(__file__).resolve().parents[2] / "prompts"),
            )
            terminate.assert_called_once_with(child)
            self.assertIn(
                remove_container_command(report["container"]),
                commands,
            )

    def test_unverified_container_cleanup_fails_closed(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            report_dir = Path(directory) / "run"
            child = Mock()
            child.wait.return_value = 0
            commands = []

            def docker_run(command, **_kwargs):
                commands.append(command)
                if command[:3] == ["docker", "container", "inspect"]:
                    return subprocess.CompletedProcess(command, 1, stderr="daemon unavailable")
                return subprocess.CompletedProcess(command, 0, stderr="")

            with (
                patch.dict("run_with_test_database.os.environ", {"A4N_PROMPT_SERVICE_PROMPTS_DIR": "/isolated/prompts"}),
                patch("run_with_test_database.shutil.which", return_value="/usr/bin/docker"),
                patch("run_with_test_database.free_port", return_value=54321),
                patch("run_with_test_database.subprocess.run", side_effect=docker_run),
                patch("run_with_test_database.subprocess.Popen", return_value=child) as spawn,
                patch(
                    "sys.argv",
                    ["run_with_test_database.py", "--report-dir", str(report_dir), "--", "true"],
                ),
            ):
                with redirect_stdout(StringIO()):
                    self.assertEqual(main(), 1)

            report = json.loads((report_dir / "database.json").read_text(encoding="utf-8"))
            self.assertEqual(report["status"], "failed")
            self.assertEqual(spawn.call_args.kwargs["env"]["A4N_PROMPT_SERVICE_PROMPTS_DIR"], "/isolated/prompts")
            self.assertIn("无法确认 PostgreSQL 容器已删除", report["cleanup_error"])
            self.assertFalse(any(command[:2] == ["docker", "rm"] for command in commands))


if __name__ == "__main__":
    unittest.main()
