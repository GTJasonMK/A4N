"""Five-chapter closed-loop generation; each branch owns its saved project state."""

import copy
from .dataset import fingerprint, require, visible_sources
from .judge import validate_writing, writing_request
from .production import raw_context


def rollout_plan(dataset, repeats, methods=None):
    return [{"story_id": story["id"], "method": method, "repeat": repeat, "chapter": chapter, "status": "not_run"}
            for story in dataset["stories"].values() if story["split"] == "test" and story["length_class"] == "long"
            for method in ("M", "B2") if methods is None or method in methods
            for repeat in range(1, repeats + 1) for chapter in range(31, 36)]


def run_rollouts(experiment):
    require(experiment.mode == "live", "连续生成必须通过真实项目保存与分析")
    plan = rollout_plan(experiment.dataset, experiment.repeats, {row["method"] for row in experiment.results})
    failed = set()
    states = {}
    for row in plan:
        branch = (row["story_id"], row["method"], row["repeat"])
        key = "rollout/" + "/".join(map(str, branch))
        if branch in failed:
            row.update(status="blocked_by_previous_chapter")
            continue
        if "judge" in experiment.unavailable_roles:
            row.update(status="not_run_judge_unavailable")
            continue
        limit = experiment.store.identity.get("max_calls")
        if limit and experiment.store.state["dispatched_calls"] >= limit:
            row.update(status="not_run_budget")
            continue
        try:
            story = experiment.dataset["stories"][row["story_id"]]
            if branch not in states:
                seed = {"story_id": story["id"], "cutoff": 30}
                sources = visible_sources(experiment.dataset, seed)
                project_id, _ = experiment.production.project(story, 30, sources,
                    label=f"rollout-{row['method']}-{row['repeat']}", analyze=row["method"] == "M")
                states[branch] = {"project_id": project_id, "rows": sources}
            state = states[branch]
            chapter = story["chapters"][row["chapter"] - 1]
            case = {"id": key + "/" + str(row["chapter"]), "story_id": story["id"], "type": "writing",
                "cutoff": row["chapter"] - 1, "query": "续写本章并落实章纲：" + "\n".join(chapter["paragraphs"]),
                "checks": ["不得违背前文已确认事实及人物知情范围", "本章落实以下章纲：" + "\n".join(chapter["paragraphs"])]}

            def assembly():
                if row["method"] == "M":
                    return experiment.production_writing_request(case, state["project_id"])
                prepared = experiment.production.prepare(state["project_id"], case, raw_only=True)
                trace = experiment.production.retrieve(prepared, row["method"])
                sources = copy.deepcopy(prepared["sources"])
                sources["reference_context"] = sources["context_before"] = None
                rag, _ = raw_context([{"id": item["id"], "text": item["content"]} for item in trace["ranked"]],
                                     experiment.context_bytes, recent=False)
                return experiment.driver.call("assemble", {"sources": sources, "project_id": state["project_id"],
                    "chapter": row["chapter"], "rag": rag})

            def step():
                assembled = experiment.store.stage(case["id"] + "/assembly", {"case": case,
                    "project_id": state["project_id"], "prefix_sha256": fingerprint(state["rows"])}, assembly)
                response = experiment.chat(case["id"] + "/generate", assembled["request"], manifest=assembled["manifest"])
                if row["method"] == "M":
                    require(assembled["planned_request"]["messages"] == response["planned_request"]["messages"],
                            "完整方法的最终消息与生产预览不一致")
                body = response["response"]["message"]["content"]
                saved = experiment.production.continued_stage(case["id"] + "/save", {"content": body}, lambda:
                    experiment.production.command("import_chapter", {"project_id": state["project_id"], "chapter_number": row["chapter"],
                        "title": chapter["title"], "content": body}), lambda:
                    experiment.production.reconcile_import(state["project_id"], row["chapter"], chapter["title"], body))
                if row["method"] == "M":
                    experiment.production.analyze_recorded(case["id"] + "/analyze", state["project_id"], saved["id"], body)
                evidence = [*state["rows"], {"id": "author-outline", "text": "\n".join(chapter["paragraphs"])}]
                judged = experiment.judged(case["id"] + "/judge", writing_request(case, body, evidence),
                    lambda decision: validate_writing(case, body, evidence, decision))
                metrics = judged["validated"]
                return {"body": body, "metrics": metrics, "saved_chapter_id": saved["id"], "project_id": state["project_id"]}

            value = experiment.store.stage(case["id"] + "/step", {"case": case, "prefix_sha256": fingerprint(state["rows"])}, step)
            row.update(value, status="completed")
            state["rows"].append({"id": f"{story['id']}:generated:{row['chapter']}", "story_id": story["id"],
                "chapter": row["chapter"], "title": chapter["title"], "text": value["body"], "revision": fingerprint(value["body"])})
        except (ValueError, OSError, KeyError, TypeError, RuntimeError) as error:
            row.update(status="failed", error=experiment.store.redact(error))
            failed.add(branch)
    summaries = []
    for branch in dict.fromkeys((row["story_id"], row["method"], row["repeat"]) for row in plan):
        rows = [row for row in plan if (row["story_id"], row["method"], row["repeat"]) == branch]
        first = next((row["chapter"] for row in rows if row.get("metrics", {}).get("semantic_hard_pass") is False), None)
        summaries.append({"story_id": branch[0], "method": branch[1], "repeat": branch[2], "first_contradiction_chapter": first,
            "five_chapters_passed": len(rows) == 5 and all(row["status"] == "completed" and row["metrics"]["semantic_hard_pass"] for row in rows)})
    return {"steps": plan, "branches": summaries}
