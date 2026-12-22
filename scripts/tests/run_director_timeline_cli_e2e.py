#!/usr/bin/env python3
"""Verify director points/segments through the current CLI, real Host and mock Provider."""

from __future__ import annotations

import base64
import copy
import hashlib
import io
import json
import os
import subprocess
import tempfile
import time
import traceback
import uuid
import zipfile
from pathlib import Path
from urllib.request import urlopen
from run_cli_contract_e2e import configure_mock_models

from mock_openai.protocol import PNG_1X1_BASE64
from mock_openai.prompt_parsing import json_task_payload
from mock_openai.contract_guard import fixture_prompt_parts
from run_agent_cli_e2e import data
from run_cli_contract_e2e import RunnerError, checked, cli_e2e_parser, command_error, logged_in_cli, provider_log_entries, runtime_snapshot, secure_json


def main():
    parser = cli_e2e_parser(__doc__)
    parser.add_argument("--embedding-dimension", type=int, default=8)
    parser.add_argument("--verify-prompt-mutations", action="store_true")
    args = parser.parse_args()
    args.report.parent.mkdir(parents=True, exist_ok=True)
    report = {"success": False, "checks": [], "commands": []}
    try:
        with tempfile.TemporaryDirectory(prefix="director-v3-", dir=args.report.parent) as directory:
            work = Path(directory)
            cli = logged_in_cli(args, work)

            def configure(model="a4n-virtual-text", *, video_backend=None):
                snapshot = runtime_snapshot(args.provider_url, embedding_dimension=args.embedding_dimension)
                snapshot["llm"]["model"] = model
                snapshot["image"]["supported_sizes"] = [{"width": 1024, "height": 576}]
                if video_backend is not None:
                    snapshot["video"].update(backend=video_backend, default_duration_secs=6,
                                             min_duration_secs=4, max_duration_secs=15)
                secure_json(work / "runtime.json", snapshot)
                configure_mock_models(cli, work / "runtime.json")

            configure()
            described = set()

            def call(name, value, *, raw=False, destructive=False, failure=None):
                if name not in described:
                    checked(cli, ["capabilities", "describe", name], name + " contract")
                    described.add(name)
                payload = value if raw else {"input": value}
                parts = ["call", name, "--args", "-"]
                if destructive:
                    parts.append("--allow-destructive")
                encoded = json.dumps(payload, ensure_ascii=False)
                if failure:
                    result = cli.run(parts, encoded)
                    error = command_error(result)
                    message = str(error.get("message", ""))
                    assert result["exit_code"] not in (0, 7, 10, 11, 124) and failure in message, (name, result["exit_code"], message)
                    if name == "start_chapter_shooting_script_generation":
                        assert error["code"] == "generation_request_invalid" and error["retryable"] is False, error
                    report["commands"].append({"name": name, "expected_rejection": message})
                    return result
                result = checked(cli, parts, name, encoded)[0]["data"]
                report["commands"].append({"name": name, "status": "passed"})
                return result

            def summary(handle):
                return checked(cli, ["task", "get", handle["task_id"], "--attempt", str(handle["attempt"])], "task summary")[0]["data"]

            def project_definition(name):
                overrides = call("prompt_list_project_overrides", {"projectId": project_id}, raw=True)
                override = next((item for item in overrides if item["prompt_name"] == name), None)
                if override:
                    return copy.deepcopy(override["definition"]), override["version"]
                return copy.deepcopy(next(item for item in call("prompt_list", {}, raw=True) if item["name"] == name)["definition"]), None

            def save_definition(name, definition, version=None, failure=None):
                return call("prompt_set_project_override", {"project_id": project_id, "name": name,
                    "definition": definition, "expected_version": version}, failure=failure)

            def inherit_definition(name):
                _, version = project_definition(name)
                call("prompt_remove_project_override", {"project_id": project_id, "name": name, "expected_version": version}, destructive=True)

            def content_documents(name):
                rows = call("content_document_list", {"project_id": project_id, "producer": name, "chapter_id": None, "before_id": None})
                return [call("content_document_get", {"project_id": project_id, "document_id": item["id"]}) for item in rows]

            def complete(handle):
                try:
                    checked(cli, ["task", "watch", handle["task_id"], "--attempt", str(handle["attempt"])], "task watch")
                except RunnerError as error:
                    raise RunnerError(f"{error}: {json.dumps(summary(handle)['terminal_event'], ensure_ascii=False)}") from error
                result = summary(handle)
                assert result["handle"]["status"] == "completed", result
                return result

            def meta():
                return {"start_request_id": str(uuid.uuid4())}

            def shooting(source, mode="full"):
                task = complete(call("start_chapter_shooting_script_generation", {**source, "mode": mode, "meta": meta()}))
                reference = task["result_ref"]
                command = {
                    "chapter_shooting_script": "get_chapter_shooting_script",
                    "chapter_shooting_script_progress": "get_chapter_shooting_script_unit_progress",
                }[reference["kind"]]
                result = call(command, {"project_id": source["project_id"], "source_chapter_id": source["source_chapter_id"]})
                result_id = result["record"]["id"] if "record" in result else result["workflow_run_id"]
                assert str(result_id) == reference["id"]
                return result

            project = data(checked(cli, ["project", "create", "--title", "导演时间线 V3 隔离验证", "--project-type", "novel_long", "--use-context"], "project")[0], "project")
            chapter = data(checked(cli, ["chapter", "import", "--number", "1", "--title", "门与通道", "--content", "林岚停在旧车站通道入口。她观察墙上的钟，推开门，进入地下机房。周衡留在门外。"], "chapter")[0], "chapter")
            root_project_id, chapter_id = project["id"], chapter["id"]
            scenes = [call("create_scene_profile", {"project_id": root_project_id, "profile": {
                "name": name, "scene_type": "room", "importance": "primary", "base_description": name,
                "visual_description": "木门、挂钟与清晰的通道", "spatial_layout": "通道通向门口",
                "atmosphere": "安静", "first_seen_chapter": 1, "last_seen_chapter": 1, "image_prompt_seed": name,
            }})["profile"] for name in ("旧车站通道", "地下机房")]
            video_project = call("create_derived_project", {
                "root_project_id": root_project_id, "derived_kind": "video", "title": "导演时间线 V3 隔离验证 视频",
                "description": "director and video generation fixture", "start_chapter": 1, "end_chapter": 1,
            })
            project_id = video_project["id"]
            resource = {"project_id": project_id, "source_chapter_id": chapter_id}
            report.update(root_project_id=root_project_id, project_id=project_id, chapter_id=chapter_id)
            for owner, name in [(root_project_id, "快照创建后的原作场景"), (project_id, "视频自定义场景")]:
                call("create_scene_profile", {"project_id": owner, "profile": {
                    "name": name, "scene_type": "room", "importance": "primary", "base_description": name,
                    "visual_description": "清晰的通道", "spatial_layout": "通道通向门口", "atmosphere": "安静",
                    "first_seen_chapter": 1, "last_seen_chapter": 1, "image_prompt_seed": name,
                }})
            assert len(call("list_scene_profiles", {"project_id": project_id})) == 1
            choices = call("get_chapter_visual_plan", resource)["scene_choices"]
            assert {item["name"] for item in choices} == {"旧车站通道", "地下机房", "视频自定义场景"}
            paged = []
            offset = 0
            while True:
                page = call("read_chapter_visual_plan", {**resource, "view": {"kind": "scenes", "offset": offset, "limit": 1}})
                assert page["resource"] is None and page["chapter_id"] == chapter_id
                projection = page["projection"]
                assert projection["kind"] == "scenes" and projection["total"] == len(choices)
                paged.extend(projection["items"])
                if projection["next_offset"] is None:
                    break
                assert projection["next_offset"] > offset
                offset = projection["next_offset"]
            assert paged == choices
            empty = call("read_chapter_visual_plan", {**resource, "view": {"kind": "scenes", "offset": len(choices)}})["projection"]
            assert empty["items"] == [] and empty["next_offset"] is None and empty["total"] == len(choices)
            call("read_chapter_visual_plan", {**resource, "view": {"kind": "scenes", "offset": len(choices) + 1}}, failure="分页范围无效")
            report["checks"].append("scene reads before any draft match the GUI: frozen source scenes plus local scenes, excluding post-snapshot additions; pages preserve IDs, bounds and totals")
            image = call("upload_image", {"project_id": project_id, "file_name": "director-reference.png", "mime_type": "image/png",
                "data_base64": PNG_1X1_BASE64, "image_type": "chapter_reference", "prompt": "门口的分镜参考",
                "chapter_id": chapter_id, "panel_id": None, "metadata_json": None})
            plan = call("get_chapter_visual_plan", resource)["starter_plan"]
            plan["points"] = [{"id": point_id, "at_ms": at_ms, "label": point_id, "image_id": image["id"] if at_ms == 0 else None,
                "description": "门口的静态画面", "reference_image_ids": [image["id"]] if point_id == "inside" else []}
                for point_id, at_ms in [("start", 0), ("inside", 1000), ("cut", 3000), ("arrive", 5000), ("end", 9000)]]
            bindings = [{"kind": "scene", "scene_profile_id": scenes[0]["id"]},
                {"kind": "transition", "from_scene_profile_id": scenes[0]["id"], "to_scene_profile_id": scenes[1]["id"]},
                {"kind": "scene", "scene_profile_id": scenes[1]["id"]}]
            plan["segments"] = [{"id": f"shot-{i+1}", "title": f"镜头 {i+1}", "start_point_id": start, "end_point_id": end,
                "prompt": prompt, "scene_binding": bindings[i], "use_end_point_image": False}
                for i, (start, end, prompt) in enumerate([("start", "cut", "林岚观察挂钟，缓缓走到门口。"),
                    ("cut", "arrive", "开门后从旧车站通道进入地下机房。"), ("arrive", "end", "林岚停在机房内，回头看向门外。")])]
            draft = call("save_chapter_visual_plan_draft", {**resource, "authoring_mode": "manual", "record_id": None, "expected_revision": None, "plan": plan})

            def record_input():
                return {**resource, "record_id": draft["record"]["id"], "expected_revision": draft["record"]["revision"]}

            def edit(operation):
                return call("edit_chapter_visual_plan_draft", {**record_input(), "operation": operation})["visual_plan"]

            unchanged = copy.deepcopy(draft)
            draft = edit({"kind": "insert_point", "point": {"id": "additional", "at_ms": 2000, "label": "段内图片点", "image_id": None, "description": "停在门前", "reference_image_ids": []}})
            assert len(draft["plan"]["segments"]) == 3 and len(draft["plan"]["points"]) == 6
            call("edit_chapter_visual_plan_draft", {**resource, "record_id": draft["record"]["id"], "expected_revision": unchanged["record"]["revision"], "operation": {"kind": "scale_timeline", "duration_ms": 18000}}, failure="topology")
            assert call("get_chapter_visual_plan", resource)["draft"]["record"]["revision"] == draft["record"]["revision"]
            report["checks"].append("inserting points preserves shots; stale writes fail")

            baseline = copy.deepcopy(draft)
            text_handle = call("start_visual_plan_prompt_generation", {**record_input(), "meta": meta(), "segment_id": "shot-1", "user_description": "镜头缓缓推近，保留停顿。"})
            result = complete(text_handle)["result_ref"]
            candidate = call("read_visual_plan_prompt_candidate", {"project_id": project_id, "generation_run_id": int(result["id"])})
            assert candidate["plan_sha256"] == baseline["record"]["plan_sha256"] and candidate["prompt"]
            assert hashlib.sha256(json.dumps(candidate, sort_keys=True, ensure_ascii=False, separators=(",", ":")).encode()).hexdigest() == result["revision"]
            current_draft = call("get_chapter_visual_plan", resource)["draft"]
            assert current_draft["plan"] == baseline["plan"], current_draft
            assert current_draft["record"]["revision"] == baseline["record"]["revision"], current_draft["record"]
            draft = edit({"kind": "update_segment", "segment": {**draft["plan"]["segments"][0], "prompt": candidate["prompt"]}})
            report["checks"].append("text generation publishes a readable candidate; only explicit adoption changes the plan")

            baseline = copy.deepcopy(draft)
            options = {"source_chapter_id": chapter_id, "record_id": draft["record"]["id"], "expected_revision": draft["record"]["revision"],
                "point_id": "inside", "user_description": "沿用参考画面，人物停在木门前。", "config_id": cli.model_config_ids["image"]}
            preview = call("preview_visual_plan_point_generation", {"project_id": project_id, "options": options})
            assert preview["reference_image_ids"] == [image["id"]] and preview["aspect_ratio"] == "16:9"
            before_images = len(provider_log_entries(args.provider_log))
            complete(call("start_image_generation", {"project_id": project_id, "meta": meta(), "operation": {"kind": "visual_plan_point", "options": options}}))
            generated = next(row for row in call("list_images_by_project", {"project_id": project_id})
                if (row.get("metadata_json") or {}).get("director_candidate", {}).get("point_id") == "inside")
            current_draft = call("get_chapter_visual_plan", resource)["draft"]
            assert current_draft["plan"] == baseline["plan"], current_draft
            assert current_draft["record"]["revision"] == baseline["record"]["revision"], current_draft["record"]
            requests = provider_log_entries(args.provider_log)[before_images:]
            assert any(row["path"].endswith("/images/edits") and row["body"].get("has_reference_image") for row in requests), requests
            point = next(point for point in draft["plan"]["points"] if point["id"] == "inside")
            draft = edit({"kind": "update_point", "point": {**point, "image_id": generated["id"]}})
            report["checks"].append("image generation sends actual reference bytes and adopts only on request")

            negative = "不要出现绿色圆形路牌"
            image_request = {"prompt": "旧车站走廊空景", "negative_prompt": negative,
                "image_type": "scene", "chapter_id": chapter_id, "aspect_ratio": "16:9", "config_id": cli.model_config_ids["image"]}
            before_batch = len(provider_log_entries(args.provider_log))
            call("preview_batch_images_request", {"project_id": project_id, "requests": [{**image_request, "negative_prompt": 7}]},
                 failure="negative_prompt 必须是字符串")
            assert len(provider_log_entries(args.provider_log)) == before_batch
            complete(call("start_image_generation", {"project_id": project_id, "meta": meta(),
                "operation": {"kind": "batch", "requests": [image_request]}}))
            wire = [row["body"] for row in provider_log_entries(args.provider_log)[before_batch:]
                    if row["path"].endswith("/images/generations")]
            assert len(wire) == 1 and wire[0]["prompt"].count(negative) == 1, wire
            report["checks"].append("batch negative constraints reach the image provider exactly once; invalid types fail before provider I/O")

            configure("a4n-llm-lifecycle-slow")
            before_cancel = len(provider_log_entries(args.provider_log))
            handle = call("start_visual_plan_prompt_generation", {**record_input(), "meta": meta(), "segment_id": "shot-2", "user_description": "取消验证"})
            deadline = time.monotonic() + 10
            while len(provider_log_entries(args.provider_log)) == before_cancel and time.monotonic() < deadline:
                time.sleep(0.05)
            assert len(provider_log_entries(args.provider_log)) > before_cancel
            call("cancel_generation_task", {"task_id": handle["task_id"], "attempt": handle["attempt"]}, destructive=True)
            deadline = time.monotonic() + 10
            while time.monotonic() < deadline:
                cancelled = summary(handle)
                if cancelled["handle"]["status"] == "cancelled":
                    break
                time.sleep(0.1)
            assert cancelled["handle"]["status"] == "cancelled" and cancelled["result_ref"] is None
            current_draft = call("get_chapter_visual_plan", resource)["draft"]
            assert current_draft["plan"] == draft["plan"], current_draft
            assert current_draft["record"]["revision"] == draft["record"]["revision"], current_draft["record"]
            configure()
            report["checks"].append("cancellation stops a running model call without writing a candidate or plan")

            draft = edit({"kind": "scale_timeline", "duration_ms": 18000})
            assert [point["at_ms"] for point in draft["plan"]["points"]] == [0, 2000, 4000, 6000, 10000, 18000]
            confirmed = call("confirm_chapter_visual_plan", record_input(), destructive=True)["visual_plan"]
            assert confirmed["record"]["status"] == "confirmed"
            call("delete_image", {"image_id": image["id"]}, destructive=True, failure="导演编排引用")
            call("delete_scene_profile", {"scene_profile_id": scenes[0]["id"], "downstream_strategy": "reject"}, destructive=True, failure="导演编排引用")
            video_options = {"workflow_mode": "shared_segment_plan", "style": "电影感", "prompt_output_language": "zh_cn", "prompt_batch_size": 1,
                "duration_secs": 6, "duration_secs_options": [6], "aspect_ratio": "16:9", "reference_image_ids": [], "video_library_image_ids": [], "regenerate_existing": False}
            design_definition, design_version = project_definition("chapter_shooting_design_unit")
            design_definition["output_contract"] = {
                "schema": {"type": "object", "properties": {"结果": {"type": "object"}, "评注": {"type": "string"},
                    "estimated_seconds": {"type": "number"}}, "required": ["结果", "评注"], "additionalProperties": False},
                "projection": {"kind": "path", "path": "/结果"},
            }
            save_definition("chapter_shooting_design_unit", design_definition, design_version)
            configure("a4n-custom-structured")
            partial = shooting({**resource, "visual_plan_id": confirmed["record"]["id"]}, "next_scene")
            design_outputs = content_documents("chapter_shooting_design_unit")
            assert any(output["document"]["data"].get("评注") == "完整保留" for output in design_outputs), design_outputs
            inherit_definition("chapter_shooting_design_unit")
            configure()
            report["checks"].append("shooting design accepts an explicit custom output schema with formerly reserved field names and preserves the complete model output")
            assert partial["completed_unit_count"] == 1 and partial["total_unit_count"] == 3
            browser_fixture = {"chapter": chapter, "partial": {"before": copy.deepcopy(partial), "plan": copy.deepcopy(confirmed)}}
            partial_edit = copy.deepcopy(partial["script"])
            partial_edit["scenes"][0]["title"] = "作者保留的场景标题"
            partial_edit["scenes"][0]["shots"][0]["composition"] = "作者保存的构图：门框在左侧，人物在右侧。"
            partial_edit["directing_statement"]["audience_experience"] = "作者保存的观众体验"
            partial = call("edit_chapter_shooting_script_progress", {**resource, "workflow_run_id": partial["workflow_run_id"], "expected_script": partial["script"], "script": partial_edit})["progress"]
            assert call("get_chapter_shooting_script_unit_progress", resource)["script"] == partial_edit
            complete(call("start_video_generation", {"project_id": project_id, "meta": meta(), "operation": {"kind": "prompt_segment_plan", "chapter_id": chapter_id, "options": {**video_options, "target_narrative_unit_index": 1}}}))
            partial_plan = next(row for row in call("list_chapter_video_prompts", {"projectId": project_id, "chapterId": chapter_id}, raw=True) if row["workflow_mode"] == "shared_segment_plan")
            assert partial_plan["metadata_json"]["stale_source_shot_ids"] == []
            before_resume = len(provider_log_entries(args.provider_log))
            script = shooting({**resource, "visual_plan_id": confirmed["record"]["id"]})
            assert script["script"]["scenes"][0] == partial_edit["scenes"][0]
            assert script["script"]["directing_statement"] == partial_edit["directing_statement"]
            assert call("get_chapter_shooting_script", resource)["script"] == script["script"]
            assert not any("target_shot_id=shot-1" in json.dumps(row.get("body", {}), ensure_ascii=False)
                for row in provider_log_entries(args.provider_log)[before_resume:])
            browser_fixture["partial"]["after"] = copy.deepcopy(script)
            report["checks"].append("saved partial scene and directing edits survive full continuation and reread without regenerating completed shots")
            shots = [shot for scene in script["script"]["scenes"] for shot in scene["shots"]]
            assert [shot["shot_id"] for shot in shots] == ["shot-1", "shot-2", "shot-3"]
            assert [(shot["planned_end_ms"] - shot["planned_start_ms"]) / 1000 for shot in shots] == [6, 4, 8]
            assert shots[0]["visual_constraints"]["end_frame"] is None
            assert [point["at_ms"] for point in shots[0]["visual_constraints"]["keyframes"]] == [0, 2000, 4000]
            report["checks"].append("confirmation permits missing images; script preserves shot IDs, timing, internal points and explicit end-frame semantics")

            complete(call("start_video_generation", {"project_id": project_id, "meta": meta(), "operation": {"kind": "prompt_segment_plan", "chapter_id": chapter_id, "options": video_options}}))
            rows = call("list_chapter_video_prompts", {"projectId": project_id, "chapterId": chapter_id}, raw=True)
            shared = next(row for row in rows if row["workflow_mode"] == "shared_segment_plan")
            segments = shared["metadata_json"]["segments"]
            assert shared["id"] == partial_plan["id"]
            assert segments[0] == partial_plan["metadata_json"]["segments"][0]
            assert shared["metadata_json"]["stale_source_shot_ids"] == []
            report["checks"].append("video planning from a saved partial script remains current after later scenes are completed")
            assert [segment["duration_secs"] for segment in segments] == [6, 4, 8]
            assert [segment["source_shot_id"] for segment in segments] == ["shot-1", "shot-2", "shot-3"]

            recipe = shared["metadata_json"]["segment_recipes"][0]
            completed_run = call("list_workflow_runs", {"project_id": project_id, "chapter_id": chapter_id,
                "workflow_kind": "video_segment_plan", "resumable_only": False, "limit": 1})[0]
            draft_scope = {"project_id": project_id, "chapter_id": chapter_id, "workflow_run_id": completed_run["id"]}
            completed_draft = call("load_video_segment_plan_draft", draft_scope)
            assert completed_draft["run"]["status"] == "completed" and completed_draft["run"]["can_resume"] is False
            call("update_video_segment_plan_draft_recipe", {**draft_scope, "source_shot_id": "shot-1",
                "segment_index_in_shot": 1, "recipe": recipe}, failure="completed:更新片段规划草稿")
            report["checks"].append("a just-completed shared plan remains readable while completed draft edits are rejected")
            assert set(recipe["reference_image_ids"]) == {image["id"], generated["id"]}
            assert recipe["workflow_mode"] == "first_frame_chain" and recipe["guidance_mode"] == "keyframes"
            assert recipe["guidance_reference_image_ids"] == recipe["reference_image_ids"]
            video_options.update(segment_plan_prompt_id=shared["id"], target_segment={"source_shot_id": "shot-1", "segment_index_in_shot": 1}, workflow_mode=recipe["workflow_mode"])
            complete(call("start_video_generation", {"project_id": project_id, "meta": meta(), "operation": {"kind": "prompt_videos", "chapter_id": chapter_id, "options": video_options}}))
            report["checks"].append("video planning retains per-shot duration and bound images; keyframe guidance reuses the bound director images")
            rows = call("list_chapter_video_prompts", {"projectId": project_id, "chapterId": chapter_id}, raw=True)
            final_prompt = next(row for row in rows if row["workflow_mode"] == recipe["workflow_mode"] and row["prompt_type"] == "video_prompt")
            assert final_prompt["metadata_json"]["start_first_frame"] is None
            assert final_prompt["metadata_json"]["segment"]["director_constraints"]["end_frame"] is None
            preview_scope = {"projectId": project_id, "chapterId": chapter_id, "promptId": final_prompt["id"],
                "configId": cli.model_config_ids["video"]}
            for ref_ids, expected_count in (([image["id"]], 1), (None, 0)):
                preview = call("preview_chapter_video_request", {
                    **preview_scope, "promptOverride": {"reference_image_ids_json": ref_ids},
                }, raw=True)
                assert len(preview["steps"][0]["request"]["reference_image_urls"]) == expected_count
            saved_prompt = next(row for row in call("list_chapter_video_prompts",
                {"projectId": project_id, "chapterId": chapter_id}, raw=True) if row["id"] == final_prompt["id"])
            assert saved_prompt == final_prompt
            report["checks"].append("chapter video preview replaces or clears unsaved references without changing the stored prompt")

            before_batch = len(provider_log_entries(args.provider_log))
            repeated = call("start_video_generation", {"project_id": project_id, "meta": meta(), "operation": {
                "kind": "chapter_batch", "chapter_id": chapter_id,
                "prompt_ids": [final_prompt["id"], final_prompt["id"]],
                "config_id": cli.model_config_ids["video"],
            }}, failure="prompt_ids 不能重复")
            error = command_error(repeated)
            assert error["code"] == "generation_request_invalid" and error["retryable"] is False, error
            assert len(provider_log_entries(args.provider_log)) == before_batch
            report["checks"].append("chapter batch rejects duplicate prompts before provider I/O")

            complete(call("start_video_generation", {"project_id": project_id, "meta": meta(), "operation": {
                "kind": "chapter", "chapter_id": chapter_id, "prompt_id": final_prompt["id"], "config_id": cli.model_config_ids["video"],
            }}))
            videos = call("list_videos_by_chapter", {"projectId": project_id, "chapterId": chapter_id}, raw=True)
            video = videos[0]
            video_deadline = time.monotonic() + 60
            while time.monotonic() < video_deadline:
                video = call("poll_video_job", {"videoId": video["id"]}, raw=True)
                if video["status"] == "completed":
                    break
                assert video["status"] not in ("failed", "cancelled"), video
                time.sleep(0.2)
            assert video["status"] == "completed" and video["file_path"] and video["duration_secs"] == 6, video
            report["video_id"] = video["id"]
            if args.verify_prompt_mutations:
                from director_prompt_mutations import verify_prompt_mutations

                configure("a4n-video-prompt-optimization-correction")
                verify_prompt_mutations(call, project_id, final_prompt, video, args.provider_log, report)
                report["success"] = True
                return 0
            report["checks"].append("a director shot generates and persists a video through the real provider request and polling path")

            video_patch = {"videoId": video["id"], "input": {
                "expected_updated_at": video["updated_at"], "is_favorite": True,
            }}
            favorited = call("update_video", video_patch, raw=True)
            assert favorited["is_favorite"] is True
            call("update_video", video_patch, raw=True, failure="已被其他操作修改")
            restored = call("update_video", {"videoId": video["id"], "input": {
                "expected_updated_at": favorited["updated_at"], "is_favorite": video["is_favorite"],
            }}, raw=True)
            assert restored["is_favorite"] == video["is_favorite"] and restored["file_path"] == video["file_path"]
            report["checks"].append("video edits accept the returned update timestamp and reject a stale edit")

            call("select_segment_video", {"projectId": project_id, "chapterId": chapter_id, "videoId": video["id"],
                "input": {"segment_plan_prompt_id": shared["id"], "target_segment": {"source_shot_id": "shot-2", "segment_index_in_shot": 1}}},
                raw=True, destructive=True, failure="不属于当前规划片段")
            call("select_segment_video", {"projectId": project_id, "chapterId": chapter_id, "videoId": video["id"],
                "input": {"segment_plan_prompt_id": shared["id"], "target_segment": {"source_shot_id": "shot-1", "segment_index_in_shot": 1}}},
                raw=True, destructive=True)
            continuity_recipe = copy.deepcopy(shared["metadata_json"]["segment_recipes"][1])
            continuity_recipe.update(workflow_mode="first_frame_chain", guidance_mode="continuity",
                guidance_reference_image_ids=[], continuity_source_video_id=video["id"])
            call("update_chapter_video_segment_recipe", {"promptId": shared["id"], "recipe": continuity_recipe}, raw=True)
            before_continuity_frame = len(provider_log_entries(args.provider_log))
            try:
                complete(call("start_video_generation", {"project_id": project_id, "meta": meta(), "operation": {
                    "kind": "prompt_frames", "chapter_id": chapter_id, "options": {**video_options,
                        "target_segment": {"source_shot_id": "shot-2", "segment_index_in_shot": 1}}}}))
            except RunnerError as error:
                assert "首帧来源切换为独立生成" in str(error), error
            else:
                raise AssertionError("continuity must not generate an independent system frame")
            assert len(provider_log_entries(args.provider_log)) == before_continuity_frame
            report["checks"].append("continuity rejects system-frame generation before Provider I/O and directs the caller to independent mode")
            before_continuity = len(provider_log_entries(args.provider_log))
            complete(call("start_video_generation", {"project_id": project_id, "meta": meta(), "operation": {
                "kind": "prompt_videos", "chapter_id": chapter_id, "options": {**video_options,
                    "target_segment": {"source_shot_id": "shot-2", "segment_index_in_shot": 1}}}}))
            continuity_requests = [row["body"] for row in provider_log_entries(args.provider_log)[before_continuity:]
                                   if row["path"].endswith("/chat/completions")]
            assert len(continuity_requests) == 1, continuity_requests
            _,combined,_=fixture_prompt_parts(continuity_requests[0]["messages"])
            payload = json_task_payload(combined)
            assert payload["previous_steps"]["previous_completed_shot"]["generation_prompt"] == video["prompt"]
            assert payload["constraints"]["input_frame_usage"]["opening_source"] == "previous_completed_shot"
            report["checks"].append("a single targeted continuity segment receives the selected completed video's immutable generation prompt")

            shared = next(row for row in call("list_chapter_video_prompts", {"projectId": project_id, "chapterId": chapter_id}, raw=True) if row["id"] == shared["id"])
            edited_segments = copy.deepcopy(shared["metadata_json"]["segments"])
            edited_segments[2]["scene_summary"] = "作者手工修改：人物在机房停下，仔细观察纸条。"
            preserved_recipes = copy.deepcopy(shared["metadata_json"]["segment_recipes"][:2])
            edited_plan = call("update_chapter_video_segment_plan", {"promptId": shared["id"], "input": {"expected_updated_at": shared["updated_at"], "segments": edited_segments}}, raw=True)
            assert edited_plan["metadata_json"]["segments"] == edited_segments
            assert json.loads(edited_plan["visual_prompt"])["segments"] == edited_segments
            assert edited_plan["metadata_json"]["segment_recipes"][:2] == preserved_recipes
            no_change = call("update_chapter_video_segment_plan", {"promptId": shared["id"], "input": {
                "expected_updated_at": edited_plan["updated_at"], "segments": edited_segments,
            }}, raw=True)
            assert no_change == edited_plan
            call("update_chapter_video_segment_plan", {"promptId": shared["id"], "input": {
                "expected_updated_at": shared["updated_at"], "segments": edited_segments,
            }}, raw=True, failure="segment_plan_updated_at_conflict")
            changed_identity = copy.deepcopy(edited_segments)
            changed_identity[2]["segment_number"] += len(changed_identity)
            call("update_chapter_video_segment_plan", {"promptId": shared["id"], "input": {
                "expected_updated_at": edited_plan["updated_at"], "segments": changed_identity,
            }}, raw=True, failure="不可编辑")
            current = next(row for row in call("list_chapter_video_prompts", {
                "projectId": project_id, "chapterId": chapter_id,
            }, raw=True) if row["id"] == shared["id"])
            assert current == edited_plan
            report["checks"].append("manual edit updates both projections, is idempotent, and rejects stale or changed identity")
            resume_options = {key: value for key, value in video_options.items() if key not in ("segment_plan_prompt_id", "target_segment")}
            resume_options["workflow_mode"] = "shared_segment_plan"
            complete(call("start_video_generation", {"project_id": project_id, "meta": meta(), "operation": {"kind": "prompt_segment_plan", "chapter_id": chapter_id, "options": resume_options}}))
            shared = next(row for row in call("list_chapter_video_prompts", {"projectId": project_id, "chapterId": chapter_id}, raw=True) if row["id"] == shared["id"])
            segments = shared["metadata_json"]["segments"]
            assert segments == edited_segments
            assert shared["metadata_json"]["segment_recipes"][:2] == preserved_recipes
            report["checks"].append("manual segment edits persist and resume from metadata while preserving unrelated recipes and videos")

            exported = call("export_project_family_data", {"root_project_id": root_project_id, "include_derived_projects": True})
            imported = call("import_project_family_upload", {"file_name": exported["file_name"], "data_base64": exported["data_base64"]})
            new_root = next(row for row in imported if row["project_kind"] == "text")
            new_video_project = next(row for row in imported if row["project_kind"] == "video")
            reexport = call("export_project_family_data", {"root_project_id": new_root["id"], "include_derived_projects": True})

            def manifest(package):
                with zipfile.ZipFile(io.BytesIO(base64.b64decode(package["data_base64"]))) as archive:
                    return json.loads(archive.read("a4n-project-family.json"))

            original, remapped = manifest(exported), manifest(reexport)
            old_plan, new_plan = original["chapter_visual_plans"][0], remapped["chapter_visual_plans"][0]
            assert old_plan["id"] != new_plan["id"] and old_plan["plan_sha256"] != new_plan["plan_sha256"]
            image_map = {old["id"]: new["id"] for old, new in zip(original["generated_images"], remapped["generated_images"])}
            scene_map = {old["id"]: new["id"] for old, new in zip(original["text_core"]["scene_profiles"], remapped["text_core"]["scene_profiles"])}
            for old, new in zip(old_plan["plan_json"]["points"], new_plan["plan_json"]["points"]):
                assert new["image_id"] == image_map.get(old["image_id"])
                assert new["reference_image_ids"] == [image_map[value] for value in old["reference_image_ids"]]
            for old, new in zip(old_plan["plan_json"]["segments"], new_plan["plan_json"]["segments"]):
                for field, value in old["scene_binding"].items():
                    assert new["scene_binding"][field] == (value if field == "kind" else scene_map[value])
            new_script = remapped["chapter_shooting_scripts"][0]
            assert new_script["visual_plan_sha256"] == new_plan["plan_sha256"]
            assert new_script["script_json"]["visual_plan_source"]["plan_sha256"] == new_plan["plan_sha256"]
            new_video_plan = next(row for row in remapped["chapter_video_prompts"] if row["workflow_mode"] == "shared_segment_plan")
            assert json.loads(new_video_plan["visual_prompt"])["segments"] == new_video_plan["metadata_json"]["segments"]
            new_director_images = [point["image_id"] for point in new_video_plan["metadata_json"]["segments"][0]["director_constraints"]["keyframes"]]
            assert new_director_images == [image_map[image["id"]], image_map[generated["id"]], None]
            report["checks"].append("real ZIP export/import remaps images, scene IDs and downstream plan/script hashes")
            report["imported_project_id"] = new_root["id"]
            imported_rows = call("list_chapter_video_prompts", {"projectId": new_video_project["id"], "chapterId": new_script["source_chapter_id"]}, raw=True)
            assert next(row for row in imported_rows if row["workflow_mode"] == "shared_segment_plan")["metadata_json"]["stale_source_shot_ids"] == []
            imported_video = next(row for row in remapped["generated_videos"] if row["status"] == "completed")
            call("select_segment_video", {
                "projectId": new_video_project["id"], "chapterId": new_script["source_chapter_id"], "videoId": video["id"],
                "input": {"segment_plan_prompt_id": new_video_plan["id"], "target_segment": {"source_shot_id": "shot-1", "segment_index_in_shot": 1}},
            }, raw=True, destructive=True, failure="不属于当前规划片段")
            report["checks"].append("video adoption rejects another segment and another project without weakening source validation")
            selected = call("select_segment_video", {
                "projectId": new_video_project["id"], "chapterId": new_script["source_chapter_id"], "videoId": imported_video["id"],
                "input": {"segment_plan_prompt_id": new_video_plan["id"], "target_segment": {"source_shot_id": "shot-1", "segment_index_in_shot": 1}},
            }, raw=True, destructive=True)
            assert selected["id"] == imported_video["id"]
            report["imported_video_project_id"] = new_video_project["id"]
            report["checks"].append("imported videos remain adoptable with remapped segment and recipe fingerprints")

            timeline_scope = {"project_id": new_video_project["id"], "chapter_id": new_script["source_chapter_id"]}
            assembly_scope = {"projectId": timeline_scope["project_id"],
                "chapterId": timeline_scope["chapter_id"], "workflowMode": "mixed"}
            assert call("load_cached_assembled_chapter_video_preview", assembly_scope, raw=True) is None
            timeline = call("get_chapter_video_timeline", timeline_scope)
            assert call("get_chapter_video_timeline", timeline_scope) == timeline
            assert [item["kind"] for item in timeline["items"]] == ["native"] * 3
            native_ids = [item["id"] for item in timeline["items"]]
            before_draft = len(provider_log_entries(args.provider_log))
            insert_request = "补充林岚在旧站门框前短暂停步的反应镜头。"
            def start_insert_draft(revision):
                return call("start_video_generation", {"project_id": timeline_scope["project_id"], "meta": meta(),
                    "operation": {"kind": "prompt_inserted_segment", "chapter_id": timeline_scope["chapter_id"], "options": {
                        "timeline_id": timeline["id"], "expected_timeline_revision": revision,
                        "previous_item_id": native_ids[1], "next_item_id": native_ids[2],
                        "user_prompt": insert_request,
                        "style": "电影感", "prompt_output_language": "zh_cn",
                        "duration_secs": 6, "duration_secs_options": [6], "aspect_ratio": "16:9",
                        "reference_image_ids": [], "allow_without_visual_anchor": True,
                    }}})

            stale = start_insert_draft(timeline["revision"] + 1)
            try:
                complete(stale)
            except RunnerError as error:
                assert "timeline_revision_conflict" in str(error), error
            else:
                raise AssertionError("stale timeline revision must fail before draft generation")
            assert not call("list_workflow_runs", {**timeline_scope, "workflow_kind": "video_inserted_segment",
                "resumable_only": False, "limit": 10})
            assert len(provider_log_entries(args.provider_log)) == before_draft
            report["checks"].append("the video worker rejects a stale draft before binding a workflow or calling the model")

            configure("a4n-inserted-segment-correction")
            insert_draft = complete(start_insert_draft(timeline["revision"]))
            configure()
            assert insert_draft["result_ref"]["kind"] == "inserted_segment_draft"
            calls = [row["body"] for row in provider_log_entries(args.provider_log)[before_draft:]
                     if row["path"].endswith("/chat/completions")]
            assert len(calls) == 2
            assert json.dumps(calls[0]["messages"], ensure_ascii=False).count(insert_request) == 1
            feedback = json.loads(calls[1]["messages"][-1]["content"])
            assert feedback["attempt"] == 1 and "插入片段草稿 缺少 motion_prompt" in feedback["validation_error"], feedback
            report["checks"].append("the inserted-segment business validator requests exactly one correction before saving")
            assert call("get_chapter_video_timeline", timeline_scope) == timeline
            commit = {"timeline_id": timeline["id"], "expected_timeline_revision": timeline["revision"],
                      "workflow_run_id": int(insert_draft["result_ref"]["id"])}
            before_edits = len(provider_log_entries(args.provider_log))
            inserted = call("commit_inserted_segment_draft", commit)
            assert call("commit_inserted_segment_draft", commit) == inserted
            inserted_id = inserted["items"][2]["id"]
            assert inserted["items"][2]["kind"] == "inserted"
            assert [item["id"] for item in inserted["items"]] == [*native_ids[:2], inserted_id, native_ids[2]]
            preview_scope = {"projectId": timeline_scope["project_id"], "chapterId": timeline_scope["chapter_id"],
                "promptId": inserted["items"][2]["plan_prompt_id"], "configId": cli.model_config_ids["video"]}
            preview = call("preview_chapter_video_request", preview_scope, raw=True)
            assert preview["ready_step_count"] == 1 and preview["steps"][0]["request"]
            assert call("get_chapter_video_timeline", timeline_scope) == inserted
            move = {"timeline_id": timeline["id"], "timeline_item_id": inserted_id,
                    "expected_timeline_revision": timeline["revision"],
                    "previous_item_id": native_ids[-1], "next_item_id": None}
            call("move_inserted_segment", move, failure="timeline_revision_conflict")
            moved = call("move_inserted_segment", {**move, "expected_timeline_revision": inserted["revision"]})
            assert [item["id"] for item in moved["items"]] == [*native_ids, inserted_id]
            deleted = call("delete_inserted_segment", {"timeline_id": timeline["id"],
                "timeline_item_id": inserted_id, "expected_timeline_revision": moved["revision"]}, destructive=True)
            assert [item["id"] for item in deleted["items"]] == native_ids
            assert call("get_chapter_video_timeline", timeline_scope) == deleted
            call("preview_chapter_video_request", preview_scope, raw=True, failure="不是当前活动项")
            call("commit_inserted_segment_draft", commit, failure="inserted_segment_already_deleted")
            assert len(provider_log_entries(args.provider_log)) == before_edits
            report["checks"].append("the video worker reconciles native items, keeps generation as a draft, commits once, rejects stale edits, and moves and deletes the inserted item without changing the native plan")

            before_assembly = len(provider_log_entries(args.provider_log))
            playback = call("load_video_playback_data", {"videoId": selected["id"]}, raw=True)

            def upload_insert(after_video_id, *, failure=None):
                return call("upload_assembly_insert_video", {**assembly_scope, "input": {
                    "file_name": "bridge.mp4", "mime_type": playback["mime_type"],
                    "data_base64": playback["data_base64"], "insert_after_video_id": after_video_id,
                }}, raw=True, failure=failure)

            bridge = upload_insert(selected["id"])
            assert bridge["status"] == "completed" and bridge["video_type"] == "assembly_insert", bridge
            assert bridge["metadata_json"]["assembly_insert"]["insert_after_shot_number"] == 1
            preview = call("assemble_chapter_videos", assembly_scope, raw=True)
            clip_ids = [selected["id"], bridge["id"]]
            assert [clip["video_id"] for clip in preview["clips"]] == clip_ids, preview["clips"]
            assert abs(preview["duration_secs"] - selected["duration_secs"] - bridge["duration_secs"]) < 0.0001, preview
            assert preview["cached"] is False and base64.b64decode(preview["data_base64"])
            cached = call("load_cached_assembled_chapter_video_preview", assembly_scope, raw=True)
            assert cached["cached"] is True and cached["data_base64"] == preview["data_base64"]
            assert cached["duration_secs"] == preview["duration_secs"], cached
            report["checks"].append("mixed assembly uses the adopted timeline video and local bridge in order and reloads the real cached output")

            pushed = call("push_assembled_chapter_video", {**assembly_scope, "input": {}}, raw=True)
            assert pushed["source_video_ids"] == clip_ids and pushed["status"] == "pending", pushed
            push_id = {"videoId": pushed["video"]["id"]}
            accepted = call("update_assembly_push_status", {**push_id, "input": {"action": "accept"}},
                raw=True, destructive=True)
            assert accepted["metadata_json"]["assembly_push"]["status"] == "accepted"
            call("update_assembly_push_status", {**push_id, "input": {"action": "accept"}},
                raw=True, destructive=True, failure="只有待处理推送可以同意")
            undone = call("update_assembly_push_status", {**push_id, "input": {"action": "undo"}},
                raw=True, destructive=True)
            assert undone["metadata_json"]["assembly_push"]["status"] == "pending"
            report["checks"].append("the Video Record Worker accepts and undoes the latest push and rejects a second acceptance")
            upload_insert(None, failure="不能再向已推送列表开头插入")
            upload_insert(selected["id"], failure="不能在已推送成片片段中间插入")
            upload_insert(video["id"], failure="不在当前成片片段中")
            chapter_videos = {"projectId": timeline_scope["project_id"], "chapterId": timeline_scope["chapter_id"]}
            rows = call("list_videos_by_chapter", chapter_videos, raw=True)
            assert {row["id"] for row in rows} == {*clip_ids, pushed["video"]["id"]}, rows
            tail = upload_insert(bridge["id"])
            assert tail["status"] == "completed"
            assert call("load_cached_assembled_chapter_video_preview", assembly_scope, raw=True) is None
            preview = call("assemble_chapter_videos", assembly_scope, raw=True)
            assert [clip["video_id"] for clip in preview["clips"]] == [*clip_ids, tail["id"]], preview["clips"]
            assert len(provider_log_entries(args.provider_log)) == before_assembly
            report["checks"].append("pushed clips protect the prefix, rejected uploads create no records, and a bridge after the prefix invalidates the cache")

            push_scope = {"pushVideoId": pushed["video"]["id"]}
            delete_range = {"operation": "delete", "start_secs": 1, "end_secs": 2}
            call("apply_assembly_postprocess_edit", {**push_scope,
                "input": {**delete_range, "source_video_id": selected["id"]}},
                raw=True, destructive=True, failure="不接受来源视频")
            edited = call("apply_assembly_postprocess_edit", {**push_scope, "input": delete_range},
                raw=True, destructive=True)
            assert edited["status"] == "completed" and edited["source_video_id"] == pushed["video"]["id"]
            inserted_edit = call("apply_assembly_postprocess_edit", {**push_scope, "input": {
                "operation": "insert", "at_secs": 1, "source_video_id": selected["id"],
            }}, raw=True, destructive=True)
            assert inserted_edit["status"] == "completed" and inserted_edit["source_video_id"] == edited["id"]
            assert inserted_edit["metadata_json"]["postprocess_edit"]["source_video_id"] == selected["id"]
            assert base64.b64decode(call("load_video_playback_data", {"videoId": inserted_edit["id"]},
                raw=True)["data_base64"])
            assert len(provider_log_entries(args.provider_log)) == before_assembly
            report["checks"].append("postprocess validates sources, then renders edits against the newest completed version without model calls")

            def revise_shot(prompt):
                nonlocal draft, confirmed
                revised = copy.deepcopy(confirmed["plan"])
                revised["segments"][2]["prompt"] = prompt
                revised["segments"][2]["use_end_point_image"] = True
                next(point for point in revised["points"] if point["id"] == "end")["image_id"] = image["id"]
                draft = call("save_chapter_visual_plan_draft", {**resource, "authoring_mode": "manual", "record_id": None, "expected_revision": None, "plan": revised})
                outcome = call("confirm_chapter_visual_plan", record_input(), destructive=True)
                confirmed = outcome["visual_plan"]
                assert outcome["shooting_script_sync"]["stale_shot_ids"] == ["shot-3"], outcome
                return call("get_chapter_shooting_script", resource)

            baseline_script = copy.deepcopy(script)
            baseline_segments = copy.deepcopy(segments)
            if not os.environ.get("A4N_DATA_DIR"):
                raise RunnerError("Media-byte regression requires A4N_DATA_DIR for the local test Host")
            media_root = Path(os.environ["A4N_DATA_DIR"]).resolve()
            video_path = (media_root / video["file_path"]).resolve()
            assert video_path.is_relative_to(media_root), "test video must belong to the isolated data directory"
            baseline_video_bytes = hashlib.sha256(video_path.read_bytes()).hexdigest()
            script = revise_shot("林岚进入机房后俯身检查柜台上的纸条。")
            browser_fixture["manual"] = {"before": copy.deepcopy(script), "plan": copy.deepcopy(confirmed)}
            assert script["record"]["id"] == baseline_script["record"]["id"]
            assert script["script"]["scenes"][:2] == baseline_script["script"]["scenes"][:2]
            rows = call("list_chapter_video_prompts", {"projectId": project_id, "chapterId": chapter_id}, raw=True)
            assert next(row for row in rows if row["id"] == shared["id"])["metadata_json"]["stale_source_shot_ids"] == ["shot-3"]
            revised = copy.deepcopy(script["script"])
            revised["scenes"][2]["shots"][0]["composition"] = "作者手动调整：人物位于画面右侧，纸条位于左侧。"
            manual = call("edit_chapter_shooting_script", {**resource, "record_id": script["record"]["id"], "expected_revision": script["record"]["revision"], "script": revised, "rebind_shot_ids": ["shot-3"]})["shooting_script"]
            assert manual["plan_sync"]["stale_shot_ids"] == []
            browser_fixture["manual"]["after"] = copy.deepcopy(manual)
            assert manual["script"]["scenes"][:2] == baseline_script["script"]["scenes"][:2]
            call("edit_chapter_shooting_script", {**resource, "record_id": script["record"]["id"], "expected_revision": script["record"]["revision"], "script": revised, "rebind_shot_ids": ["shot-3"]}, failure="revision")
            report["checks"].append("director confirmation and manual rebinding invalidate only shot-3 and reject revision conflicts")

            script = revise_shot("林岚发现纸条后缓缓起身，回头看向通道。")
            browser_fixture["ai"] = {"before": copy.deepcopy(script), "plan": copy.deepcopy(confirmed)}
            before_local = len(provider_log_entries(args.provider_log))
            script = shooting({**resource, "visual_plan_id": confirmed["record"]["id"], "shot_ids": ["shot-3"]})
            assert script["plan_sync"]["stale_shot_ids"] == []
            browser_fixture["ai"]["after"] = copy.deepcopy(script)
            secure_json(args.report.parent / "browser-fixture.json", browser_fixture)
            assert script["script"]["scenes"][:2] == baseline_script["script"]["scenes"][:2]
            design_requests = [row for row in provider_log_entries(args.provider_log)[before_local:]
                if "只设计 narrative_unit_index=" in json.dumps(row.get("body", {}), ensure_ascii=False)]
            assert len(design_requests) == 1 and "target_shot_id=shot-3" in json.dumps(design_requests[0], ensure_ascii=False), design_requests
            call("start_chapter_shooting_script_generation", {**resource, "visual_plan_id": confirmed["record"]["id"], "shot_ids": ["unknown-shot"], "mode": "full", "meta": meta()}, failure="镜头 ID")
            call("start_chapter_shooting_script_generation", {**resource, "visual_plan_id": confirmed["record"]["id"], "shot_ids": ["shot-3"], "mode": "next_scene", "meta": meta()}, failure="局部镜头更新")
            planning_options = {key: value for key, value in video_options.items() if key not in ("segment_plan_prompt_id", "target_segment")}
            planning_options.update(workflow_mode="shared_segment_plan", target_narrative_unit_index=script["script"]["scenes"][2]["narrative_unit_index"], regenerate_existing=False)
            complete(call("start_video_generation", {"project_id": project_id, "meta": meta(), "operation": {"kind": "prompt_segment_plan", "chapter_id": chapter_id, "options": planning_options}}))
            rows = call("list_chapter_video_prompts", {"projectId": project_id, "chapterId": chapter_id}, raw=True)
            updated_plan = next(row for row in rows if row["workflow_mode"] == "shared_segment_plan")
            assert updated_plan["id"] == shared["id"]
            assert updated_plan["metadata_json"]["segments"][:2] == baseline_segments[:2]
            assert updated_plan["metadata_json"]["stale_source_shot_ids"] == []
            assert any(row["id"] == final_prompt["id"] for row in rows)
            assert any(row["id"] == video["id"] and row["status"] == "completed" for row in call("list_videos_by_chapter", {"projectId": project_id, "chapterId": chapter_id}, raw=True))
            assert hashlib.sha256(video_path.read_bytes()).hexdigest() == baseline_video_bytes
            report["checks"].append("AI updates one shooting shot and its segment plan; untouched plans, prompts and video bytes survive")

            boundary_recipe = copy.deepcopy(updated_plan["metadata_json"]["segment_recipes"][2])
            boundary_recipe.update(workflow_mode="boundary_frames", guidance_mode="system_frames",
                guidance_reference_image_ids=[], continuity_source_video_id=None, reference_media=None)
            call("update_chapter_video_segment_recipe", {"promptId": updated_plan["id"], "recipe": boundary_recipe}, raw=True)
            frame_options = {**video_options, "workflow_mode": "boundary_frames", "segment_plan_prompt_id": updated_plan["id"],
                "target_segment": {"source_shot_id": "shot-3", "segment_index_in_shot": 1}, "prompt_batch_size": 1,
                "duration_secs": boundary_recipe["duration_secs"], "duration_secs_options": boundary_recipe["duration_secs_options"],
                "style": boundary_recipe["style"], "reference_image_ids": boundary_recipe["reference_image_ids"],
                "video_library_image_ids": boundary_recipe["video_library_image_ids"], "regenerate_existing": False}

            def boundary_rows():
                return sorted((row for row in call("list_chapter_video_prompts", {"projectId": project_id, "chapterId": chapter_id}, raw=True)
                    if row["prompt_type"] == "frame_prompt" and row["workflow_mode"] == "boundary_frames"
                    and row["metadata_json"]["video_execution_identity"]["source_shot_id"] == "shot-3"), key=lambda row: row["shot_number"])

            first_saved = None
            first_image_id = None
            boundary_operation = {"kind": "prompt_frames", "chapter_id": chapter_id, "options": frame_options}
            for expected_numbers in ([1], [1, 2]):
                before_frames = len(provider_log_entries(args.provider_log))
                complete(call("start_video_generation", {"project_id": project_id, "meta": meta(), "operation": {
                    "kind": "prompt_frames", "chapter_id": chapter_id, "options": frame_options}}))
                frames = boundary_rows()
                assert [row["shot_number"] for row in frames] == expected_numbers, {
                    "expected": expected_numbers, "actual": [row["shot_number"] for row in frames]}
                model_calls = [row for row in provider_log_entries(args.provider_log)[before_frames:]
                    if row["path"].endswith("/chat/completions")]
                assert len(model_calls) == 1, model_calls
                if first_saved is None:
                    start = frames[0]
                    frame_request = {"prompt": start["visual_prompt"], "negative_prompt": start["negative_prompt"],
                        "image_type": "video_frame", "chapter_id": chapter_id, "aspect_ratio": start["aspect_ratio"],
                        "config_id": cli.model_config_ids["image"], "reference_image_ids": start["reference_image_ids_json"],
                        "metadata_json": {"generation_context": {"source": "video_boundary_frame_prompt", "prompt_id": start["id"],
                            "shot_number": 1, "source_content_sha256": start["metadata_json"]["source"]["content_sha256"]},
                            "prompt_snapshot": {"visual_prompt": start["visual_prompt"], "motion_prompt": start["motion_prompt"],
                                "negative_prompt": start["negative_prompt"], "duration_secs": start["duration_secs"],
                                "aspect_ratio": start["aspect_ratio"], "reference_image_ids": start["reference_image_ids_json"]}}}
                    complete(call("start_image_generation", {"project_id": project_id, "meta": meta(),
                        "operation": {"kind": "batch", "requests": [frame_request]}}))
                    first_image_id = next(row["id"] for row in call("list_images_by_project", {"project_id": project_id})
                        if (row.get("metadata_json") or {}).get("generation_context", {}).get("prompt_id") == start["id"])
                    first_saved = boundary_rows()[0]
                else:
                    assert frames[0] == first_saved, {"changed_fields": [key for key in frames[0] if frames[0][key] != first_saved[key]]}
                    assert frames[1]["reference_image_ids_json"][0] == first_image_id
                    _, combined, _ = fixture_prompt_parts(model_calls[0]["body"]["messages"])
                    first_slot = json_task_payload(combined)["constraints"]["reference_slots"][0]
                    assert first_slot["role"] == "previous_boundary_frame" and first_slot["slot_index"] == 1, first_slot
            report["checks"].append("the saved first frame image becomes the tail prompt's first reference and the first prompt version is preserved")

            before_reuse = len(provider_log_entries(args.provider_log))
            complete(call("start_video_generation", {"project_id": project_id, "meta": meta(), "operation": boundary_operation}))
            assert boundary_rows() == frames and len(provider_log_entries(args.provider_log)) == before_reuse
            report["checks"].append("reusing the entire boundary frame pair succeeds with identical records and no further model calls")

            before_final = len(provider_log_entries(args.provider_log))
            complete(call("start_video_generation", {"project_id": project_id, "meta": meta(),
                "operation": {**boundary_operation, "kind": "prompt_videos"}}))
            final_calls = provider_log_entries(args.provider_log)[before_final:]
            assert len(final_calls) == 1 and final_calls[0]["path"].endswith("/chat/completions")
            _, combined, _ = fixture_prompt_parts(final_calls[0]["body"]["messages"])
            payload = json_task_payload(combined)
            assert payload["task"]["name"] == "chapter_video_prompt"
            assert payload["input_frames"]["start_frame"]["frame_number"] == 3
            assert payload["input_frames"]["end_frame"]["frame_number"] == 4
            final_boundary = next(row for row in call("list_chapter_video_prompts", {
                "projectId": project_id, "chapterId": chapter_id,
            }, raw=True) if row["prompt_type"] == "video_prompt"
                and row["workflow_mode"] == "boundary_frames" and row["shot_number"] == 3)
            assert final_boundary["metadata_json"]["start_boundary_frame"]["frame_number"] == 3
            assert final_boundary["metadata_json"]["end_boundary_frame"]["frame_number"] == 4
            report["checks"].append("the final boundary prompt uses both persisted frames of the target segment")

            deletion_chapter = data(checked(cli, ["chapter", "import", "--number", "2", "--title", "删除场景后的续写", "--content", chapter["content"]], "deletion chapter")[0], "deletion chapter")
            deletion_project = call("create_derived_project", {
                "root_project_id": root_project_id, "derived_kind": "video",
                "title": "导演时间线 V3 删除场景续写视频",
                "description": "Video project snapshot includes the deletion chapter.",
                "start_chapter": 1, "end_chapter": 2,
            })
            deletion_resource = {"project_id": deletion_project["id"], "source_chapter_id": deletion_chapter["id"]}
            deletion_plan = copy.deepcopy(confirmed["plan"])
            for segment in deletion_plan["segments"]:
                segment["use_end_point_image"] = False
            for point in deletion_plan["points"]:
                point["image_id"] = None
                point["reference_image_ids"] = []
            deletion_draft = call("save_chapter_visual_plan_draft", {**deletion_resource, "authoring_mode": "manual", "record_id": None, "expected_revision": None, "plan": deletion_plan})
            deletion_confirmed = call("confirm_chapter_visual_plan", {**deletion_resource, "record_id": deletion_draft["record"]["id"], "expected_revision": deletion_draft["record"]["revision"]}, destructive=True)["visual_plan"]
            deletion_input = {**deletion_resource, "visual_plan_id": deletion_confirmed["record"]["id"]}
            shooting(deletion_input, "next_scene")
            deletion_progress = shooting(deletion_input, "next_scene")
            assert deletion_progress["completed_unit_count"] == 2
            without_second = copy.deepcopy(deletion_progress["script"])
            without_second["scenes"].pop()
            without_second["scenes"][0]["title"] = "删除另一场景后仍保留的作者标题"
            without_second["scenes"][0]["transition_contracts"] = [transition for transition in without_second["scenes"][0]["transition_contracts"] if transition["to_narrative_unit_index"] != 2]
            call("edit_chapter_shooting_script_progress", {**deletion_resource, "workflow_run_id": deletion_progress["workflow_run_id"], "expected_script": deletion_progress["script"], "script": without_second})
            finished = shooting(deletion_input, "next_scene")
            assert finished["record"]["id"] > 0
            assert [scene["narrative_unit_index"] for scene in finished["script"]["scenes"]] == [1, 3]
            assert finished["script"]["scenes"][0] == without_second["scenes"][0]
            assert call("get_chapter_shooting_script", deletion_resource)["script"] == finished["script"]
            report["checks"].append("deleted completed scenes stay deleted on next-unit completion and the generation cursor remains accurate")

            duration_plan = next(row for row in call("list_chapter_video_prompts", {"projectId": project_id, "chapterId": chapter_id}, raw=True) if row["id"] == updated_plan["id"])
            duration_recipe = copy.deepcopy(duration_plan["metadata_json"]["segment_recipes"][1])
            original_segments = copy.deepcopy(duration_plan["metadata_json"]["segments"])
            assert duration_recipe["duration_secs"] == original_segments[1]["duration_secs"] == 4
            duration_recipe.update(duration_secs=61, duration_secs_options=[61], adopted_video_id=None)
            call("update_chapter_video_segment_recipe", {"promptId": duration_plan["id"], "recipe": duration_recipe}, raw=True, failure="生成时长必须在 1 到 60 秒之间")
            duration_recipe.update(duration_secs=6, duration_secs_options=[6])
            saved_recipes = call("update_chapter_video_segment_recipe", {"promptId": duration_plan["id"], "recipe": duration_recipe}, raw=True)
            assert saved_recipes[1]["duration_secs"] == 6 and saved_recipes[1]["duration_secs_options"] == [6]
            duration_plan = next(row for row in call("list_chapter_video_prompts", {"projectId": project_id, "chapterId": chapter_id}, raw=True) if row["id"] == duration_plan["id"])
            assert duration_plan["metadata_json"]["segments"] == original_segments
            before_duration = len(provider_log_entries(args.provider_log))
            complete(call("start_video_generation", {"project_id": project_id, "meta": meta(), "operation": {
                "kind": "prompt_videos", "chapter_id": chapter_id, "options": {**video_options,
                    "segment_plan_prompt_id": duration_plan["id"], "duration_secs": 4, "duration_secs_options": [4],
                    "target_segment": {"source_shot_id": "shot-2", "segment_index_in_shot": 1}}}}))
            duration_requests = [row["body"] for row in provider_log_entries(args.provider_log)[before_duration:] if row["path"].endswith("/chat/completions")]
            assert len(duration_requests) == 1, duration_requests
            _, combined, _ = fixture_prompt_parts(duration_requests[0]["messages"])
            duration_payload = json_task_payload(combined)
            assert duration_payload["constraints"]["selected_duration_secs"] == 6
            assert duration_payload["current_segment"]["duration_secs"] == 6
            rows = call("list_chapter_video_prompts", {"projectId": project_id, "chapterId": chapter_id}, raw=True)
            duration_prompt = next(row for row in rows if row["prompt_type"] == "video_prompt" and row["shot_number"] == 2 and row["duration_secs"] == 6)
            complete(call("start_video_generation", {"project_id": project_id, "meta": meta(), "operation": {
                "kind": "chapter", "chapter_id": chapter_id, "prompt_id": duration_prompt["id"], "config_id": cli.model_config_ids["video"]}}))
            duration_video = next(row for row in call("list_videos_by_chapter", {"projectId": project_id, "chapterId": chapter_id}, raw=True) if row["id"] != video["id"])
            video_deadline = time.monotonic() + 60
            while time.monotonic() < video_deadline:
                duration_video = call("poll_video_job", {"videoId": duration_video["id"]}, raw=True)
                if duration_video["status"] == "completed":
                    break
                assert duration_video["status"] not in ("failed", "cancelled"), duration_video
                time.sleep(0.2)
            assert duration_video["status"] == "completed" and duration_video["duration_secs"] == 6
            video_requests = [row["body"] for row in provider_log_entries(args.provider_log)[before_duration:] if row["path"].endswith("/videos/generations")]
            assert len(video_requests) == 1 and video_requests[0]["duration_secs"] == 6, video_requests
            report["checks"].append("duration saved before prompts overrides stale request options, preserves the director plan and reaches the final prompt and actual video request")

            independent_frames = {}
            independent_images = {}
            independent_videos = {}
            for number in (1, 2):
                if number == 2:
                    configure("a4n-custom-structured-frame")
                    output_name = "chapter_video_first_frame_prompts"
                    output_definition, output_version = project_definition(output_name)
                    custom_contract = {
                        "schema": {"type": "object", "required": ["画面", "评注"], "additionalProperties": False, "properties": {
                            "画面": {"type": "array", "minItems": 1, "items": {"type": "object", "required": ["title", "scene_summary", "画面提示词", "blocking_state", "lighting_state", "negative_prompt"], "properties": {
                                "title": {"type": "string"}, "scene_summary": {"type": "string"}, "画面提示词": {"type": "string"},
                                "blocking_state": {"type": "object"}, "lighting_state": {"type": "object"}, "negative_prompt": {"type": "string"}}, "additionalProperties": False}},
                            "评注": {"type": "object", "required": ["张力", "用途"], "properties": {"张力": {"type": "integer", "minimum": 1}, "用途": {"type": "string"}}, "additionalProperties": False}}},
                        "projection": {"kind": "object", "fields": {"frames": {"kind": "array", "path": "/画面", "item": {"kind": "object", "fields": {
                            field: {"kind": "path", "path": "/" + ("画面提示词" if field == "frame_prompt" else field)}
                            for field in ["title", "scene_summary", "frame_prompt", "blocking_state", "lighting_state", "negative_prompt"]}}}}},
                    }
                    output_definition["output_contract"] = custom_contract
                    save_definition(output_name, output_definition, output_version)
                    reloaded_definition, output_version = project_definition(output_name)
                    assert reloaded_definition == output_definition
                    invalid_definition = copy.deepcopy(output_definition)
                    invalid_definition["output_contract"]["schema"]["properties"]["评注"] = {"$ref": "https://example.invalid/schema"}
                    save_definition(output_name, invalid_definition, output_version, failure="创作字段不支持外部或递归 Schema 引用")
                    assert project_definition(output_name)[0] == output_definition
                current_plan = next(row for row in call("list_chapter_video_prompts", {"projectId": project_id, "chapterId": chapter_id}, raw=True) if row["id"] == duration_plan["id"])
                independent = copy.deepcopy(current_plan["metadata_json"]["segment_recipes"][number - 1])
                independent.update(workflow_mode="first_frame_chain", guidance_mode="system_frames", guidance_reference_image_ids=[],
                    continuity_source_video_id=None, reference_image_ids=[], video_library_image_ids=[], adopted_video_id=None)
                call("update_chapter_video_segment_recipe", {"promptId": current_plan["id"], "recipe": independent}, raw=True)
                own_options = {**video_options, "workflow_mode": "first_frame_chain", "segment_plan_prompt_id": current_plan["id"],
                    "target_segment": {"source_shot_id": f"shot-{number}", "segment_index_in_shot": 1}, "prompt_batch_size": 1}
                before_own = len(provider_log_entries(args.provider_log))
                complete(call("start_video_generation", {"project_id": project_id, "meta": meta(), "operation": {
                    "kind": "prompt_frames", "chapter_id": chapter_id, "options": own_options}}))
                own_requests = [row["body"] for row in provider_log_entries(args.provider_log)[before_own:] if row["path"].endswith("/chat/completions")]
                assert len(own_requests) == (2 if number == 2 else 1)
                _, combined, _ = fixture_prompt_parts(own_requests[0]["messages"])
                frame_payload = json_task_payload(combined)
                assert frame_payload["previous_steps"]["chapter_video_segment_plan"]["segments"][0]["source_shot_id"] == f"shot-{number}"
                assert frame_payload["constraints"]["reference_slots"] == []
                assert "reference_slots 为空" in frame_payload["constraints"]["reference_slot_order_rule"]
                if number == 2:
                    assert own_requests[1]["messages"][:len(own_requests[0]["messages"])] == own_requests[0]["messages"]
                    correction = json.loads(own_requests[1]["messages"][-1]["content"])
                    assert correction["kind"] == "model_output_correction"
                    assert "视频帧提示词 frame_prompt 引用了不存在的参考图 1" in json.dumps(correction, ensure_ascii=False)
                    _, _, output_contracts = fixture_prompt_parts(own_requests[0]["messages"])
                    assert output_contracts[0]["schema"] == custom_contract["schema"]
                    custom_output = next(item for item in content_documents(output_name) if item["document"]["data"].get("评注", {}).get("张力") == 3)
                    model_output = custom_output["document"]["data"]
                    assert "画面提示词" in model_output["画面"][0]
                    assert "参考图 1" not in model_output["画面"][0]["画面提示词"]
                    details = call("get_workflow_run_detail", {"workflow_run_id": custom_output["workflow_run_id"], "include_generation_runs": False})
                    saved_custom = next(row for row in details["checkpoints"] if (row.get("artifacts_json") or {}).get("custom_output"))
                    record = saved_custom["artifacts_json"]["custom_output"]
                    assert record["model_output"] == model_output
                    assert "frames" in record["business_output"]
                    assert json.loads(saved_custom["checkpoint_json"]["response_content"]) == record["business_output"]
                    context_definition = {**copy.deepcopy(output_definition), "imports": [], "output_contract": None,
                        "regions": [{"id": "saved-output", "title": "上游评注", "kind": "reference", "enabled": True, "content": "{{ creative_note | json_encode() }}"}],
                        "messages": [{"id": "reference", "role": "user", "source": {"kind": "regions", "region_ids": ["saved-output"]}}],
                        "bindings": [{"variable": "creative_note", "producer": output_name, "field_id": None, "required": True,
                            "document_id": custom_output["id"], "chapter_id": None}]}
                    later_context = call("prompt_preview_request", {"name": output_name, "definition": context_definition,
                        "project_id": project_id, "variables": {}, "input": "", "output_name": None})
                    assert "供后续上下文读取" in json.dumps(later_context["request"], ensure_ascii=False), later_context["request"]["messages"]
                    field_id = custom_output["document"]["schema"]["definition"]["schema"]["properties"]["评注"]["properties"]["用途"]["x-a4n-field-id"]
                    context_definition["bindings"][0]["field_id"] = field_id
                    context_definition["regions"][0]["content"] = "{{ creative_note }}"
                    selected_output = call("prompt_preview_request", {"name": output_name, "definition": context_definition,
                        "project_id": project_id, "variables": {}, "input": "", "output_name": None})
                    assert any(message["content"].endswith("供后续上下文读取") for message in selected_output["request"]["messages"])
                    assert len([row for row in provider_log_entries(args.provider_log)[before_own:] if row["path"].endswith("/chat/completions")]) == 2
                    inherit_definition(output_name)
                    assert project_definition(output_name)[0]["output_contract"] is None
                    configure()
                own_rows = call("list_chapter_video_prompts", {"projectId": project_id, "chapterId": chapter_id}, raw=True)
                own_frames = [row for row in own_rows if row["prompt_type"] == "first_frame_prompt"
                    and row["metadata_json"]["video_execution_identity"]["source_shot_id"] == f"shot-{number}"]
                assert len(own_frames) == 1
                own_frame = own_frames[0]
                assert own_frame["shot_number"] == 1 and own_frame["metadata_json"]["first_frame"]["segment_numbers"] == [number]
                assert "参考图 1" not in own_frame["visual_prompt"] + own_frame["negative_prompt"]
                independent_frames[number] = own_frame
                frame_request = {"prompt": own_frame["visual_prompt"], "negative_prompt": own_frame["negative_prompt"],
                    "image_type": "video_start_frame", "chapter_id": chapter_id, "aspect_ratio": own_frame["aspect_ratio"],
                    "config_id": cli.model_config_ids["image"], "reference_image_ids": [],
                    "metadata_json": {"generation_context": {"source": "video_first_frame_prompt", "prompt_id": own_frame["id"],
                        "shot_number": 1, "source_content_sha256": own_frame["metadata_json"]["source"]["content_sha256"]},
                        "prompt_snapshot": {"visual_prompt": own_frame["visual_prompt"], "motion_prompt": own_frame["motion_prompt"],
                            "negative_prompt": own_frame["negative_prompt"], "duration_secs": own_frame["duration_secs"],
                            "aspect_ratio": own_frame["aspect_ratio"], "reference_image_ids": []}}}
                complete(call("start_image_generation", {"project_id": project_id, "meta": meta(), "operation": {"kind": "batch", "requests": [frame_request]}}))
                own_image = next(row for row in call("list_images_by_project", {"project_id": project_id})
                    if (row.get("metadata_json") or {}).get("generation_context", {}).get("prompt_id") == own_frame["id"])
                independent_images[number] = own_image["id"]
                before_final = len(provider_log_entries(args.provider_log))
                complete(call("start_video_generation", {"project_id": project_id, "meta": meta(), "operation": {
                    "kind": "prompt_videos", "chapter_id": chapter_id, "options": own_options}}))
                final_requests = [row["body"] for row in provider_log_entries(args.provider_log)[before_final:] if row["path"].endswith("/chat/completions")]
                assert len(final_requests) == 1
                _, combined, _ = fixture_prompt_parts(final_requests[0]["messages"])
                own_payload = json_task_payload(combined)
                assert own_payload["input_frames"]["start_frame"]["segment_numbers"] == [number]
                assert own_payload["constraints"]["input_frame_usage"]["opening_source"] == "input_frames.start_frame"
                assert own_payload["previous_steps"]["previous_completed_shot"] is None
                own_final = max((row for row in call("list_chapter_video_prompts", {"projectId": project_id, "chapterId": chapter_id}, raw=True)
                    if row["prompt_type"] == "video_prompt" and row["workflow_mode"] == "first_frame_chain" and row["shot_number"] == number), key=lambda row: row["id"])
                assert own_final["metadata_json"]["start_first_frame"]["segment_numbers"] == [number]
                complete(call("start_video_generation", {"project_id": project_id, "meta": meta(), "operation": {
                    "kind": "chapter", "chapter_id": chapter_id, "prompt_id": own_final["id"], "config_id": cli.model_config_ids["video"]}}))
                own_video = next(row for row in call("list_videos_by_chapter", {"projectId": project_id, "chapterId": chapter_id}, raw=True)
                    if (row.get("metadata_json") or {}).get("prompt_id") == own_final["id"])
                assert own_video["metadata_json"]["start_frame_image_id"] == own_image["id"]
                video_deadline = time.monotonic() + 60
                while time.monotonic() < video_deadline:
                    own_video = call("poll_video_job", {"videoId": own_video["id"]}, raw=True)
                    if own_video["status"] == "completed":
                        break
                    assert own_video["status"] not in ("failed", "cancelled"), own_video
                    time.sleep(0.2)
                assert own_video["status"] == "completed"
                independent_videos[number] = own_video["id"]
                wire_videos = [row["body"] for row in provider_log_entries(args.provider_log)[before_final:] if row["path"].endswith("/videos/generations")]
                assert len(wire_videos) == 1 and wire_videos[0]["image"]["url"]
                call("select_segment_video", {"projectId": project_id, "chapterId": chapter_id, "videoId": own_video["id"],
                    "input": {"segment_plan_prompt_id": current_plan["id"], "target_segment": own_options["target_segment"]}}, raw=True, destructive=True)
            preserved_rows = call("list_chapter_video_prompts", {"projectId": project_id, "chapterId": chapter_id}, raw=True)
            assert next(row for row in preserved_rows if row["id"] == independent_frames[1]["id"]) == independent_frames[1]
            preserved_plan = next(row for row in preserved_rows if row["id"] == duration_plan["id"])
            assert preserved_plan["metadata_json"]["segment_recipes"][0]["adopted_video_id"] == independent_videos[1]
            assert independent_images[1] != independent_images[2]
            report["checks"].append("unbound first-frame references are rejected, exactly one correction preserves the original source request, and only the validated corrected frame is persisted")
            report["checks"].append("custom schemas and nested array mappings survive save/reload, drive provider requests and corrections, preserve complete custom results in checkpoints and project context, preview mappings without a model call and reset cleanly")
            report["checks"].append("segment 2 independently generates its own first prompt, image, final prompt and video after segment 1 is adopted; no previous tail is required or rebound and earlier work is preserved")
            storyboard_recipe = copy.deepcopy(preserved_plan["metadata_json"]["segment_recipes"][2])
            storyboard_recipe.update(workflow_mode="storyboard", guidance_mode="none",
                guidance_reference_image_ids=[], continuity_source_video_id=None,
                reference_media=None, adopted_video_id=None)
            call("update_chapter_video_segment_recipe", {
                "promptId": preserved_plan["id"], "recipe": storyboard_recipe,
            }, raw=True)
            storyboard_operation = {"kind": "prompt_frames", "chapter_id": chapter_id, "options": {
                **video_options, "workflow_mode": "storyboard", "segment_plan_prompt_id": preserved_plan["id"],
                "target_segment": {"source_shot_id": "shot-3", "segment_index_in_shot": 1},
            }}
            storyboard = complete(call("start_video_generation", {
                "project_id": project_id, "meta": meta(), "operation": storyboard_operation,
            }))
            before_reuse = len(provider_log_entries(args.provider_log))
            reused = complete(call("start_video_generation", {
                "project_id": project_id, "meta": meta(), "operation": storyboard_operation,
            }))
            assert reused["result_ref"] == storyboard["result_ref"]
            assert len(provider_log_entries(args.provider_log)) == before_reuse
            report["checks"].append("repeating a storyboard frame request reuses the published row without another model call or a new revision")
            configure("a4n-storyboard-panel-correction")
            before_repair = len(provider_log_entries(args.provider_log))
            complete(call("start_video_generation", {
                "project_id": project_id,
                "meta": meta(),
                "operation": {**storyboard_operation, "options": {
                    **storyboard_operation["options"], "regenerate_existing": True,
                }},
            }))
            repair_requests = [row["body"] for row in provider_log_entries(args.provider_log)[before_repair:]
                               if row["path"].endswith("/chat/completions")]
            assert len(repair_requests) == 2, len(repair_requests)
            assert repair_requests[1]["messages"][:-1] == repair_requests[0]["messages"]
            assert "panel_index 必须为 2" in repair_requests[1]["messages"][-1]["content"]
            published = next(row for row in call("list_chapter_video_prompts", {
                "projectId": project_id, "chapterId": chapter_id,
            }, raw=True) if row["prompt_type"] == "storyboard_prompt" and row["shot_number"] == 3)
            panels = published["metadata_json"]["storyboard_frame"]["storyboard_panels"]
            assert [panel["panel_index"] for panel in panels] == [1, 2, 3]
            report["checks"].append("storyboard panel numbering is checked before checkpointing and one correction publishes only valid panels")
            configure()
            for workflow_mode, template in [
                ("storyboard", "chapter_video_storyboard_video_prompt"),
                ("chat_video", "chapter_video_chat_prompt"),
            ]:
                if workflow_mode != "storyboard":
                    call("update_chapter_video_segment_recipe", {
                        "promptId": preserved_plan["id"], "recipe": {**storyboard_recipe, "workflow_mode": workflow_mode},
                    }, raw=True)
                operation = {**storyboard_operation, "kind": "prompt_videos", "options": {
                    **storyboard_operation["options"], "workflow_mode": workflow_mode,
                }}
                before = len(provider_log_entries(args.provider_log))
                task = complete(call("start_video_generation", {
                    "project_id": project_id, "meta": meta(), "operation": operation,
                }))
                requests = [row["body"] for row in provider_log_entries(args.provider_log)[before:]
                            if row["path"].endswith("/chat/completions")]
                assert len(requests) == 1, (workflow_mode, len(requests))
                _, combined, _ = fixture_prompt_parts(requests[0]["messages"])
                assert json_task_payload(combined)["task"]["name"] == template
                final = next(row for row in call("list_chapter_video_prompts", {
                    "projectId": project_id, "chapterId": chapter_id,
                }, raw=True) if row["prompt_type"] == "video_prompt"
                    and row["workflow_mode"] == workflow_mode and row["shot_number"] == 3)
                assert final["metadata_json"]["video_execution_identity"]["source_shot_id"] == "shot-3"
                assert task["result_ref"]["kind"] == "chapter_video_prompts"
                assert task["result_ref"]["id"] == f"{project_id}:{chapter_id}"
                assert final["visual_prompt"].strip()
                if workflow_mode == "storyboard":
                    assert final["metadata_json"]["storyboard_frame"]["frame_number"] == 3
                report["checks"].append(f"{workflow_mode} saves the target final prompt after one model call")

            configure(video_backend="ark-video")
            reference_scope = {"projectId": project_id, "chapterId": chapter_id}
            reference_target = {"segment_plan_prompt_id": preserved_plan["id"],
                                "target_segment": {"source_shot_id": "shot-3", "segment_index_in_shot": 1}}
            reference_input = {**reference_target, "config_id": cli.model_config_ids["video"]}
            before_references = len(provider_log_entries(args.provider_log))
            call("preview_reference_media_video_request", {**reference_scope, "input": reference_input},
                raw=True, failure="当前未选择参考媒体方案")
            reference_url = "https://example.invalid/carriage.jpg"
            reference_text = (
                "镜头从旧车站的长廊缓缓向前移动，保持挂钟、木门和地下机房的左右位置一致。"
                "主角听到门后持续的电流声后停顿半拍，双手握住门把，先侧身观察再推开门。"
                "以前景的门框遮住远端设备，人物迈入机房后让开视线，镜头顺势露出墙边的仪表灯。"
                "保持衣着和动作连续，结尾停在她回顾通道的视线上，给下一个镜头留出反打位置。"
            )
            call("update_chapter_video_segment_recipe", {
                "promptId": preserved_plan["id"],
                "recipe": {**storyboard_recipe, "workflow_mode": "reference_media", "reference_image_ids": [],
                           "reference_media": {"prompt": reference_text, "video_rows": [], "audio_rows": [],
                                               "image_rows": [{"url": reference_url, "usage": "机房构图参考"}]}},
            }, raw=True)
            old_videos = call("list_videos_by_chapter", reference_scope, raw=True)
            preview = call("preview_reference_media_video_request", {**reference_scope, "input": reference_input}, raw=True)
            request = preview["steps"][0]["request"]
            assert request["content"][1]["image_url"]["url"] == reference_url
            assert "@image_file_1：机房构图参考" in request["content"][0]["text"]
            assert call("list_videos_by_chapter", reference_scope, raw=True) == old_videos
            assert len(provider_log_entries(args.provider_log)) == before_references

            provider_result = complete(call("start_video_generation", {
                "project_id": project_id, "meta": meta(), "operation": {
                    "kind": "reference_media", "chapter_id": chapter_id, "input": reference_input,
                },
            }))
            wires = [row["body"] for row in provider_log_entries(args.provider_log)[before_references:]
                     if row["path"].endswith("/contents/generations/tasks")]
            assert wires == [request], wires
            generated = next(row for row in call("list_videos_by_chapter", reference_scope, raw=True)
                             if str(row["id"]) == provider_result["result_ref"]["id"])
            with urlopen(f"{args.provider_url.rstrip('/').removesuffix('/v1')}/fixtures/video.mp4", timeout=10) as response:
                upload = base64.b64encode(response.read()).decode("ascii")
            imported = call("upload_reference_media_video", {**reference_scope, "input": {
                **reference_target, "file_name": "reference-result.mp4", "mime_type": "video/mp4", "data_base64": upload,
            }}, raw=True)
            assert imported["status"] == generated["status"] == "completed"
            assert imported["workflow_mode"] == generated["workflow_mode"] == "reference_media"
            execution = generated["metadata_json"]["video_execution_identity"]
            assert imported["metadata_json"]["video_execution_identity"] == execution
            assert imported["prompt"] == generated["prompt"] and imported["file_path"]
            report["reference_media"] = {"request": request, "identity": execution,
                                         "generated_id": generated["id"], "imported_id": imported["id"]}
            report["checks"].append("reference-media preview is read-only and shares its saved target, bound media and provider request with generation and import")
            report["success"] = True
    except (RunnerError, OSError, ValueError, TypeError, KeyError, AssertionError, StopIteration, subprocess.SubprocessError) as error:
        report["error"] = f"{type(error).__name__}: {error}"
        report["traceback"] = traceback.format_exc()
    finally:
        secure_json(args.report, report)
    print(json.dumps(report, ensure_ascii=False))
    return 0 if report["success"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
