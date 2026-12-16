#!/usr/bin/env python3
"""Verify prompt definitions, project overrides, document revisions and trials on an isolated Mock stack."""

from __future__ import annotations

import copy
import json
import tempfile
import traceback
import uuid
from pathlib import Path

from run_cli_contract_e2e import (
    checked, cli_e2e_parser, command_error, configure_mock_models, logged_in_cli,
    provider_log_entries, secure_json, text_model_snapshot,
)


def main():
    parser = cli_e2e_parser(__doc__)
    args = parser.parse_args()
    args.report.parent.mkdir(parents=True, exist_ok=True)
    report = {"success": False, "checks": []}
    try:
        with tempfile.TemporaryDirectory(prefix="prompt-definition-", dir=args.report.parent) as directory:
            work = Path(directory)
            cli = logged_in_cli(args, work)

            def configure_text_model(model, path):
                snapshot = text_model_snapshot(args.provider_url)
                snapshot["llm"]["model"] = model
                secure_json(path, snapshot)
                configure_mock_models(cli, path)

            configure_text_model("a4n-custom-structured", work / "runtime.json")
            described = set()

            def call(name, value, *, raw=False, failure=None, destructive=False):
                if name not in described:
                    checked(cli, ["capabilities", "describe", name], name + " contract")
                    described.add(name)
                command = ["call", name, "--args", "-"]
                if destructive:
                    command.append("--allow-destructive")
                encoded = json.dumps(value if raw else {"input": value}, ensure_ascii=False)
                if failure:
                    result = cli.run(command, encoded)
                    assert result["exit_code"] not in (0, 7, 10, 11, 124) and failure in command_error(result).get("message", ""), result
                    return None
                return checked(cli, command, name, encoded)[0]["data"]

            def generate(name, value):
                handle = call(name, {**value, "meta": {"start_request_id": str(uuid.uuid4())}})
                checked(cli, ["task", "watch", handle["task_id"], "--attempt", str(handle["attempt"])], name + " completion")
                result = checked(cli, ["task", "get", handle["task_id"], "--attempt", str(handle["attempt"])], name + " result")[0]["data"]
                assert result["handle"]["status"] == "completed", result

            prompts = {row["name"]: row for row in call("prompt_list", {}, raw=True)}
            assert len(prompts) >= 92
            assert all(row["definition"] and row["default_definition"] for row in prompts.values())
            assert all("content" not in row for row in prompts.values())
            for prompt in prompts.values():
                outputs = prompt["output_definitions"]
                assert bool(outputs) == (prompt["definition"]["request_kind"] == "chat"), prompt["name"]
                for output in outputs:
                    assert output["format"] in {"json", "text", "tool_calls"}
                    assert ("schema" in output) == (output["format"] == "json")
            report["output_inventory"] = [{"name": prompt["name"], "request_kind": prompt["definition"]["request_kind"],
                "outputs": [{"name": output["name"], "format": output["format"], "root_type": output.get("schema", {}).get("type")} for output in prompt["output_definitions"]]}
                for prompt in prompts.values()]
            assert all(region["id"] and region["kind"] for row in prompts.values() for region in row["definition"]["regions"])
            report["checks"].append("all registered prompts expose explicit definitions and defaults")
            text_definition = copy.deepcopy(prompts["canvas_text_transform"]["definition"])
            sample = {"definition": text_definition, "variables": {}, "input": "测试输入", "project_id": None, "output_name": None}
            array_preview = call("prompt_preview_request", {"name": "character_conflict_check", **sample})
            assert "response_format" not in array_preview["request"]
            assert array_preview["output_definitions"][0]["schema"]["type"] == "array"
            assert any('[A4N_OUTPUT_CONTRACT]' in row["content"] and '"type":"array"' in row["content"] for row in array_preview["request"]["messages"])
            text_preview = call("prompt_preview_request", {"name": "canvas_text_transform", **sample})
            assert "response_format" not in text_preview["request"]
            assert text_preview["output_definitions"] == [{"format": "text", "name": "canvas_text_transform"}]
            assert not any('[A4N_OUTPUT_CONTRACT]' in row["content"] for row in text_preview["request"]["messages"])
            agent_sample = {"name": "agent_method", "definition": prompts["agent_method"]["definition"], "variables": {"profile_id": "general", "delegated": False},
                "input": "核对当前目标", "project_id": None, "output_name": "agent_json_compat"}
            agent_preview = call("prompt_preview_request", agent_sample)
            assert agent_preview["request"]["response_format"]["type"] == "json_object"
            assert any(row["content"] == agent_sample["input"] and row["role"] == "user" for row in agent_preview["request"]["messages"])
            call("prompt_preview_request", {**agent_sample, "output_name": None}, failure="请选择")
            call("prompt_preview_request", {**agent_sample, "output_name": "native_tools"}, failure="工具与权限上下文")
            report["checks"].append("every independent prompt declares its output format; array, text and Agent protocol previews preserve their actual output mode")
            report["output_previews"] = {"array": array_preview["request"], "text": text_preview["request"], "agent": agent_preview["request"]}
            invalid = copy.deepcopy(prompts["blueprint_story_core"]["definition"])
            invalid["output_contract"] = {
                "schema": {"type": "object", "properties": {
                    "结果": {"type": "object", "x-a4n-field-id": "duplicate"},
                    "评注": {"type": "string", "x-a4n-field-id": "duplicate"},
                }}, "projection": {"kind": "path", "path": "/结果"},
            }
            call("prompt_update", {"name": "blueprint_story_core", "definition": invalid,
                "expected_version": prompts["blueprint_story_core"]["version"]}, failure="创作字段 ID 重复")
            assert next(row for row in call("prompt_list", {}, raw=True) if row["name"] == "blueprint_story_core")["definition"] == prompts["blueprint_story_core"]["definition"]
            report["checks"].append("schemas with duplicate document field IDs are rejected before generation without changing the saved definition")
            shared = prompts["blueprint_stage_system"]
            edited = copy.deepcopy(shared["definition"])
            marker = "区域定义验收：保留人物选择的因果依据。"
            edited["regions"][0]["content"] = "\n\n" + edited["regions"][0]["content"] + "\n\n" + marker + "\n\n"
            saved = call("prompt_update", {"name": shared["name"], "definition": edited, "expected_version": shared["version"]})
            assert saved["definition"] == edited
            assert next(row for row in call("prompt_list", {}, raw=True) if row["name"] == shared["name"])["definition"] == edited
            comparison = call("prompt_render_ab", {"template_name": "blueprint_story_core", "variables": {}, "project_id": None})
            assert marker in comparison["current"] and marker not in comparison["original"]
            report["checks"].append("saved region whitespace is preserved and A/B uses the complete default shared-region snapshot")
            call("prompt_update", {"name": shared["name"], "definition": shared["definition"], "expected_version": shared["version"]}, failure="其他会话")
            call("prompt_reset", {"name": shared["name"], "expected_version": shared["version"]}, failure="其他会话", destructive=True)
            report["checks"].append("global save and reset reject stale versions without losing the current definition")
            settings = json.loads(call("export_all_configs_json", {}, raw=True))
            row = next(row for row in settings["prompts_modified"] if row["name"] == shared["name"])
            assert marker in row["content"]
            row["content"] = row["content"].replace(marker, "{% if %}", 1)
            call("import_all_configs", {"settings_json": json.dumps(settings), "overwrite": True},
                 destructive=True, failure="模板无效")
            unchanged = next(row for row in call("prompt_list", {}, raw=True) if row["name"] == shared["name"])
            assert unchanged["version"] == saved["version"] and unchanged["definition"] == edited
            report["checks"].append("settings import uses the prompt service compiler and preserves the previous version on failure")

            project = checked(cli, ["project", "create", "--title", "区域与成果结构隔离验证", "--project-type", "novel_long", "--use-context"], "project")[0]["data"]
            project_id = project["id"]
            report["project_id"] = project_id
            contract = {
                "schema": {"type": "object", "properties": {"结果": {"type": "object"}, "评注": {"type": "string"}},
                    "required": ["结果", "评注"], "additionalProperties": False},
                "projection": {"kind": "path", "path": "/结果"},
            }
            stages = ["blueprint_story_core", "blueprint_world", "blueprint_characters", "blueprint_relationships", "part_outline_single", "outline"]
            invalid_template = copy.deepcopy(prompts[stages[0]]["definition"])
            invalid_template["regions"][0]["enabled"] = True
            invalid_template["regions"][0]["content"] = "{% if %}"
            call("prompt_set_project_override", {"project_id": project_id, "name": stages[0],
                 "definition": invalid_template, "expected_version": None}, failure="模板无效")
            assert call("prompt_list_project_overrides", {"projectId": project_id}, raw=True) == []
            report["checks"].append("the prompt service rejects invalid project templates before saving an override")
            for name in stages:
                definition = copy.deepcopy(prompts[name]["definition"])
                definition["output_contract"] = contract
                call("prompt_set_project_override", {"project_id": project_id, "name": name, "definition": definition, "expected_version": None})
            overrides = {row["prompt_name"]: row for row in call("prompt_list_project_overrides", {"projectId": project_id}, raw=True)}
            assert set(overrides) == set(stages)
            call("prompt_set_project_override", {"project_id": project_id, "name": stages[0], "definition": overrides[stages[0]]["definition"], "expected_version": None}, failure="其他编辑")
            history = call("prompt_project_history", {"project_id": project_id, "name": stages[0]})
            assert len(history) == 2 and history[0]["is_override"] is True and history[1]["is_override"] is False
            assert history[0]["definition"]["imports"] == []
            assert any(marker in region["content"] for region in history[0]["definition"]["regions"])
            report["checks"].append("project definitions are persisted once and concurrent creation is rejected")

            start = len(provider_log_entries(args.provider_log))
            generate("start_blueprint_generation", {"project_id": project_id, "title": "逆行时钟", "genre": "都市时间悬疑"})
            assert call("get_blueprint", {"projectId": project_id}, raw=True)
            generate("start_outline_generation", {"project_id": project_id, "operation": {"kind": "generate_parts", "part_count": 1, "chapters_per_part": 1}})
            parts = call("list_parts", {"projectId": project_id}, raw=True)
            assert len(parts) == 1
            generate("start_outline_generation", {"project_id": project_id, "operation": {"kind": "generate_part_chapter_outlines", "part_id": parts[0]["id"]}})
            assert len(call("list_chapter_outlines", {"projectId": project_id}, raw=True)) == 1
            requests = [row["body"] for row in provider_log_entries(args.provider_log)[start:] if row["body"].get("model") == "a4n-custom-structured"]
            assert len(requests) == 6, len(requests)
            assert all(request["response_format"]["json_schema"]["schema"] == contract["schema"] for request in requests)
            assert all(any(marker in message["content"] for message in request["messages"]) for request in requests[:4])
            assert all("prompt_definition" not in request and "protected_output_contract" not in request for request in requests)
            report["checks"].append("six real generation requests use project schemas and shared regions while preserving blueprint and outline behavior")

            documents = []
            for name in stages:
                rows = call("content_document_list", {"project_id": project_id, "producer": name, "chapter_id": None, "before_id": None})
                assert len(rows) == 1, (name, rows)
                documents.append(call("content_document_get", {"project_id": project_id, "document_id": rows[0]["id"]}))
            assert all(document["document"]["data"]["评注"] == "完整保留" for document in documents)
            original = documents[0]
            document = original["document"]
            note = document["schema"]["definition"]["schema"]["properties"]["评注"]
            portable = {"producer": document["schema"]["producer"], "schema": copy.deepcopy(document["schema"]["definition"]["schema"]), "data": copy.deepcopy(document["data"])}
            field = portable["schema"]["properties"].pop("评注")
            portable["schema"]["properties"]["创作笔记"] = {"type": "object", "properties": {"依据": field}, "required": ["依据"]}
            portable["schema"]["required"] = ["结果", "创作笔记"]
            portable["data"]["创作笔记"] = {"依据": portable["data"].pop("评注")}
            revised = call("content_document_save", {"project_id": project_id, "document_id": original["id"], "expected_revision": original["revision"], "document": portable})
            assert revised["revision"] == original["revision"] + 1
            assert call("content_document_get", {"project_id": project_id, "document_id": original["id"]})["document"] == document
            call("content_document_save", {"project_id": project_id, "document_id": original["id"], "expected_revision": original["revision"], "document": portable}, failure="新版本")
            report["checks"].append("nested renamed fields preserve stable IDs, historical schemas and data, and stale edits cannot overwrite a revision")

            binding = {"variable": "creative_note", "producer": document["schema"]["producer"], "field_id": note["x-a4n-field-id"], "required": True, "document_id": None, "chapter_id": None}
            definition = copy.deepcopy(prompts["inspiration"]["definition"])
            definition.update({"imports": [], "bindings": [binding], "regions": [{"id": "reference", "title": "参考资料", "kind": "reference", "enabled": True, "content": "{{ creative_note }}"}],
                "messages": [{"id": "reference", "role": "assistant", "source": {"kind": "regions", "region_ids": ["reference"]}}, {"id": "input", "role": "user", "source": {"kind": "input"}}]})
            call("prompt_set_project_override", {"project_id": project_id, "name": "inspiration", "definition": definition, "expected_version": None})
            preview_input = {"name": "inspiration", "definition": definition, "variables": {}, "input": "继续构思", "project_id": project_id, "output_name": None}
            preview = call("prompt_preview_request", preview_input)
            messages = preview["request"]["messages"]
            reference_index = next(index for index, message in enumerate(messages) if "完整保留" in message["content"])
            input_index = next(index for index, message in enumerate(messages) if message["content"] == "继续构思")
            assert messages[reference_index]["role"] == "assistant" and reference_index < input_index
            assert preview["definition"]["bound_sources"][0]["document_id"] == revised["id"]
            assert preview["definition"]["bound_sources"][0]["schema_revision"] == revised["document"]["schema"]["revision"]
            report["checks"].append("actual preview uses edited message roles and resolves renamed fields with immutable source versions")

            broken = copy.deepcopy(portable)
            broken["schema"] = {"type": "object", "properties": {}}
            broken["data"] = {}
            call("content_document_save", {"project_id": project_id, "document_id": revised["id"], "expected_revision": revised["revision"], "document": broken}, failure="引用的字段")
            chapter = checked(cli, ["chapter", "import", "--number", "1", "--title", "范围验证", "--content", "林岚将来信放在窗边，决定等雨停后出门。"], "binding scope chapter")[0]["data"]
            scoped = copy.deepcopy(definition)
            scoped["bindings"][0]["chapter_id"] = chapter["id"]
            current_override = next(row for row in call("prompt_list_project_overrides", {"projectId": project_id}, raw=True) if row["prompt_name"] == "inspiration")
            call("prompt_set_project_override", {"project_id": project_id, "name": "inspiration", "definition": scoped, "expected_version": current_override["version"]})
            removed = call("content_document_save", {"project_id": project_id, "document_id": revised["id"], "expected_revision": revised["revision"], "document": broken})
            assert removed["document"]["data"] == {}, removed
            call("content_document_save", {"project_id": project_id, "document_id": removed["id"], "expected_revision": removed["revision"], "document": portable})
            current_override = next(row for row in call("prompt_list_project_overrides", {"projectId": project_id}, raw=True) if row["prompt_name"] == "inspiration")
            call("prompt_set_project_override", {"project_id": project_id, "name": "inspiration", "definition": definition, "expected_version": current_override["version"]})
            report["checks"].append("field deletion checks only consumers whose chapter scope can select the changed document")
            pinned_definition = copy.deepcopy(definition)
            pinned_definition["bindings"][0]["document_id"] = original["id"]
            pinned = call("prompt_preview_request", {**preview_input, "definition": pinned_definition})
            assert pinned["definition"]["bound_sources"][0]["document_id"] == original["id"]
            report["checks"].append("deleting a consumed field is rejected and explicitly pinned bindings keep historical versions")

            trial_id = str(uuid.uuid4())
            configure_text_model("a4n-prompt-trial", work / "trial-runtime.json")
            before_trial = len(provider_log_entries(args.provider_log))
            trial = call("prompt_run_trial", {"trial_id": trial_id, "preview": preview_input})
            assert trial["status"] == "completed" and trial["validation_error"] is None, trial
            replay = call("prompt_run_trial", {"trial_id": trial_id, "preview": preview_input})
            assert replay == trial
            assert len(provider_log_entries(args.provider_log)) == before_trial + 1
            assert any(row["trial_id"] == trial_id for row in call("prompt_trial_history", {"name": "inspiration"}, raw=True))
            report["checks"].append("one trial ID dispatches once and retains the real response, usage and history")

            restored = call("prompt_reset", {"name": shared["name"], "expected_version": saved["version"]}, destructive=True)
            assert restored["definition"] == shared["definition"] and not restored["is_modified"]
            overrides = {row["prompt_name"]: row for row in call("prompt_list_project_overrides", {"projectId": project_id}, raw=True)}
            call("prompt_remove_project_override", {"project_id": project_id, "name": stages[0], "expected_version": overrides[stages[0]]["version"]}, destructive=True, failure="请先调整消费者")
            call("prompt_remove_project_override", {"project_id": project_id, "name": "inspiration", "expected_version": overrides["inspiration"]["version"]}, destructive=True)
            call("prompt_remove_project_override", {"project_id": project_id, "name": stages[0], "expected_version": overrides[stages[0]]["version"]}, destructive=True)
            assert stages[0] not in {row["prompt_name"] for row in call("prompt_list_project_overrides", {"projectId": project_id}, raw=True)}
            restored_history = call("prompt_project_history", {"project_id": project_id, "name": stages[0]})
            assert restored_history[0]["is_override"] is False
            assert history[0]["definition"] in [row["definition"] for row in restored_history]
            report["checks"].append("global reset and project inheritance restore persisted definitions after verification")
            report["success"] = True
    except Exception as error:
        report["error"] = str(error)
        report["traceback"] = traceback.format_exc()
    args.report.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
    print(json.dumps({"success": report["success"], "checks": len(report["checks"]), "report": str(args.report)}, ensure_ascii=False))
    return 0 if report["success"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
