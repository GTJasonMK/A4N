"""Thin adapters around the current CLI and explicit Rust ignored-test driver."""

from __future__ import annotations

import subprocess
import os
import signal
import uuid
import copy
from pathlib import Path
from urllib.parse import urlsplit

from run_cli_contract_e2e import checked

from .dataset import EvaluationError, canonical, fingerprint, read_json, require
from .evidence import save_json


DRIVER_TEST = "chapter_generation::application::novel_evaluation::novel_evaluation_driver"
FULL_CONTEXT_BUDGET_ERROR = "完整前文超出共同上下文预算"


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
        if name == "list_projects":
            arguments = value
        elif name in ("get_project_fact_feedback", "list_chapters", "get_project"):
            arguments = {"projectId": value["project_id"]}
        elif name == "rag_ingest_all":
            arguments = {"projectId": value["project_id"], "input": {"rebuild": True}}
        else:
            arguments = {"input": value}
        return checked(self.cli, ["call", name, "--args", "-"], name,
                       canonical(arguments))[0]["data"]

    def continued_stage(self, key, inputs, action, recover):
        original = key
        previous = self.store.state["stages"].get(key)
        # Each explicit successor may recover once; failed attempts in this run stay terminal.
        while previous and previous["status"] != "completed" and previous.get("reused_from"):
            require(previous["fingerprint"] == fingerprint({"key": key, "inputs": inputs}), f"阶段输入已变化：{key}")
            key += "/resume"
            previous = self.store.state["stages"].get(key)
        return self.store.stage(key, inputs, recover if key != original else action)

    def fact_feedback(self, project_id):
        feedback = self.command("get_project_fact_feedback", {"project_id": project_id})
        if self.store.identity.get("continued_from") and feedback["can_resume"] and feedback.get("workflow_status") in ("failed", "cancelled"):
            mode = {"project_fact_consolidation": "consolidate", "project_fact_rebuild": "rebuild"}.get(feedback.get("workflow_kind"))
            require(mode is not None and feedback.get("workflow_run_id"), "项目事实归纳缺少可验证的恢复身份")
            inputs = {"project_id": project_id, "mode": mode, "workflow_run_id": feedback["workflow_run_id"]}

            def resume():
                result = self.command("run_project_fact_feedback", inputs)
                require(result.get("workflow_status") == "completed" and not result["can_resume"] and not result.get("error"),
                        "独立项目事实归纳恢复未完成")
                return result

            feedback = self.continued_stage(f"fact-feedback/{project_id}/resume/{feedback['workflow_run_id']}", inputs, resume, resume)
        return self.settled_feedback(feedback)

    @staticmethod
    def settled_feedback(feedback):
        require(not feedback["can_resume"] and not feedback.get("error")
                and feedback.get("workflow_status") not in ("running", "failed", "pending", "cancelled"),
                "独立项目事实归纳未完成：" + canonical({key: feedback.get(key)
                    for key in ("project_id", "workflow_status", "workflow_run_id", "can_resume", "error")}))
        return {key: feedback[key] for key in ("interval_chapters", "consolidated_chapters", "pending_chapters", "legacy_chapters")}

    @staticmethod
    def chapter_state(chapters):
        # Project import remaps database identities, while all narrative and analysis content must survive.
        result = []
        for chapter in sorted(chapters, key=lambda row: row["chapter_number"]):
            analysis = copy.deepcopy(chapter["analysis_data"])
            require(isinstance(analysis, dict), "前文快照缺少章节分析")
            for key in ("project_id", "chapter_id"):
                analysis.get("_meta", {}).pop(key, None)
            require(not analysis.get("_meta", {}).get("fact_feedback_rebuild_required"), "前文快照分析需要重建")
            for key in ("planted", "resolved", "progressed"):
                for item in analysis.get("foreshadowing", {}).get(key, []):
                    item.pop("id", None)
            result.append({"chapter_number": chapter["chapter_number"], "title": chapter["title"],
                           "content": chapter["content"], "analysis_data": analysis})
        return result

    def prefix(self, story, cutoff, rows):
        for number in range(cutoff, 0, -1):
            inputs = {"rows": [row for row in rows if row["chapter"] <= number], "kind": story["length_class"]}
            base = f"prefix/{story['id']}/{number}/{fingerprint(inputs)}/"
            for key, receipt in self.store.state["stages"].items():
                if key.startswith(base) and receipt["status"] == "completed":
                    return self.store.stage(key, inputs, lambda: None)
        return None

    def save_prefix(self, story, number, rows, project_id):
        inputs = {"rows": [row for row in rows if row["chapter"] <= number], "kind": story["length_class"]}
        key = f"prefix/{story['id']}/{number}/{fingerprint(inputs)}/{project_id}"

        def export():
            chapters = self.command("list_chapters", {"project_id": project_id})
            expected = {n: "\n\n".join(row["text"] for row in inputs["rows"] if row["chapter"] == n)
                        for n in range(1, number + 1)}
            require({row["chapter_number"]: row["content"] for row in chapters} == expected
                    and len(chapters) == number, "前文快照含有未来章节或正文已变化")
            state = self.chapter_state(chapters)
            feedback = self.fact_feedback(project_id)
            package = self.command("export_project_family_data", {"root_project_id": project_id, "include_derived_projects": False})
            return {"package": package, "chapters": state, "feedback": feedback, "source_project_id": project_id}

        return self.store.stage(key, inputs, export)

    def project(self, story: dict, cutoff: int, rows: list[dict], *, label: str, analyze=True):
        snapshot = fingerprint(rows)
        key = f"project/{story['id']}/{cutoff}/{label}/{'analyzed' if analyze else 'raw'}"

        def create():
            prefix = self.prefix(story, cutoff, rows) if analyze else None
            if prefix:
                imported = self.command("import_project_family_upload", prefix["package"])
                require(len(imported) == 1, "前文快照必须只含一个小说项目")
                return self.adopt_prefix_project(imported[0], prefix)
            return self.create_empty_project(story, snapshot)

        project = self.continued_stage(key, {"rows": rows, "kind": story["length_class"]}, create,
            lambda: self.reconcile_project(key, story, cutoff, rows, analyze=analyze))
        project_id = project["id"]
        prefix_chapters = project.get("prefix_chapters", {})
        existing = self.command("list_chapters", {"project_id": project_id}) if analyze else []
        existing_cutoff = max((row["chapter_number"] for row in existing), default=0)
        mutated = self.store.state["stages"].get("revision/" + label.removeprefix("revision-") + "/save")
        chapter_ids = {}
        for number in range(1, cutoff + 1):
            chapter_rows = [row for row in rows if row["chapter"] == number]
            body = "\n\n".join(row["text"] for row in chapter_rows)
            require(bool(body), "前置章节为空")
            record = self.continued_stage(key + f"/chapter/{number}", {"content": body},
                lambda n=number, content=body, title=chapter_rows[0]["title"]:
                    prefix_chapters[str(n)] if str(n) in prefix_chapters else
                    self.command("import_chapter", {"project_id": project_id, "chapter_number": n, "title": title, "content": content}),
                lambda n=number, content=body, title=chapter_rows[0]["title"]:
                    self.reconcile_import(project_id, n, title, content))
            chapter_ids[number] = record["id"]
            if analyze:
                analysis_key = key + f"/analysis/{number}"
                if str(number) in prefix_chapters:
                    self.store.stage(analysis_key, {"chapter_id": record["id"], "content": body},
                        lambda: {"chapter": record, "warnings": [], "prefix_source_project_id": project["prefix_source_project_id"]})
                else:
                    self.analyze_recorded(analysis_key, project_id, record["id"], body)
                if number >= existing_cutoff and not mutated:
                    self.save_prefix(story, number, rows, project_id)
        return project_id, chapter_ids

    def create_empty_project(self, story, snapshot):
        return checked(self.cli, ["project", "create", "--title", "小说评测-" + snapshot[:12],
            "--project-type", "novel_short" if story["length_class"] == "short" else "novel_long"],
            "create evaluation project")[0]["data"]

    def adopt_prefix_project(self, project, prefix):
        chapters = self.command("list_chapters", {"project_id": project["id"]})
        feedback = self.command("get_project_fact_feedback", {"project_id": project["id"]})
        require(self.chapter_state(chapters) == prefix["chapters"] and self.settled_feedback(feedback) == prefix["feedback"],
                "导入前文的分析或事实状态不一致")
        self.command("rag_ingest_all", {"project_id": project["id"]})
        return {**project, "prefix_chapters": {str(row["chapter_number"]): row for row in chapters},
                "prefix_source_project_id": prefix["source_project_id"]}

    def reconcile_project(self, key, story, cutoff, rows, *, analyze):
        require(self.store.identity.get("continued_from"), "项目回读恢复仅用于显式冷副本续跑")
        original = self.store.state["stages"][key]
        require(original.get("finished_at"), "项目创建计划未保存完整，不重发写入")
        # Recover the actual selected snapshot, not a newer one exported by later tasks.
        dependencies = [name for name in original.get("dependencies", []) if name.startswith("prefix/")]
        require(len(dependencies) <= 1 and (analyze or not dependencies), "项目原始前文计划含糊")
        prefix = None
        if dependencies:
            selected = dependencies[0]
            number = int(selected.split("/")[2])
            inputs = {"rows": [row for row in rows if row["chapter"] <= number], "kind": story["length_class"]}
            require(0 < number <= cutoff and selected.startswith(f"prefix/{story['id']}/{number}/{fingerprint(inputs)}/")
                    and self.store.state["stages"].get(selected, {}).get("status") == "completed", "项目原始前文快照不可核验")
            prefix = self.store.stage(selected, inputs, lambda: None)
        title = self.command("get_project", {"project_id": prefix["source_project_id"]})["title"] if prefix else "小说评测-" + fingerprint(rows)[:12]
        kind = "novel_short" if story["length_class"] == "short" else "novel_long"
        known = set()
        for name, receipt in self.store.state["stages"].items():
            parts = name.split("/")
            if len(parts) < 5 or parts[0] != "project" or parts[4] not in ("raw", "analyzed") \
                    or any(part != "resume" for part in parts[5:]) or receipt["status"] != "completed":
                continue
            value = read_json(self.store.directory / receipt["artifact"])
            require(fingerprint(value) == receipt["sha256"], "项目回执已改变")
            known.add(value["id"])
        projects, page, total = [], 1, None
        while True:
            result = self.command("list_projects", {"page": page, "pageSize": 100})
            require(isinstance(result.get("items"), list) and type(result.get("total")) is int and result["total"] >= 0, "项目列表响应无效")
            require(total is None or total == result["total"], "项目列表分页总数变化，不重新写入")
            total = result["total"]
            projects.extend(result["items"])
            require(len({project["id"] for project in projects}) == len(projects) <= total, "项目列表分页重复或超出总数，不重新写入")
            if len(projects) == total:
                break
            require(bool(result["items"]), "项目列表分页不完整，不重新写入")
            page += 1
        candidates = [project for project in projects if project["id"] not in known and project.get("title") == title
            and project.get("project_type") == kind and project.get("my_role") == "owner" and project.get("root_project_id") is None]
        matched = []
        for project in candidates:
            chapters = self.command("list_chapters", {"project_id": project["id"]})
            if prefix:
                if len(chapters) != len(prefix["chapters"]):
                    continue
                feedback = self.command("get_project_fact_feedback", {"project_id": project["id"]})
                if self.chapter_state(chapters) == prefix["chapters"] and self.settled_feedback(feedback) == prefix["feedback"]:
                    matched.append(project)
            elif not chapters:
                matched.append(project)
        require(len(matched) <= 1 and (matched or not candidates), "项目回读未唯一匹配原创建计划，不重新写入")
        if matched:
            return self.adopt_prefix_project(matched[0], prefix) if prefix else matched[0]
        # The old server is stopped and family imports commit atomically; no row means no committed creation.
        if prefix:
            imported = self.command("import_project_family_upload", prefix["package"])
            require(len(imported) == 1, "前文快照必须只含一个小说项目")
            return self.adopt_prefix_project(imported[0], prefix)
        return self.create_empty_project(story, fingerprint(rows))

    def analyze_recorded(self, key, project_id, chapter_id, content):
        inputs = {"chapter_id": chapter_id, "content": content}
        return self.continued_stage(key, inputs, lambda: self.analyze(chapter_id),
            lambda: self.resume_analysis(project_id, chapter_id, content))

    def reconcile_import(self, project_id, number, title, content):
        chapters = self.command("list_chapters", {"project_id": project_id})
        matches = [chapter for chapter in chapters if chapter["chapter_number"] == number]
        require(len(matches) == 1 and matches[0]["project_id"] == project_id
                and matches[0]["title"] == title and matches[0]["content"] == content,
                "导入结果不确定，回读未唯一匹配原章节，不重新提交写入")
        return matches[0]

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
            self.fact_feedback(project_id)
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
                raise EvaluationError(FULL_CONTEXT_BUDGET_ERROR)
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
