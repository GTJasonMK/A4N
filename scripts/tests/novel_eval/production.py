"""Thin adapters around the current CLI and explicit Rust ignored-test driver."""

from __future__ import annotations

import subprocess
import os
import signal
import uuid
from pathlib import Path
from urllib.parse import urlsplit

from run_cli_contract_e2e import checked

from .dataset import EvaluationError, canonical, fingerprint, read_json, require
from .evidence import save_json


DRIVER_TEST = "chapter_generation::application::novel_evaluation::novel_evaluation_driver"


def require_isolated_database(value):
    require(isinstance(value, str), "缺少隔离数据库地址")
    parsed = urlsplit(value)
    require(parsed.scheme in ("postgres", "postgresql") and parsed.hostname
            and parsed.path.removeprefix("/").startswith("novel_eval"), "隔离数据库名必须以 novel_eval 开头")


class RustDriver:
    def __init__(self, executable: Path, directory: Path, environment: dict[str, str], timeout=60):
        self.executable = executable.resolve()
        self.directory = directory
        self.environment = environment
        self.timeout = timeout
        require(self.executable.is_file(), "缺少当前源码编译的 orchestrator 测试二进制")

    def call(self, operation: str, payload):
        token = fingerprint({"op": operation, "payload": payload}) + "-" + uuid.uuid4().hex[:12]
        source = self.directory / (token + ".input.json")
        destination = self.directory / (token + ".output.json")
        save_json(source, {"operation": operation, "payload": payload})
        # Inputs may contain local credentials. Never write them or the subprocess command to a public report.
        require(not destination.exists(), "驱动输出已存在；必须通过阶段回执恢复")
        environment = {**self.environment, "A4N_NOVEL_EVAL_INPUT": str(source), "A4N_NOVEL_EVAL_OUTPUT": str(destination)}
        try:
            process = subprocess.Popen(
                [str(self.executable), DRIVER_TEST, "--exact", "--ignored", "--nocapture", "--test-threads=1"],
                env=environment, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                start_new_session=True,
            )
            try:
                stdout, stderr = process.communicate(timeout=self.timeout)
            except subprocess.TimeoutExpired as error:
                os.killpg(process.pid, signal.SIGKILL)
                process.communicate()
                raise EvaluationError(f"Rust 评测驱动超时：{operation}，timeout={self.timeout}秒") from error
            result = subprocess.CompletedProcess(process.args, process.returncode, stdout, stderr)
            require(result.returncode == 0 and destination.exists(), f"Rust 评测驱动失败：{operation}，exit={result.returncode}")
            envelope = read_json(destination)
            require(envelope.get("ok") is True, f"Rust 评测操作失败：{operation}：{envelope.get('error', '没有结果')}")
            return envelope["data"]
        finally:
            source.unlink(missing_ok=True)


class Production:
    def __init__(self, cli, driver: RustDriver, store, user_id: int, embedding: dict):
        self.cli, self.driver, self.store, self.user_id, self.embedding = cli, driver, store, user_id, embedding

    def command(self, name: str, value):
        checked(self.cli, ["capabilities", "describe", name], name + " contract")
        arguments = {"projectId": value["project_id"]} if name == "get_project_fact_feedback" else {"input": value}
        return checked(self.cli, ["call", name, "--args", "-"], name,
                       canonical(arguments))[0]["data"]

    def project(self, story: dict, cutoff: int, rows: list[dict], *, label: str, analyze=True):
        snapshot = fingerprint(rows)
        key = f"project/{story['id']}/{cutoff}/{label}/{'analyzed' if analyze else 'raw'}"

        def create():
            return checked(self.cli, ["project", "create", "--title", "小说评测-" + snapshot[:12],
                                     "--project-type", "novel_short" if story["length_class"] == "short" else "novel_long"], "create evaluation project")[0]["data"]

        project = self.store.stage(key, {"rows": rows, "kind": story["length_class"]}, create)
        project_id = project["id"]
        chapter_ids = {}
        for number in range(1, cutoff + 1):
            chapter_rows = [row for row in rows if row["chapter"] == number]
            body = "\n\n".join(row["text"] for row in chapter_rows)
            require(bool(body), "前置章节为空")
            record = self.store.stage(key + f"/chapter/{number}", {"content": body}, lambda n=number, content=body, title=chapter_rows[0]["title"]:
                self.command("import_chapter", {"project_id": project_id, "chapter_number": n, "title": title, "content": content}))
            chapter_ids[number] = record["id"]
            if analyze:
                self.analyze_recorded(key + f"/analysis/{number}", project_id, record["id"], body)
        return project_id, chapter_ids

    def analyze_recorded(self, key, project_id, chapter_id, content):
        inputs = {"chapter_id": chapter_id, "content": content}
        previous = self.store.state["stages"].get(key, {})
        if previous.get("reused_from") and previous.get("status") != "completed":
            return self.store.stage(key + "/resume", inputs, lambda: self.resume_analysis(project_id, chapter_id, content))
        return self.store.stage(key, inputs, lambda: self.analyze(chapter_id))

    def resume_analysis(self, project_id, chapter_id, content):
        chapter = self.command("get_chapter", {"project_id": project_id, "chapter_id": chapter_id})
        require(chapter["content"] == content, "恢复章节正文已变化，不能重放旧分析")
        if chapter["analysis_sync_can_resume"]:
            chapter = self.command("resume_chapter_analysis_sync", {"chapter_id": chapter_id})
        require(chapter.get("analysis_sync_status") == "completed" and not chapter["analysis_sync_can_resume"]
                and not chapter.get("analysis_sync_error") and chapter["content"] == content,
                "历史章节同步尚未完成，保留断点，不重新分析正文")
        return {"chapter": chapter, "warnings": [], "resumed": True}

    def analyze(self, chapter_id):
        # Callers bind their receipt to the content revision; a chapter ID alone becomes stale after edits.
        result = self.command("generate_chapter_analysis", {"chapter_id": chapter_id})
        require(not result["warnings"] and not result["chapter"]["analysis_sync_can_resume"],
                "章节分析/资料同步未完成：" + canonical({"warnings": result["warnings"], "error": result["chapter"].get("analysis_sync_error")}))
        return result

    def prepare(self, project_id: int, case: dict, *, raw_only=False):
        if not raw_only:
            feedback = self.command("get_project_fact_feedback", {"project_id": project_id})
            require(not feedback["can_resume"] and not feedback.get("error")
                    and feedback.get("workflow_status") not in ("running", "failed", "pending", "cancelled"),
                    "独立项目事实归纳未完成：" + canonical({key: feedback.get(key)
                        for key in ("project_id", "workflow_status", "workflow_run_id", "can_resume", "error")}))
        identity = {"backend": "Api" if self.embedding["backend"] == "api" else "FastEmbed",
                    "model": self.embedding["model"], "dimension": self.embedding["dimension"]}
        return self.driver.call("prepare", {"project_id": project_id, "user_id": self.user_id,
            "chapter_number": case["cutoff"] + 1, "writing_notes": case["query"],
            "min_word_count": 1200, "max_word_count": 1800, "embedding_identity": identity, "raw_only": raw_only})

    def retrieve(self, prepared: dict, method: str):
        inputs = {"model": self.embedding, "texts": [row["text"] for row in prepared["search"]["queries"]]}
        embedded = self.store.stage("embeddings/" + fingerprint(inputs), inputs,
            lambda: self.driver.call("embedding", {"config": self.embedding, "texts": inputs["texts"]}))
        return self.driver.call("search", {"prepared": prepared["search"], "vectors": embedded["vectors"], "method": method})

    def revise(self, story, case, original_rows, revised_rows):
        project_id, chapter_ids = self.project(story, case["cutoff"], original_rows, label="revision-" + case["id"])
        number = next(row["chapter"] for row in original_rows if row["id"] == case["mutation"]["source_id"])
        chapter_id = chapter_ids[number]
        content = "\n\n".join(row["text"] for row in revised_rows if row["chapter"] == number)

        def update():
            current = self.command("get_chapter", {"project_id": project_id, "chapter_id": chapter_id})
            return self.command("update_chapter_content", {"chapter_id": chapter_id, "expected_revision": current["edit_revision"],
                "title": current["title"], "content": content})

        key = "revision/" + case["id"]
        self.store.stage(key + "/save", {"content": content}, update)
        self.analyze_recorded(key + "/analyze", project_id, chapter_id, content)
        return project_id


def raw_context(rows: list[dict], byte_limit: int, *, complete=False, recent=True) -> tuple[str, list[str]]:
    selected, used = [], 0
    for row in reversed(rows) if recent and not complete else rows:
        line = f"[{row['id']}] {row['text']}"
        size = len(line.encode()) + 1
        if used + size > byte_limit:
            if complete:
                raise EvaluationError("完整前文超出共同上下文预算")
            break
        selected.append((line, row["id"]))
        used += size
    if recent and not complete:
        selected.reverse()
    return "\n".join(line for line, _ in selected), [source_id for _, source_id in selected]


def map_evidence(ranked: list[dict], rows: list[dict]) -> list[list[str]]:
    # Chunk/source relevance is assigned from original text, never from the model's self-reported citation.
    result = []
    for chunk in ranked:
        chapter = chunk.get("metadata", {}).get("chapter_number")
        text = chunk["content"]
        result.append([row["id"] for row in rows if row["chapter"] == chapter
                       and (row["text"] in text or text.strip() in row["text"])])
    return result


def labeled_passages(ranked, rows):
    ids = map_evidence(ranked, rows)
    return [{"id": ",".join(source_ids) if source_ids else chunk["id"], "text": chunk["content"]}
            for chunk, source_ids in zip(ranked, ids, strict=True)]


def chat_request(system: str, user: str, *, output_tokens: int, temperature=0.0, json_output=True) -> dict:
    request = {"messages": [{"role": "system", "content": system}, {"role": "user", "content": user}],
            "temperature": temperature, "max_tokens": output_tokens, "tools": None,
            "tool_choice": None, "stop_sequences": None}
    if json_output:
        request["response_format"] = {"type": "json_object"}
    return request
