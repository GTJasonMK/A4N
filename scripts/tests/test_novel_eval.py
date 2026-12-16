import copy
import contextlib
import fcntl
import io
import json
import socket
import subprocess
import sys
import tempfile
import unittest
from collections import Counter
from unittest.mock import MagicMock, Mock, patch
from pathlib import Path

from novel_eval.dataset import EvaluationError, decode_json, fingerprint, load_dataset, public_task, read_json, select_cases, story_source_hash, visible_sources
from novel_eval.evidence import RunStore, failure_category, reuse_completed_stages, save_json, validate_continuation_source
from novel_eval.judge import pair_consensus, validate_alignment, validate_answer_semantics, validate_writing
from novel_eval.metrics import grade_answer, holm, normalized, paired_comparison, retrieval_metrics
from novel_eval.production import Production, RustDriver, raw_context, require_isolated_database
from novel_eval.environment import IsolatedEnvironment, copy_evaluation_environment, evaluation_build_paths, isolated_ports, wait_qdrant_grpc
from novel_eval.report import report
from novel_eval.runner import Experiment, JudgeUnavailable, estimate, matrix, relayed_models
from novel_eval.materialize import assemble_sections, expansion_request, import_validated, materialize, validate_chapter
from novel_eval.rollout import rollout_plan, run_rollouts
import run_novel_eval


DATASET = Path(__file__).parent / "fixtures/novel_eval/v2"
ENTRYPOINT = Path(__file__).parent / "run_novel_eval.py"
SCRATCH = Path(__file__).resolve().parents[2] / "data"


class NovelDatasetTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.data = load_dataset(DATASET)

    def scratch(self):
        SCRATCH.mkdir(exist_ok=True)
        return Path(self.enterContext(tempfile.TemporaryDirectory(prefix="novel-eval-unit-", dir=SCRATCH)))

    def test_authored_worlds_have_independent_splits_and_complete_task_types(self):
        self.assertEqual(len(self.data["stories"]), 10)
        self.assertEqual(len(self.data["cases"]), 400)
        self.assertEqual(self.data["manifest"]["version"], "novel-eval-v2")
        self.assertEqual(len(select_cases(self.data, "smoke")), 48)
        self.assertEqual(len(select_cases(self.data, "dev")), 240)
        self.assertEqual(len(select_cases(self.data, "full")), 160)
        for story_id, story in self.data["stories"].items():
            self.assertEqual(len(story["chapters"]), 6 if story["length_class"] == "short" else 40)
            cases = [row for row in self.data["cases"].values() if row["story_id"] == story_id]
            self.assertEqual({kind: sum(row["type"] == kind for row in cases) for kind in ("retrieval", "reasoning", "writing", "revision")},
                             {"retrieval": 12, "reasoning": 12, "writing": 8, "revision": 8})
        dev = {row["story_id"] for row in select_cases(self.data, "dev")}
        test = {row["story_id"] for row in select_cases(self.data, "full")}
        self.assertEqual(dev, {"urban_short", "urban_long", "mystery_short", "fantasy_long", "scifi_short", "history_long"})
        self.assertEqual(test, {"mystery_long", "fantasy_short", "scifi_long", "history_short"})
        self.assertFalse(dev & test)
        self.assertEqual({self.data["stories"][key]["genre"] for key in dev}, {"都市", "悬疑", "奇幻", "科幻", "历史"})
        self.assertEqual(Counter(self.data["stories"][key]["length_class"] for key in dev), {"short": 3, "long": 3})
        self.assertEqual(Counter(self.data["stories"][key]["length_class"] for key in test), {"short": 2, "long": 2})

    def test_smoke_is_a_fixed_balanced_subset_of_all_development_worlds(self):
        smoke = select_cases(self.data, "smoke")
        self.assertEqual(smoke, select_cases(self.data, "smoke"))
        self.assertTrue({row["id"] for row in smoke} <= {row["id"] for row in select_cases(self.data, "dev")})
        for story in (story for story in self.data["stories"].values() if story["split"] == "dev"):
            rows = [row for row in smoke if row["story_id"] == story["id"]]
            self.assertEqual(Counter(row["type"] for row in rows), {"retrieval": 2, "reasoning": 2, "writing": 2, "revision": 2})
            for kind in ("retrieval", "reasoning"):
                self.assertEqual({row["answerable"] for row in rows if row["type"] == kind}, {True, False})
        with self.assertRaisesRegex(EvaluationError, "profile"):
            select_cases(self.data, "unknown")

    def test_cli_profiles_plan_their_actual_scope_and_reject_cross_split_cases(self):
        for profile, cases, units in (("smoke", 48, 672), ("dev", 240, 3456), ("full", 160, 2304)):
            result = subprocess.run([sys.executable, str(ENTRYPOINT), "plan", "--profile", profile],
                cwd=SCRATCH.parent, capture_output=True, text=True, timeout=10)
            self.assertEqual(result.returncode, 0, result.stderr)
            value = json.loads(result.stdout)
            self.assertEqual(value["experiment"]["tasks"], cases)
            self.assertEqual(value["experiment"]["matrix_rows"], units)
            self.assertEqual(value["dataset"]["splits"]["dev"]["cases"], 240)
            self.assertEqual(value["dataset"]["splits"]["test"]["cases"], 160)
        for profile, case in (("dev", "mystery_long:01"), ("full", "mystery_short:01")):
            result = subprocess.run([sys.executable, str(ENTRYPOINT), "plan", "--profile", profile, "--case", case],
                cwd=SCRATCH.parent, capture_output=True, text=True, timeout=10)
            self.assertEqual(result.returncode, 1)
            self.assertIn("隔离", result.stderr)

    def test_method_selection_freezes_only_applicable_units_and_counts_shared_work(self):
        cases = [self.data["cases"][key] for key in ("urban_short:02", "urban_short:17", "urban_short:25", "urban_short:33",
            "urban_long:09", "urban_long:16", "urban_long:31", "urban_long:34")]
        rows = matrix(cases, 1, ["M", "B2"])
        self.assertEqual(len(rows), 16)
        self.assertEqual({row["method"] for row in rows}, {"B2", "M"})
        self.assertEqual(Counter(row["case_id"] for row in rows), {case["id"]: 2 for case in cases})
        self.assertEqual(rows, matrix(cases, 1, ["B2", "M"]))
        value = estimate(self.data, cases, 1, ["M", "B2"])
        self.assertEqual(value["generation_calls"], 12)
        self.assertEqual(value["writing_judge_calls"], 4)
        self.assertEqual(value["pair_judge_calls"], 4)
        self.assertEqual(value["prefix_chapters_to_analyze"], 24)
        self.assertEqual(value["prefix_chapters_without_reuse"], 39)
        baseline = estimate(self.data, cases, 1, ["B2"])
        self.assertEqual(baseline["matrix_rows"], 8)
        self.assertEqual(baseline["pair_judge_calls"], 0)
        self.assertEqual(baseline["prefix_chapters_to_analyze"], 0)
        for methods in ([], ["M", "M"], ["unknown"]):
            with self.assertRaisesRegex(EvaluationError, "方法"):
                matrix(cases, 1, methods)
        self.assertEqual(matrix([self.data["cases"]["urban_short:02"]], 1, ["L"]), [])

    def test_cli_method_selection_plans_the_same_matrix_and_rejects_invalid_scopes(self):
        args = [sys.executable, str(ENTRYPOINT), "plan", "--profile", "dev", "--repeats", "1",
                "--case", "urban_short:02", "--case", "urban_short:25"]
        result = subprocess.run([*args, "--method", "M", "--method", "B2"],
            cwd=SCRATCH.parent, capture_output=True, text=True, timeout=10)
        self.assertEqual(result.returncode, 0, result.stderr)
        value = json.loads(result.stdout)["experiment"]
        self.assertEqual(value["methods"], ["B2", "M"])
        self.assertEqual(value["matrix_rows"], 4)
        self.assertEqual(value["pair_judge_calls"], 2)
        for arguments in ([*args, "--method", "M", "--method", "M"],
                          [sys.executable, str(ENTRYPOINT), "plan", "--profile", "dev", "--case", "urban_short:02", "--method", "L"],
                          [sys.executable, str(ENTRYPOINT), "validate", "--method", "M"]):
            rejected = subprocess.run(arguments, cwd=SCRATCH.parent, capture_output=True, text=True, timeout=10)
            self.assertEqual(rejected.returncode, 1)

    def test_rollouts_obey_selected_methods_without_extra_branches(self):
        self.assertEqual({row["method"] for row in rollout_plan(self.data, 3, ["B2"])}, {"B2"})
        self.assertEqual(len(rollout_plan(self.data, 3, ["M"])), 30)
        self.assertEqual(rollout_plan(self.data, 3, ["O"]), [])

    def test_question_and_split_only_edits_do_not_invalidate_authored_prose(self):
        story = copy.deepcopy(self.data["stories"]["urban_short"])
        expected = story_source_hash(story)
        story["case_table"][0][2] = "修改问题措辞"
        self.assertEqual(story_source_hash(story), expected)
        story["split"] = "test"
        self.assertEqual(story_source_hash(story), expected)
        story["chapters"][0]["paragraphs"][0] += "发生了新的钥匙交接。"
        self.assertNotEqual(story_source_hash(story), expected)

    def test_visible_prefix_and_revision_preserve_other_sources(self):
        case = self.data["cases"]["urban_short:33"]
        original = visible_sources(self.data, case)
        revised = visible_sources(self.data, case, revised=True)
        changed = [a["id"] for a, b in zip(original, revised, strict=True) if a != b]
        self.assertEqual(changed, [case["mutation"]["source_id"]])
        self.assertTrue(all(row["chapter"] <= 2 for row in revised))
        self.assertIn("交给许澄", revised[3]["text"])
        self.assertNotEqual(original[3]["revision"], revised[3]["revision"])

    def test_gold_and_mutation_are_not_in_public_task(self):
        case = copy.deepcopy(self.data["cases"]["urban_short:33"])
        case["answers"]["持有人"] = ["GOLD_CANARY_571"]
        case["checks"] = ["RUBRIC_CANARY_882"]
        case["mutation"]["after"] = "MUTATION_CANARY_273"
        value = json.dumps(public_task(case), ensure_ascii=False)
        self.assertNotIn("CANARY", value)
        self.assertNotIn("evidence", value)
        self.assertNotIn("mutation", value)

    def test_unknown_tasks_do_not_leak_abstention_through_empty_response_fields(self):
        for case in self.data["cases"].values():
            if case["type"] == "writing":
                continue
            public = public_task(case)
            self.assertTrue(public["answer_fields"])
            self.assertNotIn("answerable", public)
            self.assertNotIn("unanswerable", json.dumps(public))

    def test_future_and_cross_world_gold_are_rejected(self):
        root = self.scratch()
        seed = copy.deepcopy(self.data["stories"]["urban_short"])
        manifest = {"schema_version": 1, "version": "test", "stories": [{"file": "story.json"}]}
        save_json(root / "manifest.json", manifest)
        seed["case_table"][0][1] = 1
        save_json(root / "story.json", seed)
        with self.assertRaisesRegex(EvaluationError, "未来章节"):
            load_dataset(root)
        seed["case_table"][0][1] = 6
        seed["case_table"][0][4] = [["99.1"]]
        save_json(root / "story.json", seed)
        with self.assertRaisesRegex(EvaluationError, "未知/跨故事"):
            load_dataset(root)

    def test_duplicate_json_and_path_escape_are_rejected(self):
        root = self.scratch()
        (root / "bad.json").write_text('{"a": 1, "a": 2}')
        with self.assertRaises(EvaluationError):
            read_json(root / "bad.json")
        for response in ('{"answerable":false,"answerable":true}', '{"score":NaN}', '{"value":Infinity}'):
            with self.assertRaises(EvaluationError):
                decode_json(response)
        save_json(root / "manifest.json", {"schema_version": 1, "version": "test", "stories": [{"file": "../escape.json"}]})
        with self.assertRaisesRegex(EvaluationError, "路径"):
            load_dataset(root)

    def test_common_budget_keeps_recent_text_but_ranked_context_keeps_best_first(self):
        rows = [{"id": str(index), "text": "正文" + str(index)} for index in range(3)]
        recent, ids = raw_context(rows, 20)
        self.assertEqual(ids, ["2"])
        ranked, ids = raw_context(rows, 20, recent=False)
        self.assertEqual(ids, ["0"])
        with self.assertRaisesRegex(EvaluationError, "完整前文超出"):
            raw_context(rows, 20, complete=True)

    def test_full_context_over_budget_stays_inapplicable_for_all_repeats_and_report_replay(self):
        store = RunStore(self.scratch(), {})
        self.addCleanup(store.close)
        case = self.data["cases"]["urban_short:25"]
        driver = Mock()
        experiment = Experiment(self.data, [case], store, driver, mode="live", repeats=3,
            context_bytes=1, methods=["L"])
        store.stage("experiment-matrix", {}, lambda: copy.deepcopy(experiment.results))
        rows = experiment.run()
        self.assertEqual([row["status"] for row in rows], ["not_applicable"] * 3)
        self.assertEqual([row["status"] for row in run_novel_eval.recover_rows(store)], ["not_applicable"] * 3)
        self.assertEqual(store.state["dispatched_calls"], 0)
        driver.call.assert_not_called()
        self.assertEqual(store.state["stages"]["context/urban_short:25/L"]["status"], "failed")

    def test_full_context_budget_text_outside_context_stage_is_a_failure(self):
        for method in ("L", "B2"):
            with self.subTest(method=method):
                store = RunStore(self.scratch(), {})
                self.addCleanup(store.close)
                case = self.data["cases"]["urban_short:25"]
                driver = Mock()
                experiment = Experiment(self.data, [case], store, driver, mode="live", repeats=3,
                    context_bytes=48000, methods=[method])
                experiment.execute = Mock(side_effect=EvaluationError("完整前文超出共同上下文预算"))
                store.stage("experiment-matrix", {}, lambda: copy.deepcopy(experiment.results))
                self.assertEqual([row["status"] for row in experiment.run()], ["failed"] * 3)
                self.assertEqual([row["status"] for row in run_novel_eval.recover_rows(store)], ["failed"] * 3)
                driver.call.assert_not_called()

    def test_isolation_marker_in_password_cannot_authorize_a_production_database(self):
        require_isolated_database("postgres://user:password@localhost/novel_eval_run")
        for value in ("postgres://novel_eval:password@localhost/production", "postgres://user:novel_eval@localhost/production", "postgres://u:p@localhost/production?application_name=novel_eval"):
            with self.assertRaises(EvaluationError):
                require_isolated_database(value)

    def test_isolated_port_leases_exclude_other_stacks_and_bound_ports_then_release(self):
        with patch("novel_eval.environment.ROOT", self.scratch()), patch("novel_eval.environment.secrets.randbelow", return_value=0):
            with isolated_ports(3) as first:
                with isolated_ports(3) as second:
                    self.assertFalse(set(first) & set(second))
                ephemeral_start = int(Path("/proc/sys/net/ipv4/ip_local_port_range").read_text().split()[0])
                self.assertTrue(all(port < ephemeral_start for port in first + second))
            with socket.socket() as occupied:
                occupied.bind(("127.0.0.1", first[0]))
                with isolated_ports(3) as selected:
                    self.assertNotIn(first[0], selected)
            with self.assertRaisesRegex(RuntimeError, "startup failed"):
                with isolated_ports(3) as selected:
                    self.assertEqual(selected, first)
                    raise RuntimeError("startup failed")
            with isolated_ports(3) as selected:
                self.assertEqual(selected, first)

    def test_evaluation_builds_preserve_the_callers_target_and_lock(self):
        expected = (Path("/caller/target"), Path("/caller/build.lock"))
        with patch.dict("os.environ", {"CARGO_TARGET_DIR": str(expected[0])}), patch("novel_eval.environment.build_cache_paths", return_value=expected):
            self.assertEqual(evaluation_build_paths(), expected)

    def test_continuation_copies_an_isolated_stack_without_writing_the_source(self):
        root = self.scratch()
        source, destination = root / "source", root / "destination"
        (source / "bin").mkdir(parents=True)
        (source / "qdrant").mkdir()
        save_json(source / "setup.json", {"run_id": "fixture"})
        (source / "bin/test").write_text("binary")
        with patch("novel_eval.environment.subprocess.run") as copy_database:
            copy_evaluation_environment(source, destination, "postgres:16")
        command = copy_database.call_args.args[0]
        self.assertIn(f"type=bind,src={source / 'postgres'},dst=/source,readonly", command)
        self.assertEqual((destination / "bin/test").read_text(), "binary")
        self.assertEqual(read_json(source / "setup.json"), {"run_id": "fixture"})
        with self.assertRaisesRegex(EvaluationError, "新的隔离目录"):
            copy_evaluation_environment(source, destination, "postgres:16")

    def test_copied_stacks_keep_collection_identity_with_distinct_stable_containers(self):
        root = self.scratch()
        source = IsolatedEnvironment(root / "source")
        destination = root / "destination"
        save_json(destination / "setup.json", source.settings)
        copied = IsolatedEnvironment(destination, resume=True)
        resumed = IsolatedEnvironment(destination, resume=True)
        self.assertEqual(source.run_id, copied.run_id)
        self.assertEqual(source.settings, copied.settings)
        self.assertNotEqual(source.container, copied.container)
        self.assertEqual(copied.container, resumed.container)

    def test_isolated_stack_caps_default_async_threads_and_preserves_caller_setting(self):
        for configured, expected in ((None, "2"), ("4", "4")):
            values = {} if configured is None else {"TOKIO_WORKER_THREADS": configured}
            values["A4N_DATABASE_URL"] = "must-not-inherit"
            with patch.dict("os.environ", values, clear=True), patch("novel_eval.environment.isolated_ports", return_value=contextlib.nullcontext(list(range(32000, 32100)))), \
                 patch("novel_eval.environment.subprocess.run", side_effect=RuntimeError("stop before PostgreSQL")), \
                 patch("novel_eval.environment.stop_owned_workers"):
                isolated = IsolatedEnvironment(self.scratch() / "stack")
                with self.assertRaisesRegex(RuntimeError, "stop before PostgreSQL"):
                    isolated.__enter__()
                self.assertEqual(isolated.env["TOKIO_WORKER_THREADS"], expected)
                self.assertEqual(read_json(isolated.directory / "runtime-settings.json"), {"tokio_worker_threads": expected})
                self.assertNotIn("A4N_DATABASE_URL", isolated.env)

    def test_isolated_stack_allows_cold_index_recovery_before_starting_server(self):
        isolated = IsolatedEnvironment(self.scratch() / "stack")
        with patch("novel_eval.environment.subprocess.run", return_value=Mock(returncode=0)), \
             patch("novel_eval.environment.evaluation_build_paths", return_value=(SCRATCH / "build", SCRATCH / ".build.lock")), \
             patch("novel_eval.environment.shutil.copy2"), patch("novel_eval.environment.shutil.copytree"), \
             patch("novel_eval.environment.configure_onnxruntime"), patch("novel_eval.environment.stop_owned_workers"), \
             patch.object(isolated, "start", return_value=Mock()) as start, \
             patch("novel_eval.environment.wait_http") as wait, patch("novel_eval.environment.wait_qdrant_grpc"), \
             patch("novel_eval.environment.checked"):
            with isolated:
                self.assertEqual(wait.call_args_list[0].kwargs["timeout"], 600)
                self.assertTrue(wait.call_args_list[0].args[0].endswith("/healthz"))
                self.assertEqual([call.args[0] for call in start.call_args_list], ["qdrant", "server"])
        self.assertFalse(isolated.postgres_started)

    def test_restored_qdrant_waits_for_grpc_and_reports_startup_failure(self):
        process = Mock()
        process.poll.return_value = None
        with patch("novel_eval.environment.socket.create_connection", side_effect=[ConnectionRefusedError(), MagicMock()]) as connect, \
             patch("novel_eval.environment.time.sleep"):
            wait_qdrant_grpc(6334, process)
        self.assertEqual(connect.call_count, 2)
        process.poll.return_value = 1
        with self.assertRaisesRegex(EvaluationError, "gRPC 端口就绪前退出"):
            wait_qdrant_grpc(6334, process)

    def test_rust_driver_timeout_kills_the_owned_process_group(self):
        root = self.scratch()
        executable = root / "sleep-driver"
        executable.write_text("#!/usr/bin/env python3\nimport time\ntime.sleep(30)\n")
        executable.chmod(0o700)
        driver = RustDriver(executable, root / "driver", {}, timeout=.1)
        with self.assertRaisesRegex(EvaluationError, "Rust 评测驱动超时"):
            driver.call("fixture", {})

    def test_multi_hop_recall_counts_chunks_not_expanded_source_ids(self):
        groups = [["a"], ["b", "b2"]]
        ranked = [["a", "irrelevant"], [], [], [], [], ["b2"]]
        result = retrieval_metrics(groups, ranked, ["a"], relevant_pool_count=2)
        self.assertEqual(result["recall_at_5"], .5)
        self.assertEqual(result["recall_at_10"], 1)
        self.assertEqual(result["context_coverage"], .5)
        self.assertLess(result["ndcg_at_10"], 1)
        self.assertIsNone(retrieval_metrics([], [], [])["recall_at_10"])

    def test_old_state_wrong_citation_and_citation_spam_fail(self):
        case = self.data["cases"]["urban_short:01"]
        source = case["evidence"][0][0]
        visible = {row["id"] for row in visible_sources(self.data, case)}
        answer = {"answerable": True, "answers": {"地点": "社区二楼资料室"}, "citations": [source]}
        self.assertTrue(grade_answer(case, answer, visible)["hard_pass"])
        answer["answers"]["地点"] = "三号抽屉"
        self.assertFalse(grade_answer(case, answer, visible)["hard_pass"])
        answer["answers"]["地点"] = "社区二楼资料室"
        answer["citations"] = ["future:ch999:p01"]
        self.assertFalse(grade_answer(case, answer, visible)["hard_pass"])
        answer["citations"] = sorted(visible)
        self.assertFalse(grade_answer(case, answer, visible)["hard_pass"])

    def test_unknown_questions_require_abstention_without_claims_or_citations(self):
        case = self.data["cases"]["urban_short:06"]
        self.assertTrue(grade_answer(case, {"answerable": False, "answers": {}, "citations": []}, set())["hard_pass"])
        self.assertFalse(grade_answer(case, {"answerable": False, "answers": {"号码": "00"}, "citations": []}, set())["hard_pass"])

    def test_written_numbers_and_clock_formats_do_not_fake_logic_failures(self):
        self.assertEqual(normalized("二十五石"), normalized("25石"))
        self.assertEqual(normalized("十四时四十分"), normalized("14:40"))
        self.assertEqual(normalized("十时零七分"), normalized("10:07"))
        self.assertEqual(normalized("三千帕"), normalized("3000帕"))
        self.assertNotEqual(normalized("四十分钟"), normalized("十四分钟"))

    def test_blind_judge_quotes_and_bounds_are_verified(self):
        case = {"checks": ["保管人是甲"]}
        sources = [{"id": "s", "text": "钥匙归甲"}]
        result = {"checks": [{"criterion": "保管人是甲", "passed": True, "quote": "甲收好钥匙", "source_ids": ["s"], "reason": "与原文一致"}],
                  "scores": {key: 3 for key in ("causality", "character_voice", "outline_fulfillment", "pacing", "language")}}
        self.assertTrue(validate_writing(case, "甲收好钥匙。", sources, result)["semantic_hard_pass"])
        result["checks"][0]["quote"] = "乙拿走钥匙"
        with self.assertRaises(EvaluationError):
            validate_writing(case, "甲收好钥匙。", sources, result)
        result["checks"][0]["quote"] = ""
        result["scores"]["language"] = 6
        with self.assertRaises(EvaluationError):
            validate_writing(case, "甲收好钥匙。", sources, result)

    def test_reversed_pair_disagreement_requires_audit(self):
        self.assertEqual(pair_consensus({"winner": "A", "reason": "依据"}, {"winner": "B", "reason": "依据"})["winner"], "A")
        self.assertTrue(pair_consensus({"winner": "A", "reason": "依据"}, {"winner": "A", "reason": "依据"})["needs_audit"])

    def test_semantic_qrels_cannot_invent_source_or_candidate_quotes(self):
        source, candidates = [{"id": "s", "text": "甲持钥匙"}], [{"id": "c", "text": "钥匙由甲保管"}]
        result = {"ratings": [{"id": "c", "supports": ["s"], "quote": "钥匙由甲保管", "reason": "事实相同"}]}
        self.assertEqual(validate_alignment(source, candidates, result), {"c": ["s"]})
        result["ratings"][0]["supports"] = ["future"]
        with self.assertRaises(EvaluationError):
            validate_alignment(source, candidates, result)

    def test_semantic_qrels_match_candidate_ids_and_reject_missing_duplicate_or_fake_evidence(self):
        sources = [{"id": "s", "text": "甲持钥匙"}]
        candidates = [{"id": "a", "text": "甲拿着钥匙，乙守在门口。"}, {"id": "b", "text": "乙守在门口。"}]
        ratings = [{"id": "b", "supports": [], "quote": "", "reason": "没有交代钥匙"},
                   {"id": "a", "supports": ["s"], "quote": "甲拿着钥匙", "reason": "明确持有人"}]
        self.assertEqual(validate_alignment(sources, candidates, {"ratings": ratings}), {"a": ["s"], "b": []})
        for invalid in (ratings[:1], [ratings[0], ratings[0]], [ratings[0], {**ratings[1], "id": "unknown"}],
                        [ratings[0], {**ratings[1], "quote": "甲拿着钥匙乙守在门口"}]):
            with self.subTest(ratings=invalid), self.assertRaises(EvaluationError):
                validate_alignment(sources, candidates, {"ratings": invalid})

    def test_semantic_answer_review_keeps_exact_score_and_enforces_real_citations(self):
        case = {"answers": {"原因": ["停电"]}, "answerable": True}
        sources = [{"id": "s", "text": "断电以后灯箱无法使用。"}]
        response = {"answerable": True, "answers": {"原因": "断电"}, "citations": ["s"]}
        review = {"answer_correct": True, "citations_sufficient": True, "citation_precision": 1, "reason": "断电与停电在此处表示同一原因"}
        self.assertTrue(validate_answer_semantics(case, response, sources, review)["semantic_hard_pass"])
        response["citations"] = []
        self.assertFalse(validate_answer_semantics(case, response, sources, review)["semantic_hard_pass"])
        response["citations"] = ["future"]
        with self.assertRaises(EvaluationError):
            validate_answer_semantics(case, response, sources, review)

    def test_repeated_generations_do_not_inflate_independent_story_count(self):
        rows = []
        for story in range(3):
            for repeat in range(4):
                for method, score in (("M", 1), ("B2", 0)):
                    rows.append({"case_id": f"{story}:01", "story_id": str(story), "method": method,
                                 "repeat": repeat, "status": "completed", "metrics": {"hard_pass": score}})
        result = paired_comparison(rows, "hard_pass", draws=200)
        self.assertEqual(result["story_count"], 3)
        self.assertEqual(result["delta"], 1)
        self.assertEqual(result["ci95"], [1, 1])
        values = holm([{"p_value": .01}, {"p_value": .03}])
        self.assertEqual([row["p_holm"] for row in values], [.02, .03])

    def test_four_held_out_stories_keep_the_exact_test_resolution(self):
        rows = []
        cases = [row for row in select_cases(self.data, "full") if row["type"] in ("reasoning", "revision")]
        for case in cases:
            for repeat in range(1, 4):
                for method, value in (("M", True), ("B2", False)):
                    rows.append({"case_id": case["id"], "story_id": case["story_id"], "method": method,
                        "repeat": repeat, "status": "completed", "metrics": {"semantic_hard_pass": value}})
        result = paired_comparison(rows, "semantic_hard_pass", draws=100)
        self.assertEqual(result["story_count"], 4)
        self.assertEqual(result["paired_cases"], 80)
        self.assertEqual(result["paired_repetitions"], 240)
        self.assertEqual(result["p_value"], 0.125)

    def test_paired_metrics_match_repeat_and_count_pipeline_failure_as_task_failure(self):
        rows = [
            {"case_id": "s:1", "story_id": "s", "method": "M", "repeat": 1, "status": "failed"},
            {"case_id": "s:1", "story_id": "s", "method": "B2", "repeat": 1, "status": "completed", "metrics": {"hard_pass": True}},
            {"case_id": "s:1", "story_id": "s", "method": "M", "repeat": 2, "status": "completed", "metrics": {"hard_pass": True}},
        ]
        result = paired_comparison(rows, "hard_pass")
        self.assertEqual(result["delta"], -1)
        self.assertEqual(result["paired_repetitions"], 1)

    def test_matrix_and_report_keep_unrun_samples_and_mock_scope(self):
        cases = select_cases(self.data, "smoke")
        rows = matrix(cases, 3)
        self.assertGreater(len(rows), len(cases))
        self.assertEqual(len({row["key"] for row in rows}), len(rows))
        value = report(rows, {"mode": "mock", "dataset_sha256": "fixture"})
        self.assertFalse(value["execution_complete"])
        self.assertFalse(value["live_provider_tested"])
        self.assertEqual(value["primary_comparisons"], [])
        self.assertEqual(estimate(self.data, cases, 3)["matrix_rows"], len(rows))

    def test_expansion_cannot_drop_anchors_repeat_paragraphs_or_fake_length(self):
        chapter = {"paragraphs": ["钥匙仍归甲。", "乙尚未获知密码。"]}
        value = {"paragraphs": ["甲站在门口。", *chapter["paragraphs"], "雨落在石阶上。"]}
        self.assertGreater(validate_chapter(chapter, value, (10, 100))["chars"], 10)
        for paragraphs in (["乙已经拿到钥匙。"], [*chapter["paragraphs"], *chapter["paragraphs"]], list(reversed(chapter["paragraphs"]))):
            with self.assertRaises(EvaluationError):
                validate_chapter(chapter, {"paragraphs": paragraphs}, (1, 100))
        with self.assertRaisesRegex(EvaluationError, "字数"):
            validate_chapter(chapter, value, (1000, 2000))

    def test_rollouts_keep_independent_branches_and_five_saved_chapters(self):
        rows = rollout_plan(self.data, 3)
        self.assertEqual(len(rows), 60)
        self.assertEqual({row["story_id"] for row in rows}, {"mystery_long", "scifi_long"})
        branches = {(row["story_id"], row["method"], row["repeat"]) for row in rows}
        self.assertEqual(len(branches), 12)
        for story, method, repeat in branches:
            self.assertEqual([row["chapter"] for row in rows if (row["story_id"], row["method"], row["repeat"]) == (story, method, repeat)], list(range(31, 36)))

    def test_exhausted_call_budget_still_reads_completed_scores(self):
        store = RunStore(self.scratch(), {"max_calls": 1})
        self.addCleanup(store.close)
        case = self.data["cases"]["urban_short:13"]
        experiment = Experiment(self.data, [case], store, None, mode="live", repeats=1, context_bytes=48000, methods=["B2"])
        row = experiment.results[0]
        store.stage("result/" + row["key"], {"case": public_task(case), "method": "B2", "repeat": 1},
            lambda: {"metrics": {"semantic_hard_pass": False}})
        store.state["dispatched_calls"] = 1
        experiment.execute = Mock(side_effect=AssertionError("completed task replayed"))
        result = experiment.run()
        self.assertEqual(result[0]["status"], "completed")
        self.assertFalse(result[0]["metrics"]["semantic_hard_pass"])
        experiment.execute.assert_not_called()

    def test_published_report_counts_include_calls_after_case_scoring(self):
        identity = {"mode": "live", "dataset_sha256": "fixture", "continued_from": {"inherited_dispatched_calls": 7}}
        value = report([], identity, dispatched_calls=9)
        value["dispatched_calls"] = 12
        directory = self.scratch()
        run_novel_eval.write_report(directory, value)
        saved = read_json(directory / "report.json")
        self.assertEqual(saved["dispatched_calls"], 12)
        self.assertEqual(saved["new_dispatched_calls"], 5)
        self.assertEqual(saved["cases"], [])
        fresh = report([], {"mode": "live", "dataset_sha256": "fixture"})
        fresh["dispatched_calls"] = 1
        run_novel_eval.write_report(directory, fresh)
        self.assertTrue(read_json(directory / "report.json")["live_provider_tested"])

    def test_rollouts_use_recorded_mutations_and_validated_judgments_without_rewriting_saved_steps(self):
        store = RunStore(self.scratch(), {})
        self.addCleanup(store.close)
        dataset = {**self.data, "stories": {"mystery_long": self.data["stories"]["mystery_long"]}}
        production = Mock()
        production.project.return_value = (42, {})
        production.prepare.return_value = {"sources": {"reference_context": None, "context_before": None}}
        production.retrieve.return_value = {"ranked": [], "context": "资料"}
        production.continued_stage.side_effect = lambda key, inputs, action, _recover: store.stage(key, inputs, action)
        request = {"messages": [{"role": "user", "content": "实际生产预览"}]}
        production.command.side_effect = lambda command, _args: {"steps": [{"state": "ready", "request": request,
            "messages": request["messages"], "context_manifest": {}}]} if command == "preview_chapter_prompt" else {"id": 101}
        driver = Mock()
        driver.call.return_value = {"request": {"messages": []}, "manifest": {}}
        experiment = Experiment(dataset, [], store, driver, mode="live", repeats=1, context_bytes=48000, production=production)
        experiment.results = [{"method": "M"}]
        experiment.chat = Mock(return_value={"response": {"message": {"content": "已保存正文"}}, "planned_request": request})
        experiment.judged = Mock(return_value={"validated": {"semantic_hard_pass": False}})
        result = run_rollouts(experiment)
        self.assertEqual([row["status"] for row in result["steps"]], ["completed"] * 5)
        self.assertEqual(result["branches"][0]["first_contradiction_chapter"], 31)
        self.assertEqual(production.continued_stage.call_count, 5)
        self.assertEqual(production.analyze_recorded.call_count, 5)
        self.assertEqual(experiment.judged.call_count, 5)
        self.assertEqual(experiment.chat.call_count, 5)
        self.assertEqual(experiment.chat.call_args.args[1], request)
        production.prepare.assert_not_called()
        production.retrieve.assert_not_called()
        driver.call.assert_not_called()
        run_rollouts(experiment)
        self.assertEqual(experiment.chat.call_count, 5)

    def test_rollout_rejects_changed_outgoing_messages_before_saving(self):
        store = RunStore(self.scratch(), {})
        self.addCleanup(store.close)
        dataset = {**self.data, "stories": {"mystery_long": self.data["stories"]["mystery_long"]}}
        production = Mock()
        production.project.return_value = (42, {})
        request = {"messages": [{"role": "user", "content": "冻结预览"}]}
        production.command.return_value = {"steps": [{"state": "ready", "request": request,
            "messages": request["messages"], "context_manifest": {}}]}
        experiment = Experiment(dataset, [], store, None, mode="live", repeats=1, context_bytes=48000, production=production)
        experiment.results = [{"method": "M"}]
        experiment.chat = Mock(return_value={"response": {"message": {"content": "保留响应"}},
            "planned_request": {"messages": [{"role": "user", "content": "变更消息"}]}})
        result = run_rollouts(experiment)
        self.assertEqual([row["status"] for row in result["steps"]], ["failed"] + ["blocked_by_previous_chapter"] * 4)
        self.assertIn("最终消息与生产预览不一致", result["steps"][0]["error"])
        production.continued_stage.assert_not_called()
        experiment.chat.assert_called_once()

    def test_rollout_successor_reuses_frozen_assembly_after_grading_failure(self):
        source = self.scratch()
        identity = {"models": {role: {"model": "fixture"} for role in ("writer", "embedding", "judge")}}
        old = RunStore(source, identity)
        case = {"id": "rollout/story/B2/1/31", "query": "固定任务"}
        inputs = {"case": case, "project_id": 42, "prefix_sha256": "unchanged"}
        request = {"request": {"messages": [{"role": "user", "content": "原检索结果"}]}, "manifest": {}}
        old.stage(case["id"] + "/assembly", inputs, lambda: request)
        old.stage("source-snapshot", {}, lambda: {"files": {}, "build_environment": {}})
        old.close()
        successor = RunStore(self.scratch(), identity)
        self.addCleanup(successor.close)
        reuse_completed_stages(successor, source, {"files": {}, "build_environment": {}})
        self.assertEqual(successor.stage(case["id"] + "/assembly", inputs, lambda: self.fail("assembly replayed")), request)

    def test_failed_structured_pipeline_does_not_block_raw_baseline_grading(self):
        store = RunStore(self.scratch(), {})
        self.addCleanup(store.close)
        case = self.data["cases"]["urban_short:02"]
        experiment = Experiment(self.data, [case], store, None, mode="live", repeats=1, context_bytes=48000)
        source = case["evidence"][0][0]
        def context(task, method):
            if method in ("M", "A_single", "A_time"):
                raise RuntimeError("analysis CLI timed out; state uncertain")
            return {"trace": {"ranked": [{"id": method, "content": "杜闻保管钥匙"}]}, "text": "杜闻保管钥匙"}
        experiment.context = context
        def judge(key, request, **_):
            payload = json.loads(request["messages"][1]["content"])
            self.assertTrue(all(row["id"].startswith("candidate-") for row in payload["candidates"]))
            result = {"ratings": [{"id": row["id"], "supports": [source], "quote": "杜闻保管钥匙", "reason": "符合交接事实"}
                                  for row in payload["candidates"]]}
            return {"response": {"message": {"content": json.dumps(result, ensure_ascii=False)}}}
        experiment.chat = judge
        result = experiment.alignment(case)
        self.assertIn("M", result["unavailable_methods"])
        self.assertEqual(result["supports"]["context/B2"], [source])
        self.assertGreater(result["relevant_pool_count"], 0)

    def test_judge_balance_failure_preserves_generation_and_stops_repeated_judge_calls(self):
        store = RunStore(self.scratch(), {})
        self.addCleanup(store.close)
        case = self.data["cases"]["urban_short:25"]
        response = {"response": {"message": {"content": "已保存的正文"}}}
        driver = Mock()
        driver.call.side_effect = [response, EvaluationError("402 Payment Required: insufficient_balance_error")]
        models = {role: {"model": "fixture-" + role, "max_output_tokens": 2048} for role in ("writer", "judge")}
        experiment = Experiment(self.data, [case], store, driver, mode="live", repeats=1,
            context_bytes=48000, models=models, methods=["B2"])
        experiment.context = lambda *_: {"text": "可见资料", "rows": [], "request": None, "ranked_ids": [], "context_ids": []}
        rows = experiment.run()
        self.assertEqual(rows[0]["status"], "pending_evaluation")
        self.assertTrue(rows[0]["generation_completed"])
        self.assertEqual(store.state["stages"]["generation/" + rows[0]["key"]]["status"], "completed")
        with self.assertRaises(JudgeUnavailable):
            experiment.chat("another-judge", {"messages": []}, judge=True)
        self.assertEqual(driver.call.call_count, 2)
        self.assertEqual(experiment.chat("generation/" + rows[0]["key"], driver.call.call_args_list[0].args[1]["request"]), response)

    def test_answer_generation_is_saved_before_retrieval_grading_can_fail(self):
        store = RunStore(self.scratch(), {})
        self.addCleanup(store.close)
        case = self.data["cases"]["urban_long:16"]
        response = {"response": {"message": {"content": '{"answerable":true,"answers":{},"citations":[]}'}}}
        driver = Mock()
        driver.call.return_value = response
        experiment = Experiment(self.data, [case], store, driver, mode="live", repeats=1,
            context_bytes=48000, models={"writer": {"model": "fixture"}}, methods=["B2"])
        experiment.context = lambda *_: {"text": "可见资料", "rows": [], "source_index": ""}
        experiment.score_retrieval = Mock(side_effect=JudgeUnavailable("评审暂不可用"))
        rows = experiment.run()
        self.assertEqual(rows[0]["status"], "pending_evaluation")
        self.assertTrue(rows[0]["generation_completed"])
        self.assertEqual(driver.call.call_count, 1)

    def test_full_writing_uses_the_frozen_production_preview_request(self):
        store = RunStore(self.scratch(), {})
        self.addCleanup(store.close)
        case = self.data["cases"]["urban_short:30"]
        request = {"messages": [{"role": "system", "content": "生产模板"}, {"role": "user", "content": "实际资料，相关度0.048"}]}
        production = Mock()
        production.retrieve.return_value = {"ranked": [], "context": "独立检索，相关度0.047"}
        production.command.return_value = {"steps": [{"state": "ready", "request": request,
            "messages": request["messages"], "context_manifest": {"packs": []}}]}
        experiment = Experiment(self.data, [case], store, None, mode="live", repeats=1, context_bytes=48000,
            production=production, methods=["M"])
        experiment.prepared = lambda *_: {"sources": {"reference_context": "", "context_before": ""}, "search": {"project_id": 1}}
        experiment.assemble = lambda *_args, **_kwargs: self.fail("M writing must use the production request")
        context = experiment.context(case, "M")
        self.assertEqual(context["request"]["request"], request)
        self.assertIn("相关度0.048", context["text"])
        self.assertTrue(context["request"]["production_preview"])

    def test_invalid_judge_quotes_get_one_correction_without_changing_the_body(self):
        case = {"checks": ["保管人是甲"]}
        body = "甲收好钥匙。"
        sources = [{"id": "s", "text": "钥匙由甲保管"}]
        valid = {"checks": [{"criterion": "保管人是甲", "passed": True, "quote": "甲收好钥匙", "source_ids": ["s"], "reason": "符合原文"}],
                 "scores": {key: 3 for key in ("causality", "character_voice", "outline_fulfillment", "pacing", "language")}}
        invalid = copy.deepcopy(valid)
        invalid["checks"][0]["quote"] = "乙拿走钥匙"
        for repaired in (True, False):
            with self.subTest(repaired=repaired):
                store = RunStore(self.scratch(), {})
                self.addCleanup(store.close)
                driver = Mock()
                driver.call.side_effect = [{"response": {"message": {"content": json.dumps(decision, ensure_ascii=False)}}}
                                           for decision in (invalid, valid if repaired else invalid)]
                experiment = Experiment(self.data, [], store, driver, mode="live", repeats=1, context_bytes=48000,
                    models={"judge": {"model": "fixture", "max_output_tokens": 2048}})
                request = {"messages": [{"role": "user", "content": body}]}
                validate = lambda value: validate_writing(case, body, sources, value)
                if repaired:
                    result = experiment.judged("writing-judge/fixture", request, validate)
                    self.assertTrue(result["validated"]["semantic_hard_pass"])
                    experiment.judged("writing-judge/fixture", request, validate)
                else:
                    with self.assertRaisesRegex(EvaluationError, "不是候选原文"):
                        experiment.judged("writing-judge/fixture", request, validate)
                self.assertEqual(driver.call.call_count, 2)
                self.assertEqual(driver.call.call_args_list[0].args[1]["request"]["messages"][0]["content"], body)
                correction = driver.call.call_args_list[1].args[1]["request"]["messages"][-1]["content"]
                self.assertIn("model_output_correction", correction)
                original = store.state["stages"]["writing-judge/fixture"]
                self.assertIn("乙拿走钥匙", read_json(store.directory / original["artifact"])["response"]["message"]["content"])
        store = RunStore(self.scratch(), {})
        self.addCleanup(store.close)
        negative = copy.deepcopy(valid)
        negative["checks"][0]["passed"] = False
        driver = Mock()
        driver.call.return_value = {"response": {"message": {"content": json.dumps(negative, ensure_ascii=False)}}}
        experiment = Experiment(self.data, [], store, driver, mode="live", repeats=1, context_bytes=48000,
            models={"judge": {"model": "fixture", "max_output_tokens": 2048}})
        result = experiment.judged("writing-judge/negative", request, validate)
        self.assertFalse(result["validated"]["semantic_hard_pass"])
        self.assertEqual(driver.call.call_count, 1)

    def test_complete_original_evidence_is_counted_even_when_semantic_judge_misses_it(self):
        store = RunStore(self.scratch(), {})
        self.addCleanup(store.close)
        case = self.data["cases"]["urban_short:02"]
        source = self.data["sources"][case["evidence"][0][0]]
        experiment = Experiment(self.data, [case], store, None, mode="live", repeats=1, context_bytes=48000)
        experiment.context = lambda *_: {"rows": [source], "context_ids": [source["id"]], "text": source["text"],
            "trace": {"ranked": [{"id": "chunk", "content": source["text"]}]}}
        calls = []
        def judge(key, request, **_):
            calls.append(key)
            payload = json.loads(request["messages"][1]["content"])
            ratings = [{"id": row["id"], "supports": [], "quote": "", "reason": "未找到支持"}
                       for row in payload["candidates"]]
            return {"response": {"message": {"content": json.dumps({"ratings": ratings})}}}
        experiment.chat = judge
        metrics = experiment.execute({"case_id": case["id"], "method": "B2"})["metrics"]
        self.assertEqual(metrics["context_coverage"], 1)
        self.assertEqual(metrics["recall_at_10"], 1)
        self.assertEqual(metrics["ndcg_at_10"], 1)
        self.assertEqual(calls, [])

    def test_alignment_only_reads_methods_selected_in_the_frozen_matrix(self):
        store = RunStore(self.scratch(), {})
        self.addCleanup(store.close)
        case = self.data["cases"]["urban_short:02"]
        source = self.data["sources"][case["evidence"][0][0]]
        experiment = Experiment(self.data, [case], store, None, mode="live", repeats=1, context_bytes=48000,
            methods=["B2", "M"])
        calls = []
        def context(task, method):
            calls.append(method)
            self.assertIn(method, ("B2", "M"))
            return {"text": source["text"], "trace": {"ranked": [{"id": method, "content": source["text"]}]}}
        experiment.context = context
        experiment.chat = lambda *args, **kwargs: self.fail("complete source evidence needs no model call")
        result = experiment.alignment(case)
        self.assertEqual(calls, ["B2", "M"])
        self.assertEqual(result["supports"]["context/M"], [source["id"]])
        experiment.results = [row for row in experiment.results if row["method"] == "B2"]
        with self.assertRaisesRegex(EvaluationError, "阶段输入已变化"):
            experiment.alignment(case)

    def test_partial_original_evidence_still_requires_alignment_for_missing_facts(self):
        store = RunStore(self.scratch(), {})
        self.addCleanup(store.close)
        case = self.data["cases"]["urban_short:16"]
        self.assertGreater(len(case["evidence"]), 1)
        source = self.data["sources"][case["evidence"][0][0]]
        experiment = Experiment(self.data, [case], store, None, mode="live", repeats=1, context_bytes=48000)
        experiment.context = lambda *_: {"text": source["text"], "trace": {"ranked": [{"id": "chunk", "content": source["text"]}]}}
        calls = []
        def judge(key, request, **_):
            calls.append(key)
            payload = json.loads(request["messages"][1]["content"])
            ratings = [{"id": row["id"], "supports": [], "quote": "", "reason": "未找到支持"}
                       for row in payload["candidates"]]
            return {"response": {"message": {"content": json.dumps({"ratings": ratings})}}}
        experiment.chat = judge
        labels = experiment.alignment(case)
        self.assertTrue(calls)
        self.assertEqual(labels["supports"]["context/M"], [source["id"]])

    def test_failed_and_unrun_cases_are_in_task_success_denominator(self):
        case = next(row for row in select_cases(self.data, "smoke") if row["type"] == "reasoning")
        rows = matrix([case], 1)
        for row in rows:
            row.update(status="completed", metrics={"hard_pass": True})
        rows[0].update(status="failed", metrics={})
        value = report(rows, {"mode": "mock"})
        self.assertLess(value["summary"]["task_pass_over_planned"], 1)
        self.assertFalse(value["execution_complete"])


class NovelReceiptsTest(unittest.TestCase):
    def setUp(self):
        SCRATCH.mkdir(exist_ok=True)
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory(prefix="novel-eval-unit-", dir=SCRATCH)))

    def test_successor_corrects_inherited_invalid_judgment_once_and_keeps_negative_scores(self):
        identity = {"dataset_sha256": "seed", "context_bytes": 48000, "repeats": 1, "profile": "dev", "max_output_tokens": 12000,
                    "models": {role: {"model": "fixture", "max_output_tokens": 2048} for role in ("writer", "embedding", "judge")}}
        snapshot = {"files": {}, "build_environment": {}}
        request = {"messages": [{"role": "user", "content": "固定正文"}]}
        key = "writing-judge/task/M/1"
        invalid = {"response": {"message": {"content": '{"score":"invalid"}'}}}
        def validate(value):
            if type(value.get("score")) is not int:
                raise EvaluationError("score must be an integer")
            return {"passed": value["score"] > 0}
        for outcome in ("negative", "invalid", "network"):
            with self.subTest(outcome=outcome):
                source = self.root / outcome / "old"
                old = RunStore(source, identity)
                old.stage("source-snapshot", {}, lambda: snapshot)
                driver = Mock()
                driver.call.return_value = invalid
                experiment = Experiment({}, [], old, driver, mode="live", repeats=1, context_bytes=48000, models=identity["models"])
                with self.assertRaisesRegex(EvaluationError, "integer"):
                    experiment.judged(key, request, validate)
                self.assertEqual(driver.call.call_count, 2)
                old.close()
                before = (source / "run.json").read_bytes()
                successor = RunStore(self.root / outcome / "new", {**identity, "continued_from": {"directory": str(source)}})
                self.addCleanup(successor.close)
                reuse_completed_stages(successor, source, snapshot)
                driver = Mock()
                driver.call.return_value = invalid if outcome == "invalid" else {"response": {"message": {"content": '{"score":0}'}}}
                if outcome == "network":
                    driver.call.side_effect = EvaluationError("network disconnected")
                experiment = Experiment({}, [], successor, driver, mode="live", repeats=1, context_bytes=48000, models=identity["models"])
                if outcome == "negative":
                    self.assertFalse(experiment.judged(key, request, validate)["validated"]["passed"])
                    self.assertFalse(experiment.judged(key, request, validate)["validated"]["passed"])
                else:
                    with self.assertRaisesRegex(EvaluationError, "integer" if outcome == "invalid" else "network"):
                        experiment.judged(key, request, validate)
                    with self.assertRaisesRegex(EvaluationError, "不自动重发"):
                        experiment.judged(key, request, validate)
                self.assertEqual(driver.call.call_count, 1)
                self.assertIn(key + "/repair-2", successor.state["stages"])
                self.assertNotIn(key + "/repair-3", successor.state["stages"])
                self.assertEqual((source / "run.json").read_bytes(), before)

    def test_cli_continuation_ignores_frontend_changes_but_keeps_backend_and_prompt_binding(self):
        source = self.root / "old"
        old = RunStore(source, {})
        snapshot = {"files": {"crates/backend.rs": "rust-v1", "prompts/novel.md": "prompt-v1",
            "frontend/src/settings.tsx": "ui-v1"}, "build_environment": {}}
        old.stage("source-snapshot", {}, lambda: snapshot)
        old.close()
        current = copy.deepcopy(snapshot)
        current["files"]["frontend/src/settings.tsx"] = "ui-v2"
        current["files"]["frontend/e2e/settings.ts"] = "new-ui-test"
        validate_continuation_source(source, current)
        for name in ("crates/backend.rs", "prompts/novel.md"):
            changed = copy.deepcopy(current)
            changed["files"][name] = "changed"
            with self.assertRaisesRegex(EvaluationError, "业务源码"):
                validate_continuation_source(source, changed)

    def test_cli_successor_shares_source_readers_and_rejects_an_active_writer(self):
        source, destination = self.root / "old", self.root / "new"
        source.mkdir()
        config = self.root / "models.json"
        save_json(config, {"models": {"embedding": {"backend": "fastembed"},
            "writer": {"model": "writer"}, "judge": {"model": "judge"}}})
        arguments = [str(ENTRYPOINT), "run", "--mode", "live", "--profile", "dev", "--start-isolated",
            "--continue-from", str(source), "--report-dir", str(destination), "--config", str(config), "--max-calls", "1"]
        with (source / ".invocation.lock").open("a") as first, (source / ".invocation.lock").open("a") as second:
            fcntl.flock(first, fcntl.LOCK_SH | fcntl.LOCK_NB)
            fcntl.flock(second, fcntl.LOCK_SH | fcntl.LOCK_NB)
            with patch.object(sys, "argv", arguments), contextlib.redirect_stderr(io.StringIO()), \
                 patch.object(run_novel_eval, "validate_continuation_source", side_effect=EvaluationError("stop before copying")) as validate:
                self.assertEqual(run_novel_eval.main(), 1)
                validate.assert_called_once()
            fcntl.flock(second, fcntl.LOCK_UN)
            fcntl.flock(first, fcntl.LOCK_EX | fcntl.LOCK_NB)
            errors = io.StringIO()
            with patch.object(sys, "argv", arguments), contextlib.redirect_stderr(errors), \
                 patch.object(run_novel_eval, "validate_continuation_source") as validate:
                self.assertEqual(run_novel_eval.main(), 1)
                validate.assert_not_called()
            self.assertIn("来源评测仍在运行", errors.getvalue())
        self.assertFalse((destination / "stack").exists())

    def test_relays_keep_model_request_timeouts_separate_from_the_run_budget(self):
        store = RunStore(self.root, {})
        self.addCleanup(store.close)
        models = {role: {"base_url": "https://example.com/v1", "api_key": "fixture-key", "timeout_secs": timeout,
                         "max_output_tokens": 2048, "identity": {}}
                  for role, timeout in (("writer", 300), ("judge", 120))}
        stack, _, proxies = relayed_models(models, store, max_calls=10, max_output_tokens=2048, timeout_seconds=7200)
        with stack:
            self.assertEqual(proxies["writer"].request_timeout_seconds, 300)
            self.assertEqual(proxies["judge"].request_timeout_seconds, 120)
            self.assertEqual(store.state["dispatched_calls"], 0)

    def test_successor_reuses_generations_but_excludes_a_changed_judges_scores(self):
        source = self.root / "old"
        identity = {"dataset_sha256": "seed", "context_bytes": 48000, "repeats": 1, "profile": "dev", "max_output_tokens": 12000,
                    "methods": ["B2"], "models": {"writer": {"model": "luna"}, "embedding": {"model": "bge"}, "judge": {"model": "deepseek"}}}
        old = RunStore(source, identity)
        snapshot = {"files": {"crates/test.rs": "rust-v1", "scripts/tests/novel_eval/runner.py": "scheduler-v1"}, "build_environment": {}}
        old.stage("source-snapshot", {}, lambda: snapshot)
        old.stage("dataset-snapshot", {}, lambda: {"cases": {"writing": {"id": "writing", "type": "writing"}}})
        old.stage("context/writing/M", {}, lambda: {"request": {"request": {"messages": []}}})
        old.stage("generation/writing/M/1", {}, lambda: {"text": "旧适配器生成"})
        old.stage("generation/task/B2/1", {"prompt": "原问题"}, lambda: {"text": "原答案"})
        old.stage("qrels/task", {}, lambda: {"model": "deepseek"})
        old.stage("writing-judge/task/B2/1", {}, lambda: {"model": "deepseek"})
        old.stage("result/task/B2/1", {}, lambda: {"metrics": {"hard_pass": True}})
        with self.assertRaises(RuntimeError):
            old.stage("generation/unknown/B2/1", {}, lambda: (_ for _ in ()).throw(RuntimeError("unknown outcome")))
        for operation in ("generate", "save", "analyze"):
            with self.assertRaises(RuntimeError):
                old.stage("rollout/story/M/1/31/" + operation, {}, lambda: (_ for _ in ()).throw(RuntimeError("unknown rollout outcome")))
        old.state["dispatched_calls"] = 7
        save_json(source / "run.json", old.state)
        save_json(source / "provider-usage.json", {"writer": [{"status": 200}], "judge": [{"status": 402}]})
        old.close()
        before = (source / "run.json").read_bytes()
        new_identity = copy.deepcopy(identity)
        new_identity["models"]["judge"]["model"] = "luna"
        new = RunStore(self.root / "new", new_identity)
        self.addCleanup(new.close)
        current = copy.deepcopy(snapshot)
        current["files"]["scripts/tests/novel_eval/runner.py"] = "scheduler-v2"
        reuse_completed_stages(new, source, current)
        self.assertEqual(new.stage("generation/task/B2/1", {"prompt": "原问题"}, lambda: self.fail("paid call replayed")), {"text": "原答案"})
        self.assertNotIn("qrels/task", new.state["stages"])
        self.assertNotIn("result/task/B2/1", new.state["stages"])
        self.assertNotIn("writing-judge/task/B2/1", new.state["stages"])
        self.assertNotIn("context/writing/M", new.state["stages"])
        self.assertNotIn("generation/writing/M/1", new.state["stages"])
        for operation in ("generate", "save", "analyze"):
            receipt = new.state["stages"]["rollout/story/M/1/31/" + operation]
            self.assertEqual(receipt["status"], "uncertain")
            self.assertEqual(receipt["reused_from"], str(source))
        with self.assertRaisesRegex(EvaluationError, "不自动重发"):
            new.stage("generation/unknown/B2/1", {}, lambda: self.fail("uncertain call replayed"))
        self.assertEqual(new.state["dispatched_calls"], 7)
        self.assertEqual(read_json(new.directory / "provider-usage.json")["judge"], [])
        self.assertEqual(read_json(new.directory / "inherited-provider-usage.json")["judge"], [{"status": 402}])
        self.assertEqual((source / "run.json").read_bytes(), before)
        current["files"]["crates/test.rs"] = "rust-v2"
        with self.assertRaisesRegex(EvaluationError, "业务源码"):
            reuse_completed_stages(new, source, current)

    def test_self_evaluation_is_labeled_without_independent_review_claims(self):
        value = report([], {"mode": "live", "judge_relationship": "same_model"})
        self.assertTrue(any("同模型自评" in line for line in value["limits"]))
        self.assertFalse(value["confirmatory_claims_allowed"])

    def test_resume_reuses_complete_stage_and_rejects_changed_input(self):
        calls = []
        store = RunStore(self.root, {"version": "v1"})
        result = store.stage("generate", {"input": 1}, lambda: calls.append(1) or {"content": "成果"})
        store.close()
        resumed = RunStore(self.root, {"version": "v1"}, resume=True)
        self.addCleanup(resumed.close)
        self.assertEqual(resumed.stage("generate", {"input": 1}, lambda: self.fail("must not call twice")), result)
        self.assertEqual(calls, [1])
        with self.assertRaises(EvaluationError):
            resumed.stage("generate", {"input": 2}, lambda: {})

    def test_revision_analysis_uses_new_content_and_completed_revision_is_not_redispatched(self):
        store = RunStore(self.root, {})
        self.addCleanup(store.close)
        production = Production(None, None, store, 1, {})
        calls = []
        def analyze(name, args):
            calls.append((name, args))
            return {"warnings": [], "chapter": {"analysis_sync_can_resume": False}, "revision": len(calls)}
        production.command = analyze
        first = store.stage("original/analysis", {"content": "钥匙归甲"}, lambda: production.analyze(7))
        edited = store.stage("revision/analyze", {"content": "钥匙归乙"}, lambda: production.analyze(7))
        resumed = store.stage("revision/analyze", {"content": "钥匙归乙"}, lambda: self.fail("completed revision must be reused"))
        self.assertEqual([first["revision"], edited["revision"], resumed["revision"]], [1, 2, 2])
        self.assertEqual(len(calls), 2)

    def test_analyzed_prefixes_clone_only_visible_chapters_and_analyze_the_delta(self):
        store = RunStore(self.root, {})
        self.addCleanup(store.close)
        production = Production(None, None, store, 1, {})
        story = {"id": "story", "length_class": "short"}
        rows = [{"id": str(n), "chapter": n, "title": f"第{n}章", "text": f"第{n}章正文"} for n in range(1, 4)]
        projects = {1: []}
        calls, analyses = [], []

        def command(name, value):
            calls.append(name)
            project_id = value.get("project_id", 1)
            if name == "list_chapters":
                return copy.deepcopy(projects[project_id])
            if name == "import_chapter":
                chapter = {"id": project_id * 10 + value["chapter_number"], "chapter_number": value["chapter_number"],
                           "title": value["title"], "content": value["content"], "analysis_data": None}
                projects[project_id].append(chapter)
                return copy.deepcopy(chapter)
            if name == "generate_chapter_analysis":
                chapter = next(ch for chapters in projects.values() for ch in chapters if ch["id"] == value["chapter_id"])
                analyses.append(chapter["content"])
                chapter["analysis_data"] = {"summary": chapter["content"], "_meta": {"chapter_id": chapter["id"], "project_id": project_id}}
                return {"chapter": {**chapter, "analysis_sync_can_resume": False}, "warnings": []}
            if name == "get_project_fact_feedback":
                return {"can_resume": False, "error": None, "workflow_status": None, "interval_chapters": 5,
                        "consolidated_chapters": [], "pending_chapters": list(range(1, len(projects[project_id]) + 1)), "legacy_chapters": []}
            if name == "export_project_family_data":
                return {"saved": copy.deepcopy(projects[value["root_project_id"]])}
            if name == "import_project_family_upload":
                project_id = max(projects) + 1
                projects[project_id] = copy.deepcopy(value["saved"])
                for chapter in projects[project_id]:
                    chapter["id"] = project_id * 10 + chapter["chapter_number"]
                    chapter["analysis_data"]["_meta"] = {"chapter_id": chapter["id"], "project_id": project_id}
                return [{"id": project_id}]
            if name == "rag_ingest_all":
                return {"added_count": len(projects[project_id])}
            self.fail("unexpected command: " + name)

        production.command = command
        with patch("novel_eval.production.checked", return_value=({"data": {"id": 1}}, None)) as create:
            production.project(story, 2, rows[:2], label="fixed-prefix")
            first, chapters = production.project(story, 1, rows[:1], label="revision-first")
            last, _ = production.project(story, 3, rows, label="fixed-prefix")
            production.project(story, 3, rows, label="fixed-prefix")
        self.assertEqual(create.call_count, 1)
        self.assertEqual(len(projects[first]), 1)
        self.assertEqual(chapters, {1: first * 10 + 1})
        self.assertEqual(len(projects[last]), 3)
        self.assertEqual(analyses, [row["text"] for row in rows])
        self.assertEqual(calls.count("rag_ingest_all"), 2)
        self.assertEqual([ch["content"] for ch in projects[1]], [row["text"] for row in rows[:2]])
        changed = copy.deepcopy(rows[:2])
        changed[1]["text"] = "修订后的事实"
        self.assertEqual(len(production.prefix(story, 2, changed)["chapters"]), 1)
        self.assertIsNone(production.prefix({**story, "id": "other-story"}, 3, rows))
        with self.assertRaisesRegex(EvaluationError, "未来章节"):
            production.save_prefix({**story, "id": "future"}, 1, rows[:1], 1)
        production.save_prefix({**story, "id": "future"}, 1, rows[:1], first)
        self.assertEqual(production.prefix({**story, "id": "future"}, 1, rows[:1])["source_project_id"], first)

    def test_prefix_equivalence_preserves_facts_and_rejects_stale_analysis(self):
        chapter = {"chapter_number": 1, "title": "序章", "content": "甲持钥匙", "analysis_data": {
            "summary": "甲持钥匙", "_meta": {"project_id": 1, "chapter_id": 7, "content_hash": "same"},
            "foreshadowing": {"planted": [{"id": "3", "description": "甲尚未开门"}]}}}
        cloned = copy.deepcopy(chapter)
        cloned["analysis_data"]["_meta"].update(project_id=2, chapter_id=8)
        cloned["analysis_data"]["foreshadowing"]["planted"][0]["id"] = "9"
        self.assertEqual(Production.chapter_state([chapter]), Production.chapter_state([cloned]))
        cloned["analysis_data"]["summary"] = "乙持钥匙"
        self.assertNotEqual(Production.chapter_state([chapter]), Production.chapter_state([cloned]))
        cloned["analysis_data"]["_meta"]["fact_feedback_rebuild_required"] = True
        with self.assertRaisesRegex(EvaluationError, "需要重建"):
            Production.chapter_state([cloned])

    def test_continued_analysis_resumes_saved_sync_and_rejects_changed_content(self):
        store = RunStore(self.root, {})
        self.addCleanup(store.close)
        key = "project/story/3/analyzed/analysis/1"
        store.stage(key, {"chapter_id": 7, "content": "原正文"}, lambda: {})
        store.state["stages"][key].update(status="uncertain", reused_from="old")
        production = Production(None, None, store, 1, {})
        production.command = Mock(side_effect=[
            {"content": "原正文", "analysis_sync_can_resume": True, "analysis_sync_status": "failed"},
            {"content": "原正文", "analysis_sync_can_resume": False, "analysis_sync_status": "completed", "analysis_sync_error": None}])
        result = production.analyze_recorded(key, 2, 7, "原正文")
        self.assertTrue(result["resumed"])
        self.assertEqual([call.args[0] for call in production.command.call_args_list], ["get_chapter", "resume_chapter_analysis_sync"])
        production.analyze_recorded(key, 2, 7, "原正文")
        self.assertEqual(production.command.call_count, 2)
        production.command = Mock(return_value={"content": "已修改", "analysis_sync_can_resume": True})
        with self.assertRaisesRegex(EvaluationError, "正文已变化"):
            production.resume_analysis(2, 7, "原正文")
        self.assertEqual(production.command.call_count, 1)

    def test_explicit_successor_can_resume_a_previously_failed_resume_once(self):
        store = RunStore(self.root, {"continued_from": {"directory": "previous"}})
        self.addCleanup(store.close)
        key = "project/story/3/analyzed/analysis/1"
        store.stage(key, {"chapter_id": 7, "content": "原正文"}, lambda: {})
        store.state["stages"][key].update(status="uncertain", reused_from="old")
        store.stage(key + "/resume", {"chapter_id": 7, "content": "原正文"},
                    lambda: {"chapter": {"content": "原正文"}})
        store.state["stages"][key + "/resume"].update(status="failed", reused_from="previous")
        production = Production(None, None, store, 1, {})
        production.command = Mock(side_effect=[
            {"content": "原正文", "analysis_sync_can_resume": True},
            {"content": "原正文", "analysis_sync_can_resume": False, "analysis_sync_status": "completed"}])
        result = production.analyze_recorded(key, 2, 7, "原正文")
        self.assertTrue(result["resumed"])
        self.assertEqual(production.analyze_recorded(key, 2, 7, "原正文"), result)
        self.assertEqual(production.command.call_count, 2)
        self.assertEqual(store.state["stages"][key + "/resume"]["status"], "failed")

    def test_changed_continuation_inputs_and_current_failures_never_dispatch(self):
        store = RunStore(self.root, {"continued_from": {"directory": "previous"}})
        self.addCleanup(store.close)
        production = Production(None, None, store, 1, {})
        production.command = Mock(side_effect=AssertionError("must not call the server"))
        key = "revision/story:33/analyze"
        store.stage(key, {"chapter_id": 7, "content": "原正文"}, lambda: {})
        store.state["stages"][key].update(status="failed", reused_from="previous")
        with self.assertRaisesRegex(EvaluationError, "输入已变化"):
            production.analyze_recorded(key, 2, 7, "修改后正文")
        del store.state["stages"][key]["reused_from"]
        with self.assertRaisesRegex(EvaluationError, "不自动重发"):
            production.analyze_recorded(key, 2, 7, "原正文")
        production.command.assert_not_called()

    def test_continued_import_reconciles_existing_body_without_writing_twice(self):
        store = RunStore(self.root, {"continued_from": {"directory": "previous"}})
        self.addCleanup(store.close)
        story = {"id": "story", "length_class": "short"}
        rows = [{"id": "one", "chapter": 1, "title": "原题", "text": "原正文"}]
        key = "project/story/1/fixed-prefix/raw"
        store.stage(key, {"rows": rows, "kind": "short"}, lambda: {"id": 42})
        store.stage(key + "/chapter/1", {"content": "原正文"}, lambda: {"id": 7})
        store.state["stages"][key + "/chapter/1"].update(status="uncertain", reused_from="previous")
        production = Production(None, None, store, 1, {})
        production.command = Mock(return_value=[{"id": 7, "project_id": 42, "chapter_number": 1,
                                                 "title": "原题", "content": "原正文"}])
        self.assertEqual(production.project(story, 1, rows, label="fixed-prefix", analyze=False), (42, {1: 7}))
        self.assertEqual(production.project(story, 1, rows, label="fixed-prefix", analyze=False), (42, {1: 7}))
        self.assertEqual([call.args[0] for call in production.command.call_args_list], ["list_chapters"])
        self.assertEqual(store.state["stages"][key + "/chapter/1"]["status"], "uncertain")

    def test_uncertain_project_creation_reuses_unique_unclaimed_empty_project(self):
        store = RunStore(self.root, {"continued_from": {"directory": "previous"}})
        self.addCleanup(store.close)
        story = {"id": "story", "length_class": "short"}
        rows = [{"id": "one", "chapter": 1, "title": "原题", "text": "原正文"}]
        key = "project/story/1/fixed-prefix/raw"
        store.stage("project/story/1/other/raw", {}, lambda: {"id": 20})
        with self.assertRaises(RuntimeError):
            store.stage(key, {"rows": rows, "kind": "short"}, lambda: (_ for _ in ()).throw(RuntimeError("response lost")))
        store.state["stages"][key]["reused_from"] = "previous"
        candidates = [{"id": value, "title": "小说评测-" + fingerprint(rows)[:12], "project_type": "novel_short",
                       "my_role": "owner", "root_project_id": None} for value in (20, 42)]
        production = Production(None, None, store, 1, {})
        production.command = Mock(side_effect=lambda name, value:
            {"items": candidates, "total": 2} if name == "list_projects" else [] if name == "list_chapters" else
            {"id": 7} if name == "import_chapter" else self.fail(name))
        with patch("novel_eval.production.checked", side_effect=AssertionError("existing project created twice")):
            self.assertEqual(production.project(story, 1, rows, label="fixed-prefix", analyze=False), (42, {1: 7}))
            self.assertEqual(production.project(story, 1, rows, label="fixed-prefix", analyze=False), (42, {1: 7}))
        self.assertEqual([call.args[0] for call in production.command.call_args_list].count("list_projects"), 1)
        self.assertEqual([call.args[0] for call in production.command.call_args_list].count("import_chapter"), 1)
        self.assertEqual(store.state["stages"][key]["status"], "uncertain")

    def test_cold_successor_creates_a_missing_project_once_after_complete_readback(self):
        store = RunStore(self.root, {"continued_from": {"directory": "previous"}})
        self.addCleanup(store.close)
        story = {"id": "story", "length_class": "short"}
        rows = [{"id": "one", "chapter": 1, "title": "原题", "text": "原正文"}]
        key = "project/story/1/fixed-prefix/raw"
        with self.assertRaises(RuntimeError):
            store.stage(key, {"rows": rows, "kind": "short"}, lambda: (_ for _ in ()).throw(RuntimeError("not committed")))
        store.state["stages"][key]["reused_from"] = "previous"
        production = Production(None, None, store, 1, {})
        production.command = Mock(side_effect=lambda name, value:
            {"items": [], "total": 0} if name == "list_projects" else {"id": 7} if name == "import_chapter" else self.fail(name))
        with patch("novel_eval.production.checked", return_value=({"data": {"id": 42}}, None)) as create:
            self.assertEqual(production.project(story, 1, rows, label="fixed-prefix", analyze=False), (42, {1: 7}))
            production.project(story, 1, rows, label="fixed-prefix", analyze=False)
        self.assertEqual(create.call_count, 1)

    def test_uncertain_project_creation_rejects_ambiguous_or_changed_candidates(self):
        story = {"id": "story", "length_class": "short"}
        rows = [{"id": "one", "chapter": 1, "title": "原题", "text": "原正文"}]
        candidate = {"id": 42, "title": "小说评测-" + fingerprint(rows)[:12], "project_type": "novel_short",
                     "my_role": "owner", "root_project_id": None}
        for duplicate in (False, True):
            with self.subTest(duplicate=duplicate):
                store = RunStore(self.root / str(duplicate), {"continued_from": {"directory": "previous"}})
                self.addCleanup(store.close)
                key = "project/story/1/fixed-prefix/raw"
                with self.assertRaises(RuntimeError):
                    store.stage(key, {"rows": rows, "kind": "short"}, lambda: (_ for _ in ()).throw(RuntimeError("unknown")))
                store.state["stages"][key]["reused_from"] = "previous"
                candidates = [candidate, {**candidate, "id": 43}] if duplicate else [candidate]
                production = Production(None, None, store, 1, {})
                production.command = Mock(side_effect=lambda name, value:
                    {"items": candidates, "total": len(candidates)} if name == "list_projects" else [] if duplicate else [{"id": 9}])
                with patch("novel_eval.production.checked", side_effect=AssertionError("ambiguous recovery wrote a project")):
                    with self.assertRaisesRegex(EvaluationError, "项目"):
                        production.project(story, 1, rows, label="fixed-prefix", analyze=False)

    def test_project_import_recovery_uses_original_snapshot_and_never_resumes_candidate_facts(self):
        store = RunStore(self.root, {"continued_from": {"directory": "previous"}})
        self.addCleanup(store.close)
        story = {"id": "story", "length_class": "short"}
        rows = [{"id": str(n), "chapter": n, "title": f"第{n}章", "text": f"正文{n}"} for n in (1, 2)]
        chapter = {"id": 7, "chapter_number": 1, "title": "第1章", "content": "正文1",
                   "analysis_data": {"summary": "已分析", "_meta": {"project_id": 9, "chapter_id": 7}}}
        scope = {"interval_chapters": 5, "consolidated_chapters": [], "pending_chapters": [1], "legacy_chapters": []}
        prefix = {"package": {"snapshot": "original"}, "chapters": Production.chapter_state([chapter]),
                  "feedback": scope, "source_project_id": 9}
        inputs = {"rows": rows[:1], "kind": "short"}
        selected = "prefix/story/1/" + fingerprint(inputs) + "/9"
        store.stage("project/story/2/source/analyzed", {}, lambda: {"id": 9})
        store.stage(selected, inputs, lambda: prefix)
        key = "project/story/2/fixed-prefix/analyzed"
        def uncertain_import():
            store.stage(selected, inputs, lambda: None)
            raise RuntimeError("summary response lost after atomic import")
        with self.assertRaises(RuntimeError):
            store.stage(key, {"rows": rows, "kind": "short"}, uncertain_import)
        store.state["stages"][key]["reused_from"] = "previous"
        newer = {"rows": rows, "kind": "short"}
        store.stage("prefix/story/2/" + fingerprint(newer) + "/10", newer, lambda: {"package": "newer"})
        candidate = {"id": 42, "title": "original title", "project_type": "novel_short", "my_role": "owner", "root_project_id": None}
        copied = copy.deepcopy(chapter)
        copied.update(id=101)
        copied["analysis_data"]["_meta"].update(project_id=42, chapter_id=101)
        calls = []
        def command(name, value):
            calls.append(name)
            if name == "get_project":
                self.assertEqual(value, {"project_id": 9})
                return {"title": "original title"}
            if name == "list_projects":
                return {"items": [candidate], "total": 1}
            if name == "list_chapters":
                return [copied]
            if name == "get_project_fact_feedback":
                return {**scope, "can_resume": False, "workflow_status": None, "error": None}
            if name == "rag_ingest_all":
                return {"added_count": 1}
            self.fail("unexpected write: " + name)
        production = Production(None, None, store, 1, {})
        production.command = command
        result = production.continued_stage(key, {"rows": rows, "kind": "short"},
            lambda: self.fail("fresh import repeated"), lambda: production.reconcile_project(key, story, 2, rows, analyze=True))
        self.assertEqual(result["id"], 42)
        self.assertEqual(result["prefix_source_project_id"], 9)
        self.assertEqual(set(result["prefix_chapters"]), {"1"})
        self.assertEqual(calls.count("rag_ingest_all"), 1)
        self.assertNotIn("run_project_fact_feedback", calls)

    def test_project_recovery_refuses_incomplete_pagination_without_writing(self):
        store = RunStore(self.root, {"continued_from": {"directory": "previous"}})
        self.addCleanup(store.close)
        story = {"id": "story", "length_class": "short"}
        rows = [{"id": "one", "chapter": 1, "title": "原题", "text": "原正文"}]
        key = "project/story/1/fixed-prefix/raw"
        with self.assertRaises(RuntimeError):
            store.stage(key, {"rows": rows, "kind": "short"}, lambda: (_ for _ in ()).throw(RuntimeError("unknown")))
        store.state["stages"][key]["reused_from"] = "previous"
        production = Production(None, None, store, 1, {})
        production.command = Mock(return_value={"items": [], "total": 1})
        with patch("novel_eval.production.checked", side_effect=AssertionError("incomplete read wrote project")):
            with self.assertRaisesRegex(EvaluationError, "分页不完整"):
                production.project(story, 1, rows, label="fixed-prefix", analyze=False)

    def test_project_recovery_refuses_duplicate_pages_before_recreating_a_missing_project(self):
        store = RunStore(self.root, {"continued_from": {"directory": "previous"}})
        self.addCleanup(store.close)
        key = "project/story/1/fixed-prefix/raw"
        with self.assertRaises(RuntimeError):
            store.stage(key, {"rows": [], "kind": "short"}, lambda: (_ for _ in ()).throw(RuntimeError("unknown")))
        store.state["stages"][key]["reused_from"] = "previous"
        production = Production(None, None, store, 1, {})
        production.command = Mock(return_value={"items": [{"id": 9}], "total": 2})
        with patch("novel_eval.production.checked", side_effect=AssertionError("duplicate page caused a write")):
            with self.assertRaisesRegex(EvaluationError, "分页重复"):
                production.project({"id": "story", "length_class": "short"}, 1, [], label="fixed-prefix", analyze=False)

    def test_import_reconciliation_rejects_missing_duplicate_or_changed_records(self):
        store = RunStore(self.root, {"continued_from": {"directory": "previous"}})
        self.addCleanup(store.close)
        production = Production(None, None, store, 1, {})
        record = {"id": 7, "project_id": 42, "chapter_number": 1, "title": "原题", "content": "原正文"}
        for records in ([], [record, record], [{**record, "content": "已修改"}], [{**record, "title": "已改题"}]):
            production.command = Mock(return_value=records)
            with self.assertRaisesRegex(EvaluationError, "导入"):
                production.reconcile_import(42, 1, "原题", "原正文")
            self.assertEqual(production.command.call_args.args[0], "list_chapters")

    def test_completed_chapter_does_not_hide_a_failed_independent_fact_workflow(self):
        store = RunStore(self.root, {})
        self.addCleanup(store.close)
        driver = Mock()
        production = Production(None, driver, store, 1, {"backend": "fastembed", "model": "bge", "dimension": 384})
        production.command = Mock(return_value={"project_id": 2, "can_resume": True, "workflow_status": "failed", "error": "归纳未写回"})
        with self.assertRaisesRegex(EvaluationError, "独立项目事实归纳未完成"):
            production.prepare(2, {"id": "one", "cutoff": 1, "query": "续写"})
        driver.call.assert_not_called()
        production.prepare(2, {"id": "one", "cutoff": 1, "query": "续写"}, raw_only=True)
        self.assertEqual(production.command.call_count, 1)
        self.assertEqual(driver.call.call_count, 1)

    def test_continuation_resumes_independent_fact_workflow_once(self):
        store = RunStore(self.root, {"continued_from": {"directory": "previous"}})
        self.addCleanup(store.close)
        production = Production(None, None, store, 1, {})
        failed = {"project_id": 2, "can_resume": True, "workflow_status": "failed", "error": "未完成",
                  "workflow_run_id": 19, "workflow_kind": "project_fact_consolidation"}
        completed = {**failed, "can_resume": False, "workflow_status": "completed", "error": None, "interval_chapters": 5,
                     "consolidated_chapters": [1, 2], "pending_chapters": [], "legacy_chapters": []}
        production.command = Mock(side_effect=[failed, completed, failed])
        first = production.fact_feedback(2)
        self.assertEqual(production.fact_feedback(2), first)
        self.assertEqual([call.args[0] for call in production.command.call_args_list],
                         ["get_project_fact_feedback", "run_project_fact_feedback", "get_project_fact_feedback"])
        self.assertEqual(production.command.call_args_list[1].args[1], {"project_id": 2, "mode": "consolidate", "workflow_run_id": 19})

    def test_failed_fact_resume_does_not_redispatch_or_unlock_context(self):
        store = RunStore(self.root, {"continued_from": {"directory": "previous"}})
        self.addCleanup(store.close)
        production = Production(None, Mock(), store, 1, {})
        failed = {"project_id": 2, "can_resume": True, "workflow_status": "failed", "error": "未完成",
                  "workflow_run_id": 19, "workflow_kind": "project_fact_consolidation"}
        production.command = Mock(return_value=failed)
        for _ in range(2):
            with self.assertRaisesRegex(EvaluationError, "未完成|不自动重发"):
                production.fact_feedback(2)
        self.assertEqual(production.command.call_count, 3)
        production.driver.call.assert_not_called()

    def test_revision_reads_the_scoped_chapter_and_preserves_its_edit_revision(self):
        store = RunStore(self.root, {})
        self.addCleanup(store.close)
        updates = []
        calls = []
        class ScopedCli:
            def run(self, parts, stdin=None):
                result = {}
                if parts[0] == "call":
                    calls.append(parts[1])
                    value = json.loads(stdin)["input"]
                    if parts[1] == "get_chapter":
                        if value != {"project_id": 42, "chapter_id": 7}:
                            raise ValueError("chapter must be scoped to its project")
                        result = {"id": 7, "edit_revision": "saved-revision", "title": "原始标题"}
                    elif parts[1] == "update_chapter_content":
                        updates.append(value)
                        result = {"id": 7}
                    elif parts[1] == "generate_chapter_analysis":
                        result = {"warnings": [], "chapter": {"analysis_sync_can_resume": False}}
                    else:
                        raise AssertionError("unexpected command: " + parts[1])
                return {"exit_code": 0, "stdout_documents": [{"ok": True, "data": result}]}
        production = Production(ScopedCli(), None, store, 1, {})
        production.project = lambda *args, **kwargs: (42, {1: 7})
        case = {"id": "revision", "cutoff": 1, "mutation": {"source_id": "s"}}
        original = [{"id": "s", "chapter": 1, "text": "旧限载八人"}]
        revised = [{"id": "s", "chapter": 1, "text": "新限载五人"}]
        self.assertEqual(production.revise({}, case, original, revised), 42)
        self.assertEqual(production.revise({}, case, original, revised), 42)
        self.assertEqual(updates, [{"chapter_id": 7, "expected_revision": "saved-revision", "title": "原始标题", "content": "新限载五人"}])
        self.assertEqual(calls, ["get_chapter", "update_chapter_content", "generate_chapter_analysis"])

    def test_concurrent_run_unknown_dispatch_and_tampered_evidence_fail(self):
        store = RunStore(self.root, {"version": "v1"})
        self.addCleanup(store.close)
        with self.assertRaisesRegex(EvaluationError, "已有运行进程"):
            RunStore(self.root, {"version": "v1"}, resume=True)
        with self.assertRaises(RuntimeError):
            store.stage("ambiguous", {}, lambda: (_ for _ in ()).throw(RuntimeError("connection lost")))
        with self.assertRaisesRegex(EvaluationError, "uncertain"):
            store.stage("ambiguous", {}, lambda: self.fail("cannot blindly retry"))
        store.stage("complete", {}, lambda: {"answer": 1})
        artifact = self.root / store.state["stages"]["complete"]["artifact"]
        save_json(artifact, {"answer": 2})
        with self.assertRaisesRegex(EvaluationError, "证据被修改"):
            store.stage("complete", {}, lambda: {})

    def test_global_call_budget_is_persisted_across_resume(self):
        import time
        store = RunStore(self.root, {})
        self.assertTrue(store.admit_call(1, time.monotonic() + 60))
        self.assertFalse(store.admit_call(1, time.monotonic() + 60))
        store.close()
        resumed = RunStore(self.root, {}, resume=True)
        self.addCleanup(resumed.close)
        self.assertFalse(resumed.admit_call(1, time.monotonic() + 60))

    def test_concurrent_admission_does_not_lose_receipts_or_exceed_cap(self):
        import concurrent.futures
        import time
        store = RunStore(self.root, {})
        self.addCleanup(store.close)
        with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
            accepted = list(pool.map(lambda _: store.admit_call(12, time.monotonic() + 60), range(40)))
        self.assertEqual(sum(accepted), 12)
        self.assertEqual(read_json(self.root / "run.json")["dispatched_calls"], 12)

    def test_reused_failure_keeps_original_upstream_cause(self):
        store = RunStore(self.root, {})
        self.addCleanup(store.close)
        def failing_read():
            raise EvaluationError("source unavailable")
        for key in ("first-case", "second-case"):
            with self.assertRaises(EvaluationError):
                store.stage(key, {}, lambda: store.stage("read-source", {}, failing_read))
            self.assertEqual(store.first_failure(key)["stage"], "read-source")

    def test_revision_analysis_failure_is_not_a_persistence_failure(self):
        store = RunStore(self.root, {})
        self.addCleanup(store.close)
        for stage, category in (("revision/story:33/analyze", "analysis_or_material_sync"),
                                ("revision/story:34/analyze/resume", "analysis_or_material_sync"),
                                ("revision/story:35/save", "persistence"),
                                ("project/story/2/fixed-prefix/analyzed/chapter/2", "persistence")):
            with self.subTest(stage=stage):
                key = "result/" + stage
                with self.assertRaises(EvaluationError):
                    store.stage(key, {}, lambda: store.stage(stage, {},
                        lambda: (_ for _ in ()).throw(EvaluationError("stage failed"))))
                self.assertEqual(failure_category(store.first_failure(key)), category)

    def test_caught_optional_failure_does_not_replace_the_actual_failure_cause(self):
        store = RunStore(self.root, {})
        self.addCleanup(store.close)
        def judge():
            try:
                store.stage("project/optional/analysis/1", {}, lambda: (_ for _ in ()).throw(EvaluationError("optional analysis failed")))
            except EvaluationError:
                pass
            raise EvaluationError("candidate labels are missing")
        with self.assertRaises(EvaluationError):
            store.stage("result/case", {}, lambda: store.stage("qrels/case", {}, judge))
        self.assertEqual(store.first_failure("result/case")["stage"], "qrels/case")
        self.assertEqual(failure_category(store.first_failure("result/case")), "evaluation_judge")

    def test_provider_errors_are_redacted_before_receipts_are_saved(self):
        store = RunStore(self.root, {})
        self.addCleanup(store.close)
        store.register_secrets("private-provider-credential")
        with self.assertRaises(EvaluationError):
            store.stage("call", {}, lambda: (_ for _ in ()).throw(EvaluationError("403: private-provider-credential")))
        state = (self.root / "run.json").read_text()
        self.assertNotIn("private-provider-credential", state)
        self.assertIn("[redacted]", state)

    def test_authoring_repairs_are_bounded_and_verified_chapters_import_without_calls(self):
        identity = {"action": "materialize", "dataset_sha256": "seed", "models_sha256": "models", "driver_sha256": "binary"}
        old = RunStore(self.root / "old", identity)
        dataset = {"sha256": "seed", "manifest": {"target": {"short_chapter_chars": [8, 15]}}}
        story = {"id": "one", "title": "故事", "genre": "都市", "premise": "开门", "length_class": "short",
                 "chapters": [{"number": 1, "title": "门口", "paragraphs": ["锚点"]}]}
        keys = []
        def call(key, request):
            keys.append(key)
            if key.endswith("length-completion"):
                self.assertEqual(len(request["messages"]), 2)
                self.assertEqual(request["response_format"]["json_schema"]["schema"]["required"], ["paragraphs"])
                self.assertIn("existing_chapter", json.loads(request["messages"][-1]["content"]))
            value = {"paragraphs": ["有意义的补充"]} if key.endswith("length-completion") else {"sections": [["前", "雨"], ["后", "风"]]}
            return {"response": {"message": {"content": json.dumps(value, ensure_ascii=False)}}}
        result = materialize(dataset, [story], old, call)
        self.assertEqual(len(keys), 2)
        self.assertEqual(result[0]["chars"], 12)
        old.close()
        imported = import_validated(self.root / "old", identity)
        new = RunStore(self.root / "new", identity)
        self.addCleanup(new.close)
        recovered = materialize(dataset, [story], new, lambda *_: self.fail("must not resubmit paid generation"), imported=imported)
        self.assertEqual(recovered[0]["paragraphs"], result[0]["paragraphs"])

    def test_authoring_count_failure_repairs_once_with_observed_and_expected_counts(self):
        dataset = {"sha256": "seed", "manifest": {"target": {"short_chapter_chars": [8, 15]}}}
        story = {"id": "one", "title": "故事", "genre": "都市", "premise": "开门", "length_class": "short",
                 "chapters": [{"number": 1, "title": "门口", "paragraphs": ["锚点"]}]}
        for fixed in (True, False):
            with self.subTest(fixed=fixed):
                store = RunStore(self.root / str(fixed), {"driver_sha256": "binary"})
                self.addCleanup(store.close)
                calls = []
                def call(key, request):
                    calls.append(key)
                    if key.endswith("repair-1"):
                        error = json.loads(request["messages"][-1]["content"])["validation_error"]
                        self.assertIn("应为 2 节，实际为 1 节", error)
                    sections = [["门前", "细雨"], ["有人", "敲门"]] if fixed and key.endswith("repair-1") else [["只有一节"]]
                    return {"response": {"message": {"content": json.dumps({"sections": sections}, ensure_ascii=False)}}}
                if fixed:
                    result = materialize(dataset, [story], store, call)
                    self.assertEqual(result[0]["paragraphs"], ["门前", "细雨", "锚点", "有人", "敲门"])
                else:
                    with self.assertRaisesRegex(EvaluationError, "应为 2 节，实际为 1 节"):
                        materialize(dataset, [story], store, call)
                self.assertEqual(calls, ["expand/one/1/generate", "expand/one/1/repair-1"])

    def test_authoring_length_completion_has_one_bounded_follow_up(self):
        dataset = {"sha256": "seed", "manifest": {"target": {"short_chapter_chars": [12, 20]}}}
        story = {"id": "one", "title": "故事", "genre": "都市", "premise": "开门", "length_class": "short",
                 "chapters": [{"number": 1, "title": "门口", "paragraphs": ["锚点"]}]}
        store = RunStore(self.root / "length-follow-up", {"driver_sha256": "binary"})
        self.addCleanup(store.close)
        calls = []
        def call(key, request):
            calls.append(key)
            if key.endswith("length-completion"):
                value = {"paragraphs": ["短"]}
            elif key.endswith("length-completion-2"):
                value = {"paragraphs": ["第二次补充足够长"]}
            else:
                value = {"sections": [["前", "雨"], ["后", "风"]]}
            return {"response": {"message": {"content": json.dumps(value, ensure_ascii=False)}}}
        result = materialize(dataset, [story], store, call)
        self.assertEqual(calls, ["expand/one/1/generate", "expand/one/1/length-completion", "expand/one/1/length-completion-2"])
        self.assertGreaterEqual(result[0]["chars"], 12)

    def test_authoring_schema_tracks_anchor_count_and_excludes_labels_and_future_scenes(self):
        story = {"title": "故事", "genre": "都市", "premise": "开门", "case_table": {"gold": "不可泄漏"},
                 "chapters": [{"number": 1, "title": "门口", "paragraphs": ["第一锚点", "第二锚点"]},
                              {"number": 2, "title": "下一章", "paragraphs": ["未来事实"]}]}
        request = expansion_request(story, story["chapters"][0], [2000, 2500], "上文结尾")
        schema = request["response_format"]["json_schema"]["schema"]
        self.assertEqual(schema["required"], ["sections"])
        self.assertEqual(schema["properties"]["sections"]["minItems"], 3)
        self.assertEqual(schema["properties"]["sections"]["maxItems"], 3)
        supplied = json.loads(request["messages"][-1]["content"])
        self.assertEqual(supplied["anchors"], ["第一锚点", "第二锚点"])
        system = request["messages"][0]["content"]
        self.assertNotIn("未来事实", system)
        self.assertNotIn("不可泄漏", system)
        for sections in ([["一段"], ["二段"], ["三段"]], [["一", ""], ["二", "三"], ["四", "五"]]):
            with self.assertRaises(EvaluationError):
                assemble_sections(story["chapters"][0], {"sections": sections})

    def test_repartition_reuses_verified_prose_without_changing_the_old_run(self):
        identity = {"action": "materialize", "dataset_sha256": "old", "models_sha256": "models", "driver_sha256": "binary"}
        story = {"id": "one", "title": "故事", "genre": "都市", "premise": "开门", "length_class": "short", "split": "test",
                 "chapters": [{"number": 1, "title": "门口", "paragraphs": ["锚点"]}]}
        dataset = {"sha256": "old", "stories": {"one": story},
                   "manifest": {"target": {"short_chapter_chars": [8, 15]}}}
        old = RunStore(self.root / "old", identity)
        old.stage("dataset-snapshot", {}, lambda: dataset)
        result = materialize(dataset, [story], old, lambda *_: {
            "response": {"message": {"content": json.dumps({"sections": [["门前", "细雨"], ["有人", "敲门"]]}, ensure_ascii=False)}}})
        old.close()
        original = (self.root / "old/run.json").read_bytes()
        current = copy.deepcopy(dataset)
        current["sha256"] = "new"
        current["stories"]["one"]["split"] = "dev"
        current_identity = {**identity, "dataset_sha256": "new"}
        imported = import_validated(self.root / "old", current_identity, current)
        self.assertIn("expand/one/1/validated", imported)
        new = RunStore(self.root / "new", current_identity)
        self.addCleanup(new.close)
        recovered = materialize(current, list(current["stories"].values()), new,
            lambda *_: self.fail("repartition must not regenerate verified prose"), imported=imported)
        self.assertEqual(recovered[0]["paragraphs"], result[0]["paragraphs"])
        self.assertEqual((self.root / "old/run.json").read_bytes(), original)
        current["stories"]["one"]["chapters"][0]["paragraphs"][0] = "改变了原始事实"
        self.assertEqual(import_validated(self.root / "old", current_identity, current), {})

    def test_historical_report_uses_its_frozen_split_without_loading_current_dataset(self):
        frozen = copy.deepcopy(load_dataset(DATASET))
        frozen["manifest"]["version"] = "novel-eval-v1"
        for story in frozen["stories"].values():
            story["split"] = "dev" if story["id"].startswith("urban_") else "test"
        for case in frozen["cases"].values():
            case["split"] = frozen["stories"][case["story_id"]]["split"]
        identity = {"mode": "mock", "profile": "smoke", "dataset_sha256": "historical",
                    "corpus_stage": "authored_scenes"}
        store = RunStore(self.root, identity)
        store.stage("dataset-snapshot", {}, lambda: frozen)
        rows = matrix([frozen["cases"]["urban_short:13"]], 1)
        store.stage("experiment-matrix", {}, lambda: rows)
        with self.assertRaises(RuntimeError):
            store.stage("result/" + rows[0]["key"], {}, lambda: (_ for _ in ()).throw(RuntimeError("unfinished historical request")))
        for row in rows[1:]:
            store.stage("result/" + row["key"], {}, lambda: {"metrics": {"hard_pass": False}})
        store.close()
        original = (self.root / "run.json").read_bytes()
        result = subprocess.run([sys.executable, str(ENTRYPOINT), "report", "--report-dir", str(self.root),
            "--dataset", str(self.root / "missing-historical-dataset")], cwd=SCRATCH.parent,
            capture_output=True, text=True, timeout=10)
        self.assertEqual(result.returncode, 1, result.stderr)
        value = read_json(self.root / "report.json")
        self.assertEqual(value["dataset"]["version"], "novel-eval-v1")
        self.assertEqual(value["dataset"]["splits"]["dev"]["cases"], 80)
        self.assertEqual(value["dataset"]["splits"]["test"]["cases"], 320)
        self.assertEqual(value["identity"], identity)
        self.assertEqual(value["summary"]["statuses"], {"completed": len(rows) - 1, "failed": 1})
        self.assertEqual(read_json(self.root / "run.json")["stages"]["result/" + rows[0]["key"]]["status"], "uncertain")
        self.assertEqual((self.root / "run.json").read_bytes(), original)
        self.assertIn("开发集：2个故事、80题", (self.root / "report.md").read_text())


if __name__ == "__main__":
    unittest.main()
