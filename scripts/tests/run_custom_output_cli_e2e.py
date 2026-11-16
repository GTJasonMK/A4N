#!/usr/bin/env python3
"""Verify custom blueprint/outline outputs on a disposable real Server with a mock Provider."""

from __future__ import annotations

import json
import tempfile
import traceback
import uuid
from pathlib import Path

from run_cli_contract_e2e import (
    checked, cli_e2e_parser, configure_mock_models, logged_in_cli,
    provider_log_entries, runtime_snapshot, secure_json,
)


def main():
    args = cli_e2e_parser(__doc__).parse_args()
    args.report.parent.mkdir(parents=True, exist_ok=True)
    report = {"success": False, "checks": []}
    try:
        with tempfile.TemporaryDirectory(prefix="custom-output-", dir=args.report.parent) as directory:
            work = Path(directory)
            cli = logged_in_cli(args, work)
            snapshot = runtime_snapshot(args.provider_url)
            snapshot["llm"]["model"] = "a4n-custom-structured"
            secure_json(work / "runtime.json", snapshot)
            configure_mock_models(cli, work / "runtime.json")
            provider_start_index = len(provider_log_entries(args.provider_log))
            described = set()

            def call(name, value, *, raw=False):
                if name not in described:
                    checked(cli, ["capabilities", "describe", name], name + " contract")
                    described.add(name)
                return checked(cli, ["call", name, "--args", "-"], name,
                    json.dumps(value if raw else {"input": value}, ensure_ascii=False))[0]["data"]

            def generate(name, value):
                handle = call(name, {**value, "meta": {"start_request_id": str(uuid.uuid4())}})
                checked(cli, ["task", "watch", handle["task_id"], "--attempt", str(handle["attempt"])], name + " completion")
                result = checked(cli, ["task", "get", handle["task_id"], "--attempt", str(handle["attempt"])], name + " result")[0]["data"]
                assert result["handle"]["status"] == "completed", result

            project = checked(cli, ["project", "create", "--title", "自定义输出隔离验证",
                "--project-type", "novel_long", "--use-context"], "project")[0]["data"]
            project_id = project["id"]
            report["project_id"] = project_id
            contract = {
                "schema": {"type": "object", "properties": {"结果": {"type": "object"}, "评注": {"type": "string"}},
                    "required": ["结果", "评注"], "additionalProperties": False},
                "projection": {"kind": "path", "path": "/结果"},
            }
            configured = set()
            for item in call("prompt_assembly_list", {}, raw=True):
                name = item["prompt_name"]
                if name not in {"blueprint_stage_system", "part_outline_single", "outline"} or item["call_key"].startswith("prompt:"):
                    continue
                scope = {"call_key": item["call_key"], "prompt_name": name, "project_id": project_id}
                assembly = call("prompt_assembly_get", scope)
                call("prompt_assembly_save", {**scope, "config": {**assembly["config"], "output_contract": contract}})
                configured.add(name)
            assert configured == {"blueprint_stage_system", "part_outline_single", "outline"}, configured
            report["checks"].append("custom contracts configured at discovered blueprint and outline call sites")

            generate("start_blueprint_generation", {"project_id": project_id, "title": "逆行时钟", "genre": "都市时间悬疑"})
            assert call("get_blueprint", {"projectId": project_id}, raw=True)
            generate("start_outline_generation", {"project_id": project_id,
                "operation": {"kind": "generate_parts", "part_count": 1, "chapters_per_part": 1}})
            parts = call("list_parts", {"projectId": project_id}, raw=True)
            assert len(parts) == 1, parts
            generate("start_outline_generation", {"project_id": project_id,
                "operation": {"kind": "generate_part_chapter_outlines", "part_id": parts[0]["id"]}})
            assert len(call("list_chapter_outlines", {"projectId": project_id}, raw=True)) == 1
            report["checks"].append("custom JSON passes business validation through blueprint, part and chapter generation")

            outputs = call("prompt_assembly_get", scope)["project_context"]["structured_outputs"]
            assert len(outputs) == 6, outputs
            for run_id in {item["workflow_run_id"] for item in outputs}:
                details = call("get_workflow_run_detail", {"workflow_run_id": run_id, "include_generation_runs": False})
                for checkpoint in details["checkpoints"]:
                    record = (checkpoint.get("artifacts_json") or {}).get("custom_output")
                    if record is None:
                        continue
                    assert "messages" in checkpoint["input_fingerprint_json"], checkpoint
                    assert record["model_output"]["评注"] == "完整保留", record
                    assert json.loads(record["model_response_content"]) == record["model_output"]
                    assert record["model_output"]["结果"] == record["business_output"]
                    assert json.loads(checkpoint["checkpoint_json"]["response_content"]) == record["business_output"]
            report["checks"].append("all six root-message checkpoints preserve custom originals and restorable business JSON")
            requests = [row["body"] for row in provider_log_entries(args.provider_log)[provider_start_index:]
                if row["body"].get("model") == "a4n-custom-structured"]
            assert len(requests) == 6, {"expected_provider_requests": 6, "actual": len(requests)}
            assert all(request["response_format"]["json_schema"]["schema"] == contract["schema"] for request in requests)
            report["checks"].append("the actual Provider receives the custom native schema for every stage")
            report["success"] = True
    except Exception as error:
        report["error"] = str(error)
        report["traceback"] = traceback.format_exc()
    args.report.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
    print(json.dumps(report, ensure_ascii=False))
    return 0 if report["success"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
