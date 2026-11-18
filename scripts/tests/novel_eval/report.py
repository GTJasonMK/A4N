"""Recompute reports from immutable per-case results; never infer quality from Mock."""

import statistics
from collections import Counter, defaultdict

from .metrics import holm, paired_comparison


def summarize(rows):
    metrics = defaultdict(list)
    for row in rows:
        if row["status"] != "completed":
            continue
        for key, value in row.get("metrics", {}).items():
            if isinstance(value, (int, float)):
                metrics[key].append(float(value))
    eligible = [row for row in rows if row["type"] in ("reasoning", "revision")]
    return {"planned": len(rows), "completed": sum(row["status"] == "completed" for row in rows),
            "generation_completed": sum(row.get("generation_completed", row["status"] == "completed") for row in rows),
            "task_pass_over_planned": sum(row.get("metrics", {}).get("hard_pass") is True for row in eligible) / len(eligible) if eligible else None,
            "semantic_pass_over_planned": sum(row.get("metrics", {}).get("semantic_hard_pass") is True for row in eligible) / len(eligible) if eligible else None,
            "statuses": dict(Counter(row["status"] for row in rows)),
            "failure_categories": dict(Counter(row.get("failure_category", "unclassified") for row in rows if row["status"] == "failed")),
            "metrics": {key: {"mean": statistics.mean(values), "n": len(values)} for key, values in metrics.items()}}


def dispatch_metadata(identity, dispatched_calls):
    return {"dispatched_calls": dispatched_calls,
            "new_dispatched_calls": dispatched_calls - identity.get("continued_from", {}).get("inherited_dispatched_calls", 0),
            "live_provider_tested": identity["mode"] == "live" and dispatched_calls > 0}


def report(rows, identity, *, errors=(), corpus_stage="authored_scenes", dispatched_calls=0):
    groups = defaultdict(list)
    for row in rows:
        for group in ("method:" + row["method"], "length:" + row["length_class"], "type:" + row["type"]):
            groups[group].append(row)
        for dimension in ("length_class", "type", "distance_bucket"):
            groups[f"method:{row['method']}/{dimension}:{row.get(dimension, 'unknown')}"].append(row)
        for tag in row.get("tags", []):
            groups["tag:" + tag].append(row)
    actual = identity["mode"] == "live"
    reasoning_rows = [row for row in rows if row["type"] in ("reasoning", "revision")]
    comparisons = holm([paired_comparison(reasoning_rows, "semantic_hard_pass"), paired_comparison(rows, "context_coverage")]) if actual else []
    all_executed = bool(rows) and all(row["status"] in ("completed", "not_applicable") for row in rows)
    limits = ["Mock 仅验证执行和评分，不能证明方法效果。", "场景语料不等价于计划篇幅的完整小说。",
              "未完成的语义相关性标注不填充 nDCG；准确来源未覆盖时保留未标注状态。",
              "文学结论需独立审题及至少20%文本复核，程序不会自动宣称已完成人工复核。"]
    if identity.get("judge_relationship") == "same_model":
        limits.append("写作与评审使用同一模型，本轮语义和文学评分属于同模型自评，不能作为独立评审结论。")
    return {"schema_version": 1, "identity": identity, "dataset": identity.get("dataset"), "execution_complete": all_executed and not errors,
            **dispatch_metadata(identity, dispatched_calls),
            "corpus_stage": corpus_stage, "literary_conclusion_verified": False,
            "summary": summarize(rows), "groups": {key: summarize(value) for key, value in sorted(groups.items())},
            "primary_comparisons": comparisons, "confirmatory_claims_allowed": False,
            "errors": list(errors), "cases": rows,
            "limits": limits}


def markdown(value):
    lines = ["# 小说评测报告", "", f"模式：{value['identity']['mode']}；数据：{value['identity']['dataset_sha256']}", "",
             f"执行完整：{value['execution_complete']}；已派发真实请求：{bool(value['live_provider_tested'])}", ""]
    dataset = value.get("dataset")
    if dataset is not None:
        dev, test = dataset["splits"]["dev"], dataset["splits"]["test"]
        lines.extend([f"数据版本：{dataset['version']}；开发集：{len(dev['story_ids'])}个故事、{dev['cases']}题；"
                      f"测试集：{len(test['story_ids'])}个故事、{test['cases']}题。", ""])
    if value["identity"].get("profile"):
        lines.extend([f"运行范围：{value['identity']['profile']}；计划任务：{len({row['case_id'] for row in value['cases']})}题；"
                      f"方法评测单元：{len(value['cases'])}个。", ""])
    models = value["identity"].get("models", {})
    if models:
        lines.extend(["；".join(f"{role}：{config['provider']}/{config['model']}" for role, config in models.items()), ""])
    lines.extend(["| 方法 | 计划 | 完成 | 结构化严格通过率 | 语义通过率 | 上下文证据覆盖率 |", "|---|---:|---:|---:|---:|---:|"])
    for name, group in value["groups"].items():
        if not name.startswith("method:") or "/" in name:
            continue
        def formatted(key):
            return f"{group['metrics'][key]['mean']:.1%}" if key in group["metrics"] else "未评分"
        passed = f"{group['task_pass_over_planned']:.1%}" if group["task_pass_over_planned"] is not None else "未评分"
        semantic = f"{group['semantic_pass_over_planned']:.1%}" if group["semantic_pass_over_planned"] is not None else "未评分"
        lines.append(f"| {name[7:]} | {group['planned']} | {group['completed']} | {passed} | {semantic} | {formatted('context_coverage')} |")
    lines.extend(["", "## 结果边界", "", *["- " + item for item in value["limits"]]])
    failures = [row for row in value["cases"] if row["status"] not in ("completed", "not_applicable")]
    if value["errors"] or failures:
        lines.extend(["", "## 未完成事项", ""])
        lines.extend("- " + item for item in value["errors"])
        for role, calls in value.get("provider_calls", {}).items():
            statuses = Counter(call.get("status") for call in calls if call.get("status") != 200)
            if statuses:
                lines.append(f"- {role} 请求结果：" + "，".join(f"HTTP {status} 共 {count} 次" for status, count in statuses.items()))
        for row in failures[:5]:
            reason = row.get("error", row.get("reason", row["status"])).split("<", 1)[0].replace("\n", " ")[:300]
            lines.append(f"- {row['key']}：{reason}")
        if len(failures) > 5:
            lines.append(f"- 另有 {len(failures) - 5} 项未完成，详见 JSON 逐项记录。")
    return "\n".join(lines) + "\n"
