"""Private atomic receipts, single-run locking, and at-most-once stage dispatch."""

from __future__ import annotations

import fcntl
import json
import os
import threading
import tempfile
import time
from pathlib import Path

from .dataset import EvaluationError, canonical, fingerprint, read_json, require


def save_json(path: Path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    descriptor, name = tempfile.mkstemp(prefix=path.name + ".", suffix=".tmp", dir=path.parent)
    temporary = Path(name)
    try:
        with os.fdopen(descriptor, "w", encoding="utf-8") as output:
            output.write(canonical(value) + "\n")
            output.flush()
            os.fsync(output.fileno())
        os.replace(temporary, path)
    finally:
        temporary.unlink(missing_ok=True)


class RunStore:
    def __init__(self, directory: Path, identity: dict, *, resume=False):
        self.directory = directory.resolve()
        require(not directory.is_symlink(), "运行目录不能是符号链接")
        self.directory.mkdir(parents=True, exist_ok=True, mode=0o700)
        self.lock = (self.directory / ".run.lock").open("a")
        try:
            fcntl.flock(self.lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError as error:
            self.lock.close()
            raise EvaluationError("此评测目录已有运行进程") from error
        self.identity = identity
        self.guard = threading.RLock()
        self.local = threading.local()
        self.secrets = set()
        state_path = self.directory / "run.json"
        if state_path.exists():
            require(resume, "运行目录已有记录；继续运行须使用 --resume")
            self.state = read_json(state_path)
            require(self.state["identity"] == identity, "数据、源码、模型或实验配置改变，旧运行不能续跑")
        else:
            require(not resume, "没有可以恢复的运行")
            self.state = {"schema_version": 1, "identity": identity, "dispatched_calls": 0,
                          "created_at": time.time(), "stages": {}}
            save_json(state_path, self.state)

    def close(self):
        self.lock.close()

    def register_secrets(self, *values):
        self.secrets.update(value for value in values if isinstance(value, str) and value)

    def redact(self, value):
        message = str(value)
        for secret in sorted(self.secrets, key=len, reverse=True):
            message = message.replace(secret, "[redacted]")
        return message

    def admit_call(self, limit: int, deadline: float) -> bool:
        with self.guard:
            if self.state["dispatched_calls"] >= limit or time.monotonic() >= deadline:
                return False
            self.state["dispatched_calls"] += 1
            save_json(self.directory / "run.json", self.state)
            return True

    def stage(self, key: str, inputs, action):
        stage_id = fingerprint({"key": key, "inputs": inputs})
        with self.guard:
            stack = getattr(self.local, "stack", [])
            if stack:
                dependencies = self.state["stages"][stack[-1]].setdefault("dependencies", [])
                if key not in dependencies:
                    dependencies.append(key)
            previous = self.state["stages"].get(key)
            if previous:
                require(previous["fingerprint"] == stage_id, f"阶段输入已变化：{key}")
                if previous["status"] == "completed":
                    path = self.directory / previous["artifact"]
                    value = read_json(path)
                    require(fingerprint(value) == previous["sha256"], f"阶段证据被修改：{key}")
                    return value
                error = EvaluationError(f"阶段 {key} 为 {previous['status']}；请核对已有任务/Provider 记录，不自动重发")
                error.novel_eval_failure_stage = previous.get("failure_origin", key)
                raise error
            record = {"fingerprint": stage_id, "status": "in_flight", "started_at": time.time()}
            self.state["stages"][key] = record
            save_json(self.directory / "run.json", self.state)
        self.local.stack = [*stack, key]
        try:
            result = action()
            name = "artifacts/" + stage_id + ".json"
            save_json(self.directory / name, result)
            with self.guard:
                record.update(status="completed", artifact=name, sha256=fingerprint(result), finished_at=time.time())
                save_json(self.directory / "run.json", self.state)
            return result
        except BaseException as error:
            origin = getattr(error, "novel_eval_failure_stage", key)
            error.novel_eval_failure_stage = origin
            with self.guard:
                record.update(status="failed" if isinstance(error, EvaluationError) else "uncertain",
                              error_type=type(error).__name__, error=self.redact(error), failure_origin=origin, finished_at=time.time())
                save_json(self.directory / "run.json", self.state)
            raise
        finally:
            self.local.stack = stack

    def first_failure(self, key: str):
        record = self.state["stages"].get(key, {})
        if record.get("status") not in ("failed", "uncertain"):
            return None
        origin = record.get("failure_origin", key)
        return {"stage": origin, "error_type": self.state["stages"].get(origin, record).get("error_type")}


def validate_continuation_source(source, source_snapshot):
    original = read_json(source / "run.json")
    snapshot = original["stages"]["source-snapshot"]
    frozen = read_json(source / snapshot["artifact"])
    require(fingerprint(frozen) == snapshot["sha256"], "原始源码快照被修改")
    allowed = {"scripts/tests/novel_eval/runner.py", "scripts/tests/novel_eval/evidence.py",
               "scripts/tests/novel_eval/report.py", "scripts/tests/novel_eval/environment.py",
               "scripts/tests/novel_eval/production.py",
               "scripts/tests/novel_eval/rollout.py",
               "scripts/tests/run_novel_eval.py", "scripts/tests/test_novel_eval.py", "scripts/tests/budgeted_llm_proxy.py",
               "scripts/tests/test_budgeted_llm_proxy_tls.py", "scripts/tests/test_live_model_eval.py"}
    changed = {name for name in frozen["files"].keys() | source_snapshot["files"].keys()
               if frozen["files"].get(name) != source_snapshot["files"].get(name)}
    # CLI experiments never load the web UI; its concurrent edits do not change frozen backend calls.
    backend_changes = {name for name in changed if not name.startswith("frontend/")}
    require(backend_changes <= allowed and frozen["build_environment"] == source_snapshot["build_environment"],
            "业务源码、提示词或构建环境改变，不能复用旧评测")
    return original


def reuse_completed_stages(store, source, source_snapshot):
    """Reuse immutable outputs only when the tested business inputs have not changed."""
    original = validate_continuation_source(source, source_snapshot)
    for field in ("dataset_sha256", "context_bytes", "repeats", "profile", "max_output_tokens"):
        require(original["identity"].get(field) == store.identity.get(field), f"恢复评测输入不同：{field}")
    for role in ("writer", "embedding"):
        require(original["identity"]["models"][role] == store.identity["models"][role], f"恢复评测模型不同：{role}")
    same_methods = original["identity"].get("methods") == store.identity.get("methods")
    same_judge = original["identity"]["models"]["judge"] == store.identity["models"]["judge"]
    dataset_receipt = original["stages"].get("dataset-snapshot")
    invalid_writing_contexts = set()
    if dataset_receipt is not None:
        dataset = read_json(source / dataset_receipt["artifact"])
        require(fingerprint(dataset) == dataset_receipt["sha256"], "原始数据快照被修改")
        for case in dataset["cases"].values():
            receipt = original["stages"].get("context/" + case["id"] + "/M")
            if case["type"] != "writing" or not receipt or receipt["status"] != "completed":
                continue
            value = read_json(source / receipt["artifact"])
            require(fingerprint(value) == receipt["sha256"], "原始写作上下文被修改")
            if not value.get("request", {}).get("production_preview"):
                invalid_writing_contexts.add(case["id"])
    imported = []
    for key, receipt in original["stages"].items():
        if key in {"source-snapshot", "dataset-snapshot", "experiment-matrix", "blind-pairs", "rollout-results"}:
            continue
        if not same_methods and key.startswith(("qrels/", "alignment/", "result/")):
            continue
        if not same_judge and key.startswith(("qrels/", "alignment/", "result/", "answer-review/", "writing-judge/", "pair/")):
            continue
        parts = key.split("/")
        if receipt["status"] == "completed" and len(parts) > 2 and parts[1] in invalid_writing_contexts and parts[2] == "M" \
                and parts[0] in {"context", "generation", "result", "writing-judge"}:
            continue
        if receipt["status"] != "completed":
            # Only evaluation and read-only stages can be reattempted in a successor run.
            rollout_mutation = key.startswith("rollout/") and any(part in ("generate", "save", "analyze") for part in key.split("/")[4:])
            if key.startswith(("generation/", "project/", "revision/", "fact-feedback/")) or rollout_mutation:
                store.state["stages"][key] = {**receipt, "reused_from": str(source)}
            continue
        value = read_json(source / receipt["artifact"])
        require(fingerprint(value) == receipt["sha256"], f"原始阶段证据被修改：{key}")
        save_json(store.directory / receipt["artifact"], value)
        store.state["stages"][key] = {**receipt, "reused_from": str(source)}
        imported.append(key)
    store.state["dispatched_calls"] = original["dispatched_calls"]
    save_json(store.directory / "continuation.json", {"source": str(source), "original_identity": original["identity"],
        "source_run_sha256": fingerprint(original), "imported_stages": imported,
        "previous_incomplete_stages": {key: receipt for key, receipt in original["stages"].items() if receipt["status"] != "completed"}})
    usage = source / "provider-usage.json"
    if usage.exists():
        previous_usage = read_json(usage)
        save_json(store.directory / "inherited-provider-usage.json", previous_usage)
        save_json(store.directory / "provider-usage.json", previous_usage if same_judge else {"writer": previous_usage.get("writer", []), "judge": []})
    save_json(store.directory / "run.json", store.state)


def failure_category(first):
    stage = first.get("stage", "") if first else ""
    if "analysis" in stage or "analyze" in stage.split("/") or stage.startswith("fact-feedback/"):
        return "analysis_or_material_sync"
    if stage.startswith(("qrels/", "alignment/", "answer-review/", "writing-judge/", "pair/")):
        return "evaluation_judge"
    if stage.startswith(("search/", "embeddings/")):
        return "retrieval"
    if stage.startswith(("assemble/", "plan/", "prepare/")):
        return "context_assembly"
    if stage.startswith("generation/"):
        return "model_generation"
    if stage.startswith(("project/", "revision/", "prefix/")):
        return "persistence"
    return "unclassified"
