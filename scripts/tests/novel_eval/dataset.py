"""Read and validate authored stories, point-in-time questions and source anchors."""

from __future__ import annotations

import hashlib
import json
from pathlib import Path


class EvaluationError(ValueError):
    pass


def canonical(value) -> str:
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"), allow_nan=False)


def fingerprint(value) -> str:
    return hashlib.sha256(canonical(value).encode()).hexdigest()


def decode_json(raw: str):
    def reject_constant(value):
        raise EvaluationError(f"无效数值：{value}")
    def unique(pairs):
        result = {}
        for key, value in pairs:
            if key in result:
                raise EvaluationError(f"重复 JSON 字段：{key}")
            result[key] = value
        return result

    return json.loads(raw, object_pairs_hook=unique, parse_constant=reject_constant)


def read_json(path: Path):
    try:
        return decode_json(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise EvaluationError(f"读取 {path.name} 失败：{error}") from error


def require(condition, message):
    if not condition:
        raise EvaluationError(message)


def text(value, label):
    require(isinstance(value, str) and bool(value.strip()), f"{label} 必须是非空文字")
    return value


def integer(value, label, minimum=1):
    require(type(value) is int and value >= minimum, f"{label} 必须是 >= {minimum} 的整数")
    return value


def child(root: Path, name: str) -> Path:
    require(isinstance(name, str) and not Path(name).is_absolute() and ".." not in Path(name).parts,
            "数据路径必须位于数据集目录内")
    path = root / name
    require(not path.is_symlink() and path.resolve().is_relative_to(root.resolve()), "数据路径越界或为符号链接")
    return path


def paragraphs(story: dict) -> list[dict]:
    result = []
    for chapter in story["chapters"]:
        for index, content in enumerate(chapter["paragraphs"], 1):
            result.append({"id": f"{story['id']}:ch{chapter['number']:03}:p{index:02}",
                           "chapter": chapter["number"], "title": chapter["title"], "text": content,
                           "revision": hashlib.sha256(content.encode()).hexdigest()})
    return result


def story_source_hash(story: dict, through=None):
    return fingerprint({key: ([chapter for chapter in value if through is None or chapter["number"] <= through]
                             if key == "chapters" else value)
                        for key, value in story.items() if key not in ("case_table", "split")})


def load_dataset(root: Path) -> dict:
    root = root.resolve()
    manifest = read_json(root / "manifest.json")
    require(isinstance(manifest, dict), "数据集 manifest 必须是对象")
    require(manifest.get("schema_version") == 1, "不支持的数据集版本")
    text(manifest.get("version"), "dataset.version")
    require(isinstance(manifest.get("stories"), list) and manifest["stories"], "故事清单为空")
    stories, cases, sources, files = {}, {}, {}, {}
    for entry in manifest["stories"]:
        require(isinstance(entry, dict) and isinstance(entry.get("file"), str), "故事条目必须包含文件名")
        path = child(root, entry["file"])
        story = read_json(path)
        require(isinstance(story, dict), "故事文件必须是对象")
        story_id = text(story.get("id"), "story.id")
        require(story_id not in stories, f"故事重复：{story_id}")
        require(story.get("split") in ("dev", "test"), f"{story_id} split 无效")
        require(story.get("length_class") in ("short", "long"), f"{story_id} 篇幅类型无效")
        for field in ("title", "genre", "premise"):
            text(story.get(field), f"{story_id}.{field}")
        chapters = story.get("chapters")
        require(isinstance(chapters, list) and chapters, f"{story_id} 没有正文")
        require(all(isinstance(chapter, dict) for chapter in chapters), "章节必须为对象")
        require([chapter.get("number") for chapter in chapters] == list(range(1, len(chapters) + 1)),
                f"{story_id} 章节必须从 1 连续编号")
        for chapter in chapters:
            integer(chapter.get("number"), "chapter.number")
            text(chapter.get("title"), "chapter.title")
            require(isinstance(chapter.get("paragraphs"), list) and chapter["paragraphs"], "章节正文为空")
            for paragraph in chapter["paragraphs"]:
                text(paragraph, "paragraph")
        rows = paragraphs(story)
        require(len({row["text"] for row in rows}) == len(rows), f"{story_id} 有重复段落")
        stories[story_id] = story
        sources.update({row["id"]: {**row, "story_id": story_id} for row in rows})
        files[entry["file"]] = hashlib.sha256(path.read_bytes()).hexdigest()
        table = story.get("case_table")
        require(isinstance(table, list) and table, f"{story_id} 没有任务")
        columns = ("type", "cutoff", "query", "answers", "evidence", "tags", "checks", "mutation")
        for index, values in enumerate(table, 1):
            require(isinstance(values, list) and 6 <= len(values) <= 8, f"{story_id} 任务表列数无效")
            case = dict(zip(columns, values))
            require(isinstance(case["answers"], dict), "答案必须为字段到可接受值的对象")
            require(all(isinstance(value, list) for value in case["answers"].values()), "答案可接受值必须为列表")
            case["response_fields"] = sorted(case["answers"])
            case["answerable"] = any(bool(value) for value in case["answers"].values())
            require(not case["answerable"] or all(case["answers"].values()), "同一题不能混用已知答案和未知字段")
            case["answers"] = {key: value for key, value in case["answers"].items() if value}
            def locator(value):
                require(isinstance(value, str), "证据位置必须是文字")
                parts = value.split(".")
                require(len(parts) == 2 and all(part.isdigit() and int(part) > 0 for part in parts), "证据位置须为 章节.段落")
                return f"{story_id}:ch{int(parts[0]):03}:p{int(parts[1]):02}"
            require(isinstance(case["evidence"], list) and all(isinstance(group, list) for group in case["evidence"]), "证据必须分组列出")
            case["evidence"] = [[locator(value) for value in group] for group in case["evidence"]]
            if case.get("mutation"):
                require(isinstance(case["mutation"], dict), "修订操作必须是对象")
                case["mutation"] = {**case["mutation"], "source_id": locator(case["mutation"]["source_id"])}
            case_id = f"{story_id}:{index:02}"
            require(case.get("type") in ("retrieval", "reasoning", "writing", "revision"), f"{case_id} 类型无效")
            cutoff = integer(case.get("cutoff"), case_id + ".cutoff")
            require(cutoff <= len(chapters), f"{case_id} 可见章节超出正文")
            text(case.get("query"), case_id + ".query")
            require(isinstance(case.get("tags"), list) and case["tags"]
                    and all(isinstance(tag, str) and tag for tag in case["tags"]), f"{case_id} 缺少能力标签")
            groups = case.get("evidence")
            require(isinstance(groups, list), f"{case_id} evidence 必须是分组列表")
            for group in groups:
                require(isinstance(group, list) and group and len(group) == len(set(group)), f"{case_id} 证据组无效")
                for source_id in group:
                    require(source_id in sources and sources[source_id]["story_id"] == story_id,
                            f"{case_id} 引用未知/跨故事来源：{source_id}")
                    require(sources[source_id]["chapter"] <= cutoff, f"{case_id} 标注泄漏未来章节")
            if case["type"] != "writing":
                require(bool(case["response_fields"]), f"{case_id} 必须声明不泄漏可回答性的响应字段")
                answers = case.get("answers")
                require(isinstance(answers, dict), f"{case_id} 缺少标准字段答案")
                require(type(case.get("answerable")) is bool, f"{case_id} 缺少 answerable")
                require(bool(answers) == case["answerable"], f"{case_id} answerable 与答案不符")
                require(bool(groups) == case["answerable"], f"{case_id} answerable 与证据不符")
                for key, alternatives in answers.items():
                    text(key, "answer key")
                    require(isinstance(alternatives, list) and alternatives
                            and all(isinstance(item, str) and item.strip() for item in alternatives),
                            f"{case_id} 答案必须列出明确可接受值")
            if case["type"] in ("writing", "revision"):
                checks = case.get("checks")
                require(isinstance(checks, list) and checks and all(isinstance(item, str) and item.strip() for item in checks),
                        f"{case_id} 缺少语义核验条件")
            if case["type"] == "revision":
                mutation = case.get("mutation", {})
                source_id = mutation.get("source_id")
                require(source_id in sources and sources[source_id]["story_id"] == story_id
                        and sources[source_id]["chapter"] <= cutoff, f"{case_id} 修改来源无效")
                before, after = text(mutation.get("before"), "mutation.before"), text(mutation.get("after"), "mutation.after")
                require(before != after and sources[source_id]["text"].count(before) == 1, f"{case_id} 修改须唯一命中原文")
            gold = dict(case)
            distance = max((cutoff - sources[value]["chapter"] for group in groups for value in group), default=None)
            bucket = ("unknown" if distance is None else "same_chapter" if distance == 0 else
                      "1-3" if distance <= 3 else "4-10" if distance <= 10 else "11-25" if distance <= 25 else "26+")
            cases[case_id] = {**gold, "id": case_id, "story_id": story_id, "split": story["split"],
                              "length_class": story["length_class"], "evidence_distance": distance, "distance_bucket": bucket}
    manifest_hash = hashlib.sha256((root / "manifest.json").read_bytes()).hexdigest()
    snapshot = {"manifest.json": manifest_hash, **files}
    return {"manifest": manifest, "stories": stories, "cases": cases, "sources": sources,
            "snapshot": snapshot, "sha256": fingerprint(snapshot)}


def visible_sources(dataset: dict, case: dict, *, revised=False) -> list[dict]:
    rows = [dict(row) for row in dataset["sources"].values()
            if row["story_id"] == case["story_id"] and row["chapter"] <= case["cutoff"]]
    if revised:
        mutation = case["mutation"]
        for row in rows:
            if row["id"] == mutation["source_id"]:
                row["text"] = row["text"].replace(mutation["before"], mutation["after"], 1)
                row["revision"] = hashlib.sha256(row["text"].encode()).hexdigest()
    return rows


def public_task(case: dict) -> dict:
    # These are the user's request and response field names, never labels or qrels.
    result = {key: case[key] for key in ("id", "type", "story_id", "cutoff", "query")}
    if case["type"] != "writing":
        result["answer_fields"] = case["response_fields"]
    return result


def dataset_summary(dataset: dict) -> dict:
    return {"version": dataset["manifest"]["version"], "splits": {
        split: {"story_ids": sorted(story["id"] for story in dataset["stories"].values() if story["split"] == split),
                "cases": sum(case["split"] == split for case in dataset["cases"].values())}
        for split in ("dev", "test")}}


def select_cases(dataset: dict, profile: str) -> list[dict]:
    rows = list(dataset["cases"].values())
    if profile == "smoke":
        selected = []
        for story_id, story in dataset["stories"].items():
            if story["split"] != "dev":
                continue
            for kind in ("retrieval", "reasoning", "writing", "revision"):
                candidates = [row for row in rows if row["story_id"] == story_id and row["type"] == kind]
                chosen = candidates[:2]
                unknown = next((row for row in candidates if row.get("answerable") is False), None) if kind in ("retrieval", "reasoning") else None
                if unknown and unknown not in chosen:
                    chosen[-1] = unknown
                selected.extend(chosen)
        return selected
    require(profile in ("dev", "full"), "profile 必须是 smoke、dev 或 full")
    split = "dev" if profile == "dev" else "test"
    return [row for row in rows if row["split"] == split]
