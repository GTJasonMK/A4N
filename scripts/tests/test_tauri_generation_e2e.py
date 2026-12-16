from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from run_tauri_generation_e2e import RunnerError, parse_functional_result, prepare_account


class TauriGenerationE2ETest(unittest.TestCase):
    def test_account_preparation_stops_host_before_native_launch_even_on_failure(self) -> None:
        for failure in (None, RunnerError("health failed")):
            with self.subTest(failure=failure), tempfile.TemporaryDirectory() as directory:
                report_dir = Path(directory)
                server, handle = object(), object()
                with (
                    patch("run_tauri_generation_e2e.ensure_executable", side_effect=lambda path, _: str(path)),
                    patch("run_tauri_generation_e2e.subprocess.run") as migrate,
                    patch("run_tauri_generation_e2e.start_process", return_value=(server, handle)),
                    patch("run_tauri_generation_e2e.wait_http", side_effect=failure) as wait,
                    patch("run_tauri_generation_e2e.stop_process") as stop,
                    patch("run_tauri_generation_e2e.Cli"),
                    patch("run_tauri_generation_e2e.checked"),
                    patch("run_tauri_generation_e2e.configure_mock_models") as configure,
                ):
                    env = {
                        "A4N_WEB_ADDR": "127.0.0.1:34567",
                        "A4N_BOOTSTRAP_ADMIN_USERNAME": "desktop-test",
                        "A4N_BOOTSTRAP_ADMIN_PASSWORD": "isolated-test-password",
                    }
                    if failure:
                        with self.assertRaisesRegex(RunnerError, "health failed"):
                            prepare_account(report_dir / "a4n-tauri", report_dir, env, "http://127.0.0.1:34568/v1")
                        configure.assert_not_called()
                    else:
                        prepare_account(report_dir / "a4n-tauri", report_dir, env, "http://127.0.0.1:34568/v1")
                        fixture = json.loads((report_dir / "model-fixture.json").read_text())
                        self.assertEqual(fixture["llm"]["model"], "a4n-llm-lifecycle-slow")
                        self.assertEqual(fixture["llm"]["base_url"], "http://127.0.0.1:34568/v1")
                        configure.assert_called_once()
                    self.assertTrue(migrate.call_args.kwargs["check"])
                    self.assertIs(migrate.call_args.kwargs["env"], env)
                    wait.assert_called_once_with("http://127.0.0.1:34567/api/health", process=server, timeout=90)
                    stop.assert_called_once_with(server, handle)

    def test_functional_result_requires_generated_text_after_remount(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "wdio.log"
            valid_result = {
                "remountFirstTextAt": 100,
                "remountOccurrences": 1,
                "remountCompleted": True,
                "remountStreaming": True,
                "previewBeforeCompletion": True,
                "previewAfterRemount": True,
            }
            path.write_text("A4N_TAURI_WRY_RESULT=" + json.dumps(valid_result))
            self.assertEqual(parse_functional_result(path), valid_result)
            path.write_text("[0-0] A4N_TAURI_WRY_RESULT=" + json.dumps(valid_result))
            self.assertEqual(parse_functional_result(path), valid_result)

            for invalid_fields in (
                {"remountCompleted": False},
                {"remountStreaming": False},
                {"previewBeforeCompletion": False},
                {"previewAfterRemount": False},
                {"remountOccurrences": 2},
                {"remountOccurrences": 0},
                {"remountFirstTextAt": 0},
                {"remountFirstTextAt": -1},
            ):
                with self.subTest(fields=invalid_fields):
                    result = {**valid_result, **invalid_fields}
                    path.write_text("A4N_TAURI_WRY_RESULT=" + json.dumps(result))
                    with self.assertRaisesRegex(RunnerError, "功能结果不完整"):
                        parse_functional_result(path)

    def test_functional_result_rejects_missing_or_duplicate_records(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "wdio.log"
            path.write_text("no result")
            with self.assertRaisesRegex(RunnerError, "唯一结果记录"):
                parse_functional_result(path)
            path.write_text("A4N_TAURI_WRY_RESULT={}\n[0-0] A4N_TAURI_WRY_RESULT={}")
            with self.assertRaisesRegex(RunnerError, "唯一结果记录"):
                parse_functional_result(path)


if __name__ == "__main__":
    unittest.main()
