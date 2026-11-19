#!/usr/bin/env python3
"""Validate, budget, run and replay the evidence-bound A4N novel benchmark."""

from __future__ import annotations

import argparse
import fcntl
import hashlib
import json
import os
import shutil
import subprocess
import sys
from contextlib import ExitStack
from pathlib import Path

from model_evidence import digest_file, input_snapshot
from run_cli_contract_e2e import Cli, checked, configure_mock_models
from run_browser_full_project_e2e import configure_onnxruntime

from novel_eval.dataset import EvaluationError, canonical, dataset_summary, load_dataset, read_json, require, select_cases
from novel_eval.evidence import RunStore, failure_category, reuse_completed_stages, save_json, validate_continuation_source
from novel_eval.production import Production, RustDriver, require_isolated_database
from novel_eval.report import dispatch_metadata, markdown, report
from novel_eval.runner import METHODS, Experiment, estimate, inapplicable_reason, matrix, relayed_models
from novel_eval.materialize import attach_corpus, import_validated, materialize
from novel_eval.environment import IsolatedEnvironment, copy_evaluation_environment, evaluation_build_paths
from novel_eval.rollout import run_rollouts
from novel_eval.audit import audit_dataset


ROOT = Path(__file__).resolve().parents[2]
DEFAULT_DATASET = ROOT / "scripts/tests/fixtures/novel_eval/v2"


def build_driver(directory):
    target, lock_path = evaluation_build_paths()
    environment = {**os.environ, "CARGO_TARGET_DIR": str(target), "CARGO_INCREMENTAL": "0", "CARGO_BUILD_JOBS": "2"}
    configure_onnxruntime(environment)
    environment.setdefault("ORT_PREFER_DYNAMIC_LINK", "1")
    with lock_path.open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        result = subprocess.run([str(ROOT / "scripts/cargo.sh"), "test", "--locked", "-p", "a4n-orchestrator", "--features", "novel-evaluation", "--lib", "--no-run", "--message-format=json"],
                                cwd=ROOT, env=environment, capture_output=True, text=True, timeout=1800)
    (directory / "build.log").write_text(result.stderr, encoding="utf-8")
    require(result.returncode == 0, "评测驱动构建失败，详见 build.log")
    artifacts = [json.loads(line) for line in result.stdout.splitlines() if line.startswith("{")]
    binaries = [row["executable"] for row in artifacts if row.get("reason") == "compiler-artifact"
                and row.get("target", {}).get("name") == "a4n_orchestrator" and row.get("executable")]
    require(len(binaries) == 1, "无法确定当前评测驱动二进制")
    source = Path(binaries[0])
    destination = directory / "bin" / ("novel-eval-driver-" + digest_file(source)[:16])
    destination.parent.mkdir(exist_ok=True)
    if not destination.exists():
        shutil.copy2(source, destination)
    require(digest_file(source) == digest_file(destination), "评测驱动副本哈希不一致")
    return destination


def build_backend(directory):
    target, lock_path = evaluation_build_paths()
    environment = {**os.environ, "CARGO_TARGET_DIR": str(target), "CARGO_INCREMENTAL": "0", "CARGO_BUILD_JOBS": "2"}
    configure_onnxruntime(environment)
    environment.setdefault("ORT_PREFER_DYNAMIC_LINK", "1")
    with lock_path.open("a") as lock, (directory / "backend-build.log").open("w") as log:
        fcntl.flock(lock, fcntl.LOCK_EX)
        result = subprocess.run([str(ROOT / "scripts/cargo.sh"), "build", "--locked", "-p", "a4n-server", "-p", "a4n-cli",
            "-p", "a4n-migration", "-p", "a4n-novel-planning-worker", "--features", "a4n-server/embedded-capabilities"],
            cwd=ROOT, env=environment, stdout=log, stderr=subprocess.STDOUT, timeout=1800)
    require(result.returncode == 0, "隔离业务二进制构建失败，详见 backend-build.log")


def runtime_fixture(models):
    writer, embedding = models["writer"], models["embedding"]
    return {"schema_version": 2,
        "llm": {key: writer[key] for key in ("id", "name", "provider", "base_url", "model", "max_concurrent", "timeout_secs", "max_context_tokens", "max_output_tokens", "extra_body_json", "agent_protocol")}
            | {"api_key_encrypted": writer["api_key"], "pricing": writer["pricing"], "is_default": True},
        "embedding": {key: embedding[key] for key in ("id", "name", "backend", "base_url", "model", "dimension", "batch_size", "local_model_path")}
            | {"api_key_encrypted": embedding["api_key"], "pricing": embedding["pricing"], "is_default": True}}


def parse_args():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("validate", "plan", "materialize", "audit", "run", "report"))
    parser.add_argument("--dataset", type=Path, default=DEFAULT_DATASET)
    parser.add_argument("--profile", choices=("smoke", "dev", "full"), default="smoke")
    parser.add_argument("--mode", choices=("mock", "live"), default="mock")
    parser.add_argument("--report-dir", type=Path)
    parser.add_argument("--config", type=Path, help="Private JSON with CLI/server/user and writer/judge/embedding provider configs")
    parser.add_argument("--corpus-dir", type=Path, help="Use complete, hash-bound expanded prose; never silently substitute scene text")
    parser.add_argument("--reuse-authoring-run", type=Path, help="Import verified chapters from an earlier authoring run without resubmitting paid calls")
    parser.add_argument("--start-isolated", action="store_true", help="Start and clean up a fresh local PostgreSQL/Qdrant/Server stack")
    parser.add_argument("--postgres-image", default=os.environ.get("A4N_TEST_POSTGRES_IMAGE", "postgres:16"))
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--context-bytes", type=int, default=48000, help="Common conservative UTF-8 context budget, not billed token count")
    parser.add_argument("--max-calls", type=int)
    parser.add_argument("--max-output-tokens", type=int, default=8192)
    parser.add_argument("--timeout-seconds", type=float, default=1800)
    parser.add_argument("--call-timeout-seconds", type=float, help="Explicit total deadline for each model call, including continuous streaming")
    parser.add_argument("--resume", action="store_true")
    parser.add_argument("--continue-from", type=Path, help="Continue in a new directory from a stopped isolated run; preserve paid outputs and original failures")
    parser.add_argument("--allow-self-judge", action="store_true", help="Explicitly permit the writer model as judge; results are labeled self-evaluation")
    parser.add_argument("--case", action="append", help="Explicit pilot subset; never reported as a full-profile result")
    parser.add_argument("--method", action="append", choices=METHODS, help="Select methods for plan/run; defaults to all applicable methods")
    parser.add_argument("--driver-binary", type=Path, help="For fixture validation only; live runs rebuild and bind current source")
    args = parser.parse_args()
    require(args.repeats > 0 and args.context_bytes > 0 and args.max_output_tokens > 0
            and 0 < args.timeout_seconds < float("inf"), "运行规模和预算必须为有限正数")
    require(args.method is None or args.action in ("plan", "run"), "--method 仅用于 plan/run")
    require(args.call_timeout_seconds is None or 0 < args.call_timeout_seconds < float("inf"), "单次调用时限须为有限正数")
    if args.continue_from:
        require(args.action == "run" and args.mode == "live" and args.start_isolated and not args.resume,
                "--continue-from 只用于独立目录中的真实隔离评测")
        require(args.continue_from.resolve().is_relative_to(ROOT / "data") and not args.continue_from.is_symlink(),
                "来源运行须在当前工作树 data 内")
    if args.action in ("run", "report", "materialize", "audit"):
        require(args.report_dir is not None, "run/report 必须提供 --report-dir")
        resolved = args.report_dir.resolve()
        require(resolved.is_relative_to(ROOT / "data") and not args.report_dir.is_symlink(), "运行数据必须位于当前工作树 data/ 内")
    return args


def recover_rows(store):
    receipt = store.state["stages"].get("experiment-matrix")
    require(receipt and receipt["status"] == "completed", "缺少冻结的实验矩阵")
    plan = read_json(store.directory / receipt["artifact"])
    from novel_eval.dataset import fingerprint
    require(fingerprint(plan) == receipt["sha256"], "实验矩阵被改动")
    for row in plan:
        stage = store.state["stages"].get("result/" + row["key"])
        if stage and stage["status"] == "completed":
            value = read_json(store.directory / stage["artifact"])
            require(fingerprint(value) == stage["sha256"], "结果证据被改动")
            row.update(value, status="completed")
        elif stage and (reason := inapplicable_reason(store, row)):
            row.update(status="not_applicable", reason=reason)
        elif stage:
            status = stage["status"]
            if stage.get("error_type") == "JudgeUnavailable":
                status = "pending_evaluation"
            elif status == "uncertain":
                status = "failed"
            row.update(status=status, error_type=stage.get("error_type"), error=stage.get("error", stage["status"]))
            row["first_failure"] = store.first_failure("result/" + row["key"])
            row["failure_category"] = failure_category(row["first_failure"])
        key = "context/" + row["case_id"] + "/" + row["method"] if row["type"] == "retrieval" else "generation/" + row["key"]
        row["generation_completed"] = store.state["stages"].get(key, {}).get("status") == "completed"
    return plan


def terminal_artifact(store, key):
    receipt = store.state["stages"].get(key)
    if not receipt or receipt["status"] != "completed":
        return None
    value = read_json(store.directory / receipt["artifact"])
    from novel_eval.dataset import fingerprint
    require(fingerprint(value) == receipt["sha256"], f"终态证据被修改：{key}")
    return value


def write_report(directory, value):
    value.update(dispatch_metadata(value["identity"], value["dispatched_calls"]))
    save_json(directory / "report.json", value)
    (directory / "report.md").write_text(markdown(value), encoding="utf-8")


def main():
    store = None
    owned_stack = ExitStack()
    try:
        args = parse_args()
        if args.action == "report":
            state = read_json(args.report_dir / "run.json")
            store = RunStore(args.report_dir, state["identity"], resume=True)
            value = report(recover_rows(store), state["identity"], corpus_stage=state["identity"]["corpus_stage"],
                dispatched_calls=state["dispatched_calls"])
            snapshot = terminal_artifact(store, "dataset-snapshot")
            if snapshot is not None:
                value["dataset"] = dataset_summary(snapshot)
            usage = args.report_dir / "provider-usage.json"
            if usage.exists():
                value["provider_calls"] = read_json(usage)
            for key, name in (("blind-pairs", "blind_pairs"), ("rollout-results", "rollouts")):
                artifact = terminal_artifact(store, key)
                if artifact is not None:
                    value[name] = artifact
                    if key == "rollout-results" and any(row["status"] != "completed" for row in artifact["steps"]):
                        value["execution_complete"] = False
            identity = state["identity"]
            if identity["mode"] == "live":
                writing = any(row["type"] == "writing" for row in value["cases"])
                if writing and terminal_artifact(store, "blind-pairs") is None:
                    value["errors"].append("正文配对盲评未完成")
                    value["execution_complete"] = False
                if identity["profile"] == "full" and not identity.get("case_subset") and "rollouts" not in value:
                    value["errors"].append("连续五章实验未完成")
                    value["execution_complete"] = False
            write_report(args.report_dir, value)
            print(canonical({"execution_complete": value["execution_complete"], "report": str(args.report_dir / "report.md")}))
            return 0 if value["execution_complete"] else 1
        dataset = load_dataset(args.dataset)
        cases = select_cases(dataset, args.profile)
        if args.case:
            require(set(args.case) <= set(dataset["cases"]), "--case 含未知任务")
            require(set(args.case) <= {row["id"] for row in cases}, "不能用 --case 绕过开发/测试集隔离")
            cases = [row for row in cases if row["id"] in args.case]
        require(bool(cases), "没有匹配的任务")
        planned = matrix(cases, args.repeats, args.method)
        require(bool(planned), "所选方法不适用于当前任务")
        if args.corpus_dir:
            dataset = attach_corpus(dataset, args.corpus_dir, {row["story_id"] for row in cases})
        if args.action in ("validate", "plan"):
            result = {"valid": True, "stories": len(dataset["stories"]), "cases": len(dataset["cases"]),
                      "sha256": dataset["sha256"], "corpus_stage": dataset["manifest"]["corpus_stage"],
                      "dataset": dataset_summary(dataset), "profile": args.profile}
            if args.action == "plan":
                result["experiment"] = estimate(dataset, cases, args.repeats, args.method)
            print(json.dumps(result, ensure_ascii=False, indent=2))
            return 0
        config = read_json(args.config) if args.config else {}
        if args.mode == "live" or args.action in ("materialize", "audit"):
            require(args.config is not None and args.max_calls is not None and args.max_calls > 0,
                    "真实实验必须提供已有配置及明确 --max-calls")
            if args.action == "run" and not args.start_isolated:
                require(config.get("isolated") is True, "只能运行于小说评测隔离库")
                require_isolated_database(config.get("database_url"))
            require(config["models"]["embedding"]["backend"] in ("api", "fastembed"), "不能用哈希嵌入报告真实召回")
            require(args.allow_self_judge or config["models"]["writer"]["model"] != config["models"]["judge"]["model"],
                    "同模型评审须明确指定 --allow-self-judge")
            require(args.driver_binary is None, "真实实验必须由当前源码构建驱动")
        directory = args.report_dir.resolve()
        directory.mkdir(parents=True, exist_ok=True, mode=0o700)
        invocation = owned_stack.enter_context((directory / ".invocation.lock").open("a"))
        try:
            fcntl.flock(invocation, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError as error:
            raise EvaluationError("此运行目录已有执行进程，构建和环境保持不变") from error
        require(args.resume or not (directory / "run.json").exists(), "运行目录已有记录；继续须使用 --resume")
        if args.continue_from:
            require(args.continue_from.resolve() != directory, "不能覆盖来源运行")
            source_lock = owned_stack.enter_context((args.continue_from / ".invocation.lock").open("a"))
            try:
                fcntl.flock(source_lock, fcntl.LOCK_SH | fcntl.LOCK_NB)
            except BlockingIOError as error:
                raise EvaluationError("来源评测仍在运行") from error
        if args.continue_from:
            original = validate_continuation_source(args.continue_from, input_snapshot())
            drivers = [path for path in (args.continue_from / "bin").iterdir()
                       if path.is_file() and digest_file(path) == original["identity"]["driver_sha256"]]
            require(len(drivers) == 1, "来源驱动二进制指纹不匹配")
            source_binaries = {path.name: digest_file(path) for path in (args.continue_from / "stack/bin").iterdir() if path.is_file()}
            require(source_binaries == original["identity"]["backend_binaries"], "来源业务二进制指纹不匹配")
            (directory / "bin").mkdir(exist_ok=True)
            binary = Path(shutil.copy2(drivers[0], directory / "bin" / drivers[0].name))
            (directory / "build.log").write_text("Reused verified frozen driver; business source and build environment unchanged.\n")
        else:
            binary = args.driver_binary or build_driver(directory)
        managed_environment = {}
        if args.start_isolated:
            require(args.action == "run" and args.mode == "live", "--start-isolated 只用于真实业务实验")
            if args.continue_from:
                copy_evaluation_environment(args.continue_from.resolve() / "stack", directory / "stack", args.postgres_image)
                (directory / "backend-build.log").write_text("Reused verified frozen backend binaries.\n")
            else:
                build_backend(directory)
            managed = owned_stack.enter_context(IsolatedEnvironment(directory / "stack", args.postgres_image, resume=args.resume or bool(args.continue_from)))
            config = managed.config(config["models"])
            managed_environment = managed.env
        source = input_snapshot()
        identity = {"dataset_sha256": dataset["sha256"], "dataset_snapshot": dataset["snapshot"], "source_sha256": source["sha256"],
                    "dataset": dataset_summary(dataset),
                    "driver_sha256": digest_file(binary), "models_sha256": hashlib.sha256(canonical(config.get("models")).encode()).hexdigest(),
                    "models": {role: {"model": value["model"], "provider": value["identity"]["provider_id"],
                        "adapter": value["identity"]["adapter"], "pricing": value["pricing"]}
                        for role, value in config.get("models", {}).items()},
                    "mode": args.mode, "profile": args.profile, "case_subset": args.case, "repeats": args.repeats,
                    "methods": sorted(args.method) if args.method is not None else None,
                    "action": args.action,
                    "experiment_seed": 20261114,
                    "context_bytes": args.context_bytes, "max_calls": args.max_calls, "max_output_tokens": args.max_output_tokens,
                    "timeout_seconds": args.timeout_seconds, "corpus_stage": dataset["manifest"]["corpus_stage"]}
        if args.call_timeout_seconds is not None:
            identity["call_timeout_seconds"] = args.call_timeout_seconds
        if args.allow_self_judge:
            identity["judge_relationship"] = "same_model" if config["models"]["writer"]["model"] == config["models"]["judge"]["model"] else "different_models"
        if args.action == "run" and args.mode == "live":
            identity["analysis_prefix_reuse"] = "project-family-v1"
        if args.start_isolated:
            identity["backend_binaries"] = {path.name: digest_file(path) for path in (directory / "stack/bin").iterdir() if path.is_file()}
        if args.continue_from:
            original = read_json(args.continue_from / "run.json")
            identity["continued_from"] = {"directory": str(args.continue_from.resolve()), "run_sha256": digest_file(args.continue_from / "run.json"),
                                          "inherited_dispatched_calls": original["dispatched_calls"]}
        store = RunStore(directory, identity, resume=args.resume)
        store.register_secrets(*(model.get("api_key") for model in config.get("models", {}).values()))
        store.stage("source-snapshot", {"sha256": source["sha256"]}, lambda: source)
        store.stage("dataset-snapshot", dataset["snapshot"], lambda: dataset)
        if args.action == "run":
            store.stage("experiment-matrix", identity, lambda: planned)
        if args.continue_from:
            reuse_completed_stages(store, args.continue_from.resolve(), source)
        environment = {**os.environ, **managed_environment}
        configure_onnxruntime(environment)
        environment.update({"A4N_TEST_DATABASE_URL": config.get("database_url", ""),
            "A4N_NOVEL_EVAL_DATA_DIR": str(directory / "runtime"),
            "A4N_NOVEL_EVAL_QDRANT_URL": config.get("qdrant_url", ""),
            "A4N_NOVEL_EVAL_QDRANT_COLLECTION": config.get("qdrant_collection", "novel_eval_fixture"),
            "A4N_NOVEL_EVAL_EMBEDDING_CACHE": config.get("embedding_cache", str(ROOT / "data/cache/embedding-models"))})
        store.register_secrets(config.get("database_url"), environment.get(config.get("password_env", "A4N_EVAL_PASSWORD")))
        driver = RustDriver(binary, directory / "driver", environment, timeout=max(60, min(args.timeout_seconds, 600)))
        if args.action == "materialize":
            require(args.mode == "live", "扩写使用真实模型，必须显式选择 --mode live")
            stack, models, proxies = relayed_models(config["models"], store, max_calls=args.max_calls,
                max_output_tokens=args.max_output_tokens, timeout_seconds=args.timeout_seconds, call_timeout_seconds=args.call_timeout_seconds)
            with stack:
                helper = Experiment(dataset, cases, store, driver, mode="live", repeats=1,
                    context_bytes=args.context_bytes, models=models)
                selected = {row["story_id"] for row in cases}
                imported = import_validated(args.reuse_authoring_run, identity, dataset) if args.reuse_authoring_run else None
                rows = materialize(dataset, [story for key, story in dataset["stories"].items() if key in selected], store,
                    lambda key, request: helper.chat(key, {**request, "max_tokens": args.max_output_tokens}), imported=imported)
                save_json(directory / "materialization.json", {"chapters": len(rows), "independently_reviewed": False,
                    "calls": {role: proxy.calls for role, proxy in proxies.items()}})
                print(canonical({"chapters": len(rows), "corpus": str(directory / "corpus"), "independently_reviewed": False}))
            return 0
        if args.action == "audit":
            require(args.mode == "live", "独立审题必须显式选择 --mode live")
            stack, models, proxies = relayed_models(config["models"], store, max_calls=args.max_calls,
                max_output_tokens=args.max_output_tokens, timeout_seconds=args.timeout_seconds, call_timeout_seconds=args.call_timeout_seconds)
            with stack:
                helper = Experiment(dataset, cases, store, driver, mode="live", repeats=1, context_bytes=args.context_bytes, models=models)
                value = audit_dataset(helper)
                save_json(directory / "dataset-audit.json", value)
            print(canonical({"independent_review_complete": value["independent_review_complete"], "gold_disagreements": value["gold_disagreements"]}))
            return 0 if value["independent_review_complete"] else 1
        def progress(rows):
            write_report(directory, report(rows, identity, corpus_stage=identity["corpus_stage"], dispatched_calls=store.state["dispatched_calls"]))
            finished = [row for row in rows if row["status"] != "not_run"]
            if finished:
                latest = finished[-1]
                print(canonical({"case": latest["case_id"], "method": latest["method"], "status": latest["status"],
                    "finished": len(finished), "planned": len(rows), "calls": store.state["dispatched_calls"]}), flush=True)
        if args.mode == "mock":
            experiment = Experiment(dataset, cases, store, driver, mode="mock", repeats=args.repeats, context_bytes=args.context_bytes,
                methods=args.method)
            rows = experiment.run(progress)
            value = report(rows, identity, corpus_stage=identity["corpus_stage"], dispatched_calls=store.state["dispatched_calls"])
        else:
            stack, models, proxies = relayed_models(config["models"], store, max_calls=args.max_calls,
                max_output_tokens=args.max_output_tokens, timeout_seconds=args.timeout_seconds, call_timeout_seconds=args.call_timeout_seconds)
            with stack:
                cli = Cli(config["a4n"], config["server"], directory / "cli.json", directory / "context.json", args.timeout_seconds, environment)
                checked(cli, ["health"], "health")
                checked(cli, ["capabilities", "check"], "compatibility")
                password = environment.get(config.get("password_env", "A4N_EVAL_PASSWORD"), "")
                require(bool(password), "缺少隔离账号的登录密码环境变量")
                checked(cli, ["auth", "login", "--username", config["username"], "--password-stdin"], "login", password + "\n")
                fixture = directory / "runtime-models.json"
                save_json(fixture, runtime_fixture(models))
                configure_mock_models(cli, fixture)
                production = Production(cli, driver, store, config["user_id"], models["embedding"])
                experiment = Experiment(dataset, cases, store, driver, mode="live", repeats=args.repeats,
                    context_bytes=args.context_bytes, production=production, models=models, methods=args.method)
                rows = experiment.run(progress)
                value = report(rows, identity, corpus_stage=identity["corpus_stage"], dispatched_calls=store.state["dispatched_calls"])
                try:
                    value["blind_pairs"] = store.stage("blind-pairs", {"matrix": identity}, experiment.judge_pairs)
                except (EvaluationError, ValueError, KeyError) as error:
                    value["errors"].append(store.redact(error))
                    value["execution_complete"] = False
                value["provider_calls"] = {role: proxy.calls for role, proxy in proxies.items()}
                value["dispatched_calls"] = store.state["dispatched_calls"]
                if args.profile == "full" and not args.case:
                    value["rollouts"] = store.stage("rollout-results", {"matrix": identity}, lambda: run_rollouts(experiment))
                    if any(row["status"] != "completed" for row in value["rollouts"]["steps"]):
                        value["execution_complete"] = False
                value["dispatched_calls"] = store.state["dispatched_calls"]
        value["finished_source_sha256"] = input_snapshot()["sha256"]
        value["matches_current_source"] = value["finished_source_sha256"] == identity["source_sha256"]
        write_report(directory, value)
        print(canonical({"execution_complete": value["execution_complete"], "live_provider_tested": value["live_provider_tested"],
                         "report": str(directory / "report.md")}))
        return 0 if value["execution_complete"] else 1
    except (EvaluationError, OSError, ValueError, KeyError, RuntimeError, subprocess.SubprocessError) as error:
        if store:
            save_json(store.directory / "failure.json", {"error": store.redact(error), "error_type": type(error).__name__,
                "dispatched_calls": store.state["dispatched_calls"], "success": False})
        message = store.redact(error) if store else str(error)
        print(f"小说评测未完成：{message}", file=sys.stderr)
        return 1
    finally:
        if store:
            store.close()
        owned_stack.close()


if __name__ == "__main__":
    raise SystemExit(main())
