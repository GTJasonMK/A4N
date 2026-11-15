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
                raise EvaluationError(f"阶段 {key} 为 {previous['status']}；请核对已有任务/Provider 记录，不自动重发")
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
            with self.guard:
                record.update(status="failed" if isinstance(error, EvaluationError) else "uncertain",
                              error_type=type(error).__name__, error=self.redact(error), finished_at=time.time())
                save_json(self.directory / "run.json", self.state)
            raise
        finally:
            self.local.stack = stack

    def first_failure(self, key: str):
        visited, failures = set(), []
        def walk(stage):
            if stage in visited:
                return
            visited.add(stage)
            record = self.state["stages"].get(stage, {})
            if record.get("status") in ("failed", "uncertain"):
                failures.append((record.get("finished_at", float("inf")), stage, record.get("error_type")))
            for dependency in record.get("dependencies", []):
                walk(dependency)
        walk(key)
        if not failures:
            return None
        _, stage, error_type = min(failures)
        return {"stage": stage, "error_type": error_type}


def failure_category(first):
    stage = first.get("stage", "") if first else ""
    if "analysis" in stage:
        return "analysis_or_material_sync"
    if stage.startswith(("alignment/", "writing-judge/", "pair/")):
        return "evaluation_judge"
    if stage.startswith(("search/", "embeddings/")):
        return "retrieval"
    if stage.startswith(("assemble/", "plan/", "prepare/")):
        return "context_assembly"
    if stage.startswith("generation/"):
        return "model_generation"
    if stage.startswith(("project/", "revision/")):
        return "persistence"
    return "unclassified"
