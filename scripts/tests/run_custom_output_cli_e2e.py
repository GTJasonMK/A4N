#!/usr/bin/env python3
"""Verify custom blueprint/outline outputs on a disposable real Server with a mock Provider."""

from __future__ import annotations

import json
import copy
import tempfile
import traceback
import uuid
from pathlib import Path

from run_cli_contract_e2e import (
    checked, cli_e2e_parser, command_error, configure_mock_models, logged_in_cli,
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

            def call(name, value, *, raw=False, failure=None):
                if name not in described:
                    checked(cli, ["capabilities", "describe", name], name + " contract")
                    described.add(name)
                encoded = json.dumps(value if raw else {"input": value}, ensure_ascii=False)
                command = ["call", name, "--args", "-"]
                if failure:
                    result = cli.run(command, encoded)
                    assert result["exit_code"] not in (0, 7, 10, 11, 124) and failure in command_error(result).get("message", ""), result
                    return
                return checked(cli, command, name, encoded)[0]["data"]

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

            guided_scope = {"call_key": "OutlineService.regenerate_part_outline", "prompt_name": "part_outline_single", "project_id": project_id}
            assembly = call("prompt_assembly_get", guided_scope)
            business_schema = assembly["output_definitions"][0]["schema"]
            guided_schema = copy.deepcopy(business_schema)
            guided_schema["properties"]["title"]["description"] = "标题要揭示本卷的核心矛盾。"
            guided_contract = {"schema": {"type": "object", "properties": {"result": guided_schema, "评注": {"type": "string", "description": "说明创作依据"}},
                "required": ["result", "评注"], "additionalProperties": False}, "projection": {"kind": "path", "path": "/result"}}
            sections = [
                {"id": "goal", "title": "任务目标", "kind": "custom", "value": "根据当前小说资料生成完整分卷大纲，保持因果连贯。", "enabled": True},
                {"id": "data", "title": "项目资料", "kind": "variable", "value": "project_info.title", "enabled": True},
                {"id": "style", "title": "我的创作要求", "kind": "custom", "value": "用人物行动和具体线索推动故事，不提前揭示谜底。", "enabled": True},
                {"id": "disabled", "title": "停用分区", "kind": "custom", "value": "disabled-section-sentinel", "enabled": False},
            ]
            guided_config = {"blocks": sections, "output_contract": guided_contract}
            call("prompt_assembly_save", {**guided_scope, "config": guided_config})
            restored = call("prompt_assembly_get", guided_scope)
            assert restored["config"] == guided_config and restored["output_definitions"][0]["schema"] == business_schema
            assert restored["rendered_preview"].index("## 任务目标") < restored["rendered_preview"].index("## 项目资料") < restored["rendered_preview"].index("## 我的创作要求")
            assert "disabled-section-sentinel" not in restored["rendered_preview"]
            report["checks"].append("named sections and required-field descriptions persist; source data is scoped and disabled instructions are omitted")
            sample = {"result": {"title": "时钟停摆", "summary": "主角寻找时钟停摆的原因。", "theme": "选择的代价", "key_events": ["发现", "调查", "抉择"], "character_focus": {}}, "评注": "完整保留"}
            assert call("prompt_assembly_get", {**guided_scope, "preview_output": sample})["projected_output"] == sample["result"]
            permissive = copy.deepcopy(guided_config)
            permissive["output_contract"]["schema"]["properties"]["result"] = {"type": "object"}
            call("prompt_assembly_get", {**guided_scope, "preview_config": permissive, "preview_output": {"result": {}, "评注": "完整保留"}}, failure="必需的输出字段")
            assert call("prompt_assembly_get", guided_scope)["config"] == guided_config
            report["checks"].append("sample preview validates the required business fields even when an advanced schema removes its own constraints")
            before_guided = len(provider_log_entries(args.provider_log))
            generate("start_outline_generation", {"project_id": project_id, "operation": {"kind": "regenerate_part_outline", "part_id": parts[0]["id"]}})
            guided_requests = [row["body"] for row in provider_log_entries(args.provider_log)[before_guided:] if row["body"].get("model") == "a4n-custom-structured"]
            assert len(guided_requests) == 1, guided_requests
            actual = guided_requests[0]
            system = "\n".join(row["content"] for row in actual["messages"] if row["role"] == "system")
            assert "## 我的创作要求" in system and "disabled-section-sentinel" not in system
            assert actual["response_format"]["json_schema"]["schema"] == guided_contract["schema"]
            records = call("prompt_assembly_get", guided_scope)["project_context"]["structured_outputs"]
            guided_record = next(item for item in records if "result" in item["output"])
            assert guided_record["output"]["评注"] == "完整保留"
            assert guided_record["output"]["result"]["title"]
            report["checks"].append("the actual model request uses only the saved sections and amended descriptions; regenerated results and supplemental content are saved")
            report["success"] = True
    except Exception as error:
        report["error"] = str(error)
        report["traceback"] = traceback.format_exc()
    args.report.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
    print(json.dumps(report, ensure_ascii=False))
    return 0 if report["success"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
