"""Expand authored scenes without exposing questions or labels; retain every gold anchor."""

from __future__ import annotations

import copy
import json
from pathlib import Path

from .dataset import EvaluationError, canonical, decode_json, fingerprint, read_json, require, story_source_hash
from .production import chat_request


def authoring_format(field, schema):
    return {"type": "json_schema", "json_schema": {"name": "novel_corpus_" + field, "strict": True,
        "schema": {"type": "object", "properties": {field: schema}, "required": [field], "additionalProperties": False}}}


def validate_chapter(chapter, result, bounds):
    require(isinstance(result, dict) and set(result) == {"paragraphs"}, "扩写须返回 paragraphs 对象")
    paragraphs = result["paragraphs"]
    require(isinstance(paragraphs, list) and paragraphs and all(isinstance(value, str) and value.strip() for value in paragraphs), "扩写正文为空")
    require(len(paragraphs) == len(set(paragraphs)), "扩写不能复制重复段落凑字")
    positions = []
    for anchor in chapter["paragraphs"]:
        require(paragraphs.count(anchor) == 1, "扩写必须原样保留每个场景证据段落且恰好一次")
        positions.append(paragraphs.index(anchor))
    require(positions == sorted(positions), "扩写不能调换原有事实的出现顺序")
    chars = sum(len(value) for value in paragraphs)
    require(bounds[0] <= chars <= bounds[1], f"正文字数 {chars} 超出 {bounds[0]} 至 {bounds[1]}")
    return {"paragraphs": paragraphs, "chars": chars, "sha256": fingerprint(paragraphs)}


def expansion_request(story, chapter, bounds, previous_tail):
    prefix = {"premise": story["premise"], "title": story["title"], "genre": story["genre"],
              "story_outline": [{"number": row["number"], "title": row["title"], "scenes": row["paragraphs"]}
                                for row in story["chapters"] if row["number"] <= chapter["number"]]}
    system = ("为给定小说场景写出段落间的完整叙事。不得发明会改变既有事实、时间线、身份、物品归属、规则、人物知情范围的情节。"
              "可以补充动作、对白、感受、环境及不冲突的支线，避免反复解释同一规则。"
              "总字数不能用概括、提纲或重复填充。后续章节的信息不得提前让本章人物获知。\n"
              + canonical(prefix))
    count = len(chapter["paragraphs"]) + 1
    target = ((bounds[0] + bounds[1]) // 2 - sum(len(value) for value in chapter["paragraphs"])) // count
    request = chat_request(system, canonical({"target_chapter": chapter["number"], "anchors": chapter["paragraphs"],
        "section_count": count, "target_chars_per_section": target, "previous_tail": previous_tail,
        "instruction": "事实锚点将由程序插入，只写间隔中的新正文，不抄写或改写锚点。sections为叙事间隔数组，"
            "首节在首锚点前，中间各节在相邻锚点之间，末节在末锚点后。每节至少两段，达到指定节字数。"}),
        output_tokens=8192, temperature=.8)
    request["response_format"] = authoring_format("sections", {"type": "array", "minItems": count, "maxItems": count,
        "items": {"type": "array", "minItems": 2, "items": {"type": "string", "minLength": 1}}})
    return request


def assemble_sections(chapter, result):
    require(isinstance(result, dict) and set(result) == {"sections"}, "扩写须返回 sections 对象")
    sections = result["sections"]
    require(isinstance(sections, list), "扩写 sections 必须是数组")
    expected = len(chapter["paragraphs"]) + 1
    require(len(sections) == expected, f"扩写间隔数量应为 {expected} 节，实际为 {len(sections)} 节；不能把段落拆成单独一节")
    paragraphs = []
    for index, section in enumerate(sections):
        require(isinstance(section, list) and len(section) >= 2 and all(isinstance(value, str) and value.strip() for value in section), "叙事间隔必须包含至少两个完整段落")
        require(not any(anchor in paragraph for anchor in chapter["paragraphs"] for paragraph in section), "新增段落不能重复事实锚点")
        paragraphs.extend(section)
        if index < len(chapter["paragraphs"]):
            paragraphs.append(chapter["paragraphs"][index])
    return {"paragraphs": paragraphs}


def materialize(dataset, stories, store, call, *, imported=None):
    results = []
    target = dataset["manifest"]["target"]
    for story in stories:
        previous_tail = ""
        bounds = target[story["length_class"] + "_chapter_chars"]
        def persist_story():
            from .evidence import save_json
            chapters = [row for row in results if row["story_id"] == story["id"]]
            save_json(store.directory / "corpus" / (story["id"] + ".json"), {"seed_sha256": dataset["sha256"], "story_id": story["id"],
                "source_story_sha256": story_source_hash(story),
                "chapters": chapters, "complete": len(chapters) == len(story["chapters"]), "independently_reviewed": False,
                "authoring_models": store.identity.get("models", {}), "authoring_driver_sha256": store.identity["driver_sha256"]})
        for chapter in story["chapters"]:
            key = f"expand/{story['id']}/{chapter['number']}"
            if imported and key + "/validated" in imported:
                imported_value = imported[key + "/validated"]
                validated = validate_chapter(chapter, {"paragraphs": imported_value["paragraphs"]}, bounds)
                receipt = store.stage(key + "/imported", {"seed": chapter, "artifact_sha256": imported_value["sha256"]}, lambda: validated)
                previous_tail = "\n\n".join(receipt["paragraphs"])[-600:]
                results.append({"story_id": story["id"], "chapter": chapter["number"], **receipt})
                persist_story()
                continue
            request = expansion_request(story, chapter, bounds, previous_tail)
            def supplement(current):
                for attempt in range(2):
                    checked = validate_chapter(chapter, current, (0, bounds[1]))
                    if checked["chars"] >= bounds[0]:
                        return current
                    continuation = copy.deepcopy(request)
                    continuation["response_format"] = authoring_format("paragraphs", {"type": "array", "minItems": 1,
                        "items": {"type": "string", "minLength": 1}})
                    continuation["messages"][-1] = {"role": "user", "content": canonical({"existing_chapter": current["paragraphs"],
                        "instruction": "从现有正文最后一段接续，只补充本场景中的动作、对白或反应，不重复已发生的情节，不提前写下一章。返回paragraphs数组，只包含新增段落。",
                        "minimum_additional_chars": bounds[0] - checked["chars"],
                        "maximum_additional_chars": bounds[1] - checked["chars"],
                        "target_additional_chars": (bounds[0] + bounds[1]) // 2 - checked["chars"]})}
                    suffix = "" if attempt == 0 else "-" + str(attempt + 1)
                    response = call(key + "/length-completion" + suffix, continuation)
                    extra = decode_json(response["response"]["message"]["content"])
                    require(isinstance(extra, dict) and set(extra) == {"paragraphs"} and isinstance(extra["paragraphs"], list), "补充段落结构非法")
                    current = {"paragraphs": current["paragraphs"] + extra["paragraphs"]}
                return current
            response = call(key + "/generate", request)
            raw = response["response"]["message"]["content"]
            try:
                parsed = assemble_sections(chapter, decode_json(raw))
                validated = validate_chapter(chapter, parsed, bounds)
            except (EvaluationError, json.JSONDecodeError) as error:
                short = None
                try:
                    candidate = assemble_sections(chapter, decode_json(raw))
                    checked = validate_chapter(chapter, candidate, (0, bounds[1]))
                    if checked["chars"] < bounds[0]:
                        short = candidate
                except (ValueError, TypeError):
                    pass
                if short is not None:
                    parsed = supplement(short)
                else:
                    repair = copy.deepcopy(request)
                    repair["messages"].append({"role": "user", "content": canonical({"validation_error": str(error),
                        "minimum_total_chars": bounds[0], "maximum_total_chars": bounds[1],
                        "previous_output": raw, "instruction": "按原 sections 合同修正格式和节长度，重新给出完整各节。"})})
                    response = call(key + "/repair-1", repair)
                    parsed = assemble_sections(chapter, decode_json(response["response"]["message"]["content"]))
                    checked = validate_chapter(chapter, parsed, (0, bounds[1]))
                    if checked["chars"] < bounds[0]:
                        parsed = supplement(parsed)
                validated = validate_chapter(chapter, parsed, bounds)
            receipt = store.stage(key + "/validated", {"seed": chapter, "response": parsed}, lambda: validated)
            previous_tail = "\n\n".join(receipt["paragraphs"])[-600:]
            results.append({"story_id": story["id"], "chapter": chapter["number"], **receipt})
            persist_story()
            print(canonical({"story": story["id"], "chapter": chapter["number"], "chars": receipt["chars"], "status": "saved"}), flush=True)
    return results


def import_validated(directory, identity, dataset=None):
    from .evidence import RunStore
    state = read_json(directory / "run.json")
    require(state["identity"]["action"] == "materialize"
            and state["identity"]["models_sha256"] == identity["models_sha256"], "只能复用相同模型已验证的创作成果")
    old = RunStore(directory, state["identity"], resume=True)
    try:
        result = {}
        snapshot = old.state["stages"].get("dataset-snapshot")
        earlier = None
        if snapshot and snapshot["status"] == "completed":
            earlier = read_json(directory / snapshot["artifact"])
            require(fingerprint(earlier) == snapshot["sha256"], "原始数据快照已改变")
        changed = state["identity"]["dataset_sha256"] != identity["dataset_sha256"]
        require(not changed or earlier is not None and dataset is not None, "数据改变时必须核对原始故事快照")
        for key, receipt in old.state["stages"].items():
            if key.endswith(("/validated", "/imported")) and receipt["status"] == "completed":
                _, story_id, chapter, _ = key.split("/")
                if changed:
                    if story_id not in dataset["stories"] or story_source_hash(earlier["stories"][story_id], int(chapter)) != story_source_hash(dataset["stories"][story_id], int(chapter)):
                        continue
                value = read_json(directory / receipt["artifact"])
                require(fingerprint(value) == receipt["sha256"], "旧创作成果的证据被修改")
                result[key.removesuffix("/imported").removesuffix("/validated") + "/validated"] = value
        return result
    finally:
        old.close()


def attach_corpus(dataset, directory: Path, selected_story_ids: set[str]):
    result = copy.deepcopy(dataset)
    hashes = {}
    for story_id in sorted(selected_story_ids):
        value = read_json(directory / (story_id + ".json"))
        require(value.get("source_story_sha256") == story_source_hash(result["stories"][story_id])
                and value.get("story_id") == story_id, "扩写正文与原始故事不匹配")
        story = result["stories"][story_id]
        require(len(value["chapters"]) == len(story["chapters"]), "扩写正文不完整，不能以场景原文补齐")
        hashes[story_id] = fingerprint(value)
        for chapter, expanded in zip(story["chapters"], value["chapters"], strict=True):
            require(expanded["chapter"] == chapter["number"], "扩写章节顺序不一致")
            checked = validate_chapter(chapter, {"paragraphs": expanded["paragraphs"]}, result["manifest"]["target"][story["length_class"] + "_chapter_chars"])
            require(checked["sha256"] == expanded["sha256"], "扩写正文哈希不一致")
            original = {text: f"{story_id}:ch{chapter['number']:03}:p{index:02}" for index, text in enumerate(chapter["paragraphs"], 1)}
            for source_id in list(result["sources"]):
                row = result["sources"][source_id]
                if row["story_id"] == story_id and row["chapter"] == chapter["number"]:
                    del result["sources"][source_id]
            for index, text in enumerate(checked["paragraphs"], 1):
                source_id = original.get(text, f"{story_id}:ch{chapter['number']:03}:x{index:03}")
                import hashlib
                result["sources"][source_id] = {"id": source_id, "story_id": story_id, "chapter": chapter["number"],
                    "title": chapter["title"], "text": text, "revision": hashlib.sha256(text.encode()).hexdigest()}
    result["manifest"]["corpus_stage"] = "expanded_pending_review"
    result["snapshot"].update({"corpus/" + key + ".json": value for key, value in hashes.items()})
    result["sha256"] = fingerprint(result["snapshot"])
    return result
