"""Deterministic fact/evidence grading and story-cluster paired comparisons."""

from __future__ import annotations

import math
import random
import re
import statistics
import unicodedata
from collections import defaultdict

from .dataset import require


def normalized(value: str) -> str:
    value = unicodedata.normalize("NFKC", value).strip().casefold()
    digits = "零一二三四五六七八九"
    numbers = {name: str(index) for index, name in enumerate(digits)}
    numbers.update({"零" + digits[index]: str(index) for index in range(10)})
    numbers["两"] = "2"
    for number in range(10, 100):
        name = (digits[number // 10] if number >= 20 else "") + "十" + (digits[number % 10] if number % 10 else "")
        numbers[name] = str(number)
    numbers.update({digits[index] + "千": str(index * 1000) for index in range(1, 10)})
    pattern = "|".join(sorted(numbers, key=len, reverse=True))
    value = re.sub(r"(" + pattern + r")(?=开尔文|分钟|人|伏|帕|斗|石|斛|升|日|页|号|寸|格|时|分)",
                   lambda match: numbers[match[0]], value)
    value = re.sub(r"(\d+)时(?:(\d+)分|整)",
                   lambda match: f"{int(match[1]):02}:{int(match[2] or 0):02}", value)
    return value


def evidence_coverage(groups: list[list[str]], found: set[str]) -> float | None:
    return sum(bool(found.intersection(group)) for group in groups) / len(groups) if groups else None


def retrieval_metrics(groups: list[list[str]], ranked: list[list[str]], context_ids: list[str], *, relevant_pool_count=None) -> dict:
    relevant = {source for group in groups for source in group}
    if not relevant:
        return {"recall_at_5": None, "recall_at_10": None, "ndcg_at_10": None,
                "mrr_at_10": None, "context_coverage": None}
    gains = [int(bool(set(sources) & relevant)) for sources in ranked[:10]]
    ideal = sum(1 / math.log2(index + 2) for index in range(min(10, relevant_pool_count or 0)))
    return {"recall_at_5": evidence_coverage(groups, {value for row in ranked[:5] for value in row}),
            "recall_at_10": evidence_coverage(groups, {value for row in ranked[:10] for value in row}),
            "ndcg_at_10": sum(gain / math.log2(index + 2) for index, gain in enumerate(gains)) / ideal if ideal else None,
            "mrr_at_10": next((1 / (index + 1) for index, gain in enumerate(gains) if gain), 0.0),
            "context_coverage": evidence_coverage(groups, set(context_ids))}


def grade_answer(case: dict, response: dict, visible: set[str]) -> dict:
    require(isinstance(response, dict) and set(response) == {"answerable", "answers", "citations"}, "答案形状无效")
    require(type(response["answerable"]) is bool and isinstance(response["answers"], dict), "答案字段类型无效")
    citations = response["citations"]
    require(isinstance(citations, list) and all(isinstance(value, str) for value in citations)
            and len(citations) == len(set(citations)), "引用必须是不重复的来源 ID 列表")
    answers = response["answers"]
    require(all(isinstance(key, str) and isinstance(value, str) for key, value in answers.items()), "答案必须是文字字段")
    expected = case["answers"]
    def field_value(key, value):
        value = normalized(value)
        if key in ("知情者", "签名者", "见证人", "见证者"):
            return tuple(sorted(re.split(r"和|与|及|、|，", value)))
        if key == "顺序":
            return re.sub(r"\s*(?:→|->|，|、)\s*", "、", value)
        return value
    fields = {key: key in answers and field_value(key, answers[key]) in {field_value(key, value) for value in alternatives}
              for key, alternatives in expected.items()}
    shape_ok = set(answers) == set(expected)
    answerable_ok = response["answerable"] == case["answerable"]
    citations_valid = set(citations) <= visible
    coverage = evidence_coverage(case["evidence"], set(citations))
    relevant = {source for group in case["evidence"] for source in group}
    citation_precision = (len(set(citations) & relevant) / len(citations)) if citations else None
    supported = coverage == 1.0 if case["answerable"] else not citations
    correct = answerable_ok and shape_ok and all(fields.values())
    return {"answer_correct": correct, "field_accuracy": sum(fields.values()) / len(fields) if fields else float(correct),
            "answerability_correct": answerable_ok, "citations_valid": citations_valid,
            "citation_coverage": coverage, "citation_precision": citation_precision,
            "hard_pass": correct and citations_valid and supported and (citation_precision == 1.0 or not case["answerable"])}


def paired_comparison(rows: list[dict], metric: str, treatment="M", baseline="B2", *, draws=5000) -> dict:
    cells = {}
    stories = {}
    for row in rows:
        value = row.get("metrics", {}).get(metric)
        if metric in ("hard_pass", "semantic_hard_pass") and row.get("status") == "failed":
            value = 0.0
        elif row.get("status") != "completed":
            continue
        if isinstance(value, (int, float)):
            cells[(row["case_id"], row["method"], row.get("repeat", 1))] = float(value)
            stories[row["case_id"]] = row["story_id"]
    by_case = defaultdict(list)
    for (case_id, method, repeat), value in cells.items():
        other = cells.get((case_id, baseline, repeat))
        if method == treatment and other is not None:
            by_case[case_id].append(value - other)
    differences = defaultdict(list)
    for case_id, values in by_case.items():
        differences[stories[case_id]].append(statistics.mean(values))
    means = [statistics.mean(values) for values in differences.values()]
    if not means:
        return {"metric": metric, "status": "no_paired_data", "story_count": 0}
    delta = statistics.mean(means)
    result = {"metric": metric, "treatment": treatment, "baseline": baseline,
              "delta": delta, "story_count": len(means), "paired_cases": len(by_case),
              "paired_repetitions": sum(len(values) for values in by_case.values()), "status": "descriptive_only"}
    if len(means) < 2:
        return result
    rng = random.Random(20261114)
    boot = sorted(statistics.mean(rng.choices(means, k=len(means))) for _ in range(draws))
    result.update(ci95=[boot[int(draws * .025)], boot[min(draws - 1, int(draws * .975))]])
    # Exact paired sign permutations keep repeated generations inside their story.
    if len(means) <= 16:
        null = [statistics.mean(value if bits & (1 << index) else -value for index, value in enumerate(means))
                for bits in range(1 << len(means))]
        result["p_value"] = sum(abs(value) >= abs(delta) - 1e-12 for value in null) / len(null)
    result["status"] = "estimated"
    return result


def holm(comparisons: list[dict]) -> list[dict]:
    indexed = sorted(((index, row["p_value"]) for index, row in enumerate(comparisons) if "p_value" in row), key=lambda item: item[1])
    maximum = 0.0
    result = [dict(row) for row in comparisons]
    for rank, (index, value) in enumerate(indexed):
        maximum = max(maximum, min(1.0, value * (len(indexed) - rank)))
        result[index]["p_holm"] = maximum
    return result
