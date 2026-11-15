#!/usr/bin/env python3
"""Exercise account model migration, isolation and four modalities through the real CLI/Host."""
import base64
import io
import json
import secrets
import tempfile
import time
import uuid
import zipfile
from pathlib import Path

from run_cli_contract_e2e import Cli, RunnerError, checked, cli_e2e_parser, command_error, configure_mock_models, logged_in_cli, provider_log_entries, runtime_snapshot, secure_json


def main():
    args = cli_e2e_parser(__doc__).parse_args()
    args.report.parent.mkdir(parents=True, exist_ok=True)
    report = {"success": False, "checks": []}
    try:
        with tempfile.TemporaryDirectory(prefix="provider-access-", dir=args.report.parent) as directory:
            work = Path(directory)
            admin = logged_in_cli(args, work / "admin")
            fixture = runtime_snapshot(args.provider_url, embedding_dimension=384)
            secure_json(work / "models.json", fixture)
            configure_mock_models(admin, work / "models.json")

            def call(cli, name, payload):
                return checked(cli, ["call", name, "--args", "-"], name, json.dumps(payload, ensure_ascii=False))[0]["data"]

            password = secrets.token_urlsafe(24)
            clients = []
            for index in range(2):
                username = "provider-" + uuid.uuid4().hex[:12]
                user = call(admin, "create_user", {"input": {"username": username, "email": username + "@example.invalid", "password": password, "role": "user"}})
                config = work / f"user-{index}.json"
                if index == 0:
                    legacy = runtime_snapshot(args.provider_url, embedding_dimension=384)
                    legacy["embedding"]["local_model_path"] = "/device/private/embedding-model"
                    secure_json(config, {"server": args.server, "runtime_config_snapshot": legacy})
                cli = Cli(args.a4n, args.server, config, work / f"context-{index}.json", 60, admin.env)
                checked(cli, ["auth", "login", "--username", username, "--password-stdin"], "personal login and migration", password + "\n")
                clients.append((cli, user))
            first, first_user = clients[0]
            second, _ = clients[1]
            saved = json.loads(first.config.read_text())
            assert saved["runtime_config_snapshot"]["schema_version"] == 3
            assert "a4n-e2e-provider-key" not in json.dumps(saved)
            receipt = saved["model_import"]["receipt"]
            assert len(receipt["models"]) == 4
            assert "/device/private/embedding-model" in saved["model_import"]["embedding_device_paths"].values()
            checked(first, ["health"], "repeat startup is idempotent")
            report["checks"].append("first_login_claims_four_modalities_and_keeps_device_path_without_model_secrets")

            models = {}
            for kind, command in [("llm", "list_llm_config"), ("image", "list_image_configs"), ("video", "list_video_configs"), ("embedding", "list_embedding_config")]:
                rows = call(first, command, {"scope": "personal"})
                personal = [row for row in rows if row["id"] > 0]
                assert len(personal) == 1 and personal[0]["is_default"] and personal[0]["available"], rows
                models[kind] = personal[0]
                assert not [row for row in call(second, command, {"scope": "personal"}) if row["id"] > 0]
            connections = {row["id"]: row for row in call(first, "list_provider_connections", {"input": {"scope": "personal"}})}
            for kind, label, command in [("llm", "文本模型", "list_llm_config"), ("image", "图片模型", "list_image_configs"), ("video", "视频模型", "list_video_configs"), ("embedding", "Embedding 模型", "list_embedding_config")]:
                connection = connections[models[kind]["binding"]["connection_id"]]
                deletion = first.run(["call", "delete_provider_connection", "--allow-destructive", "--args", json.dumps({"input": {"scope": "personal", "connection_id": connection["id"], "expected_revision": connection["revision"]}})])
                error = command_error(deletion)
                assert deletion["exit_code"] != 0 and label in error.get("message", ""), error
                assert "foreign key" not in error["message"].lower(), error
                assert next(row for row in call(first, command, {"scope": "personal"}) if row["id"] == models[kind]["id"]) == models[kind]
            spare = call(first, "create_provider_connection", {"input": {"provider_id": "openai", "name": "unused connection deletion", "scope": "personal", "base_url": args.provider_url, "api_key": "a4n-e2e-provider-key"}})
            checked(first, ["call", "delete_provider_connection", "--allow-destructive", "--args", json.dumps({"input": {"scope": "personal", "connection_id": spare["id"], "expected_revision": spare["revision"]}})], "delete unused account connection")
            assert not any(row["id"] == spare["id"] for row in call(first, "list_provider_connections", {"input": {"scope": "personal"}}))
            report["checks"].append("connection_deletion_reports_all_model_references_and_deletes_only_unused_connections")
            before = len(provider_log_entries(args.provider_log))
            denied = second.run(["call", "test_llm_config", "--args", json.dumps({"configId": models["llm"]["id"], "scope": "personal"})])
            assert denied["exit_code"] != 0
            assert len(provider_log_entries(args.provider_log)) == before
            denied = second.run(["call", "admin_update_model_provider", "--args", json.dumps({"input": call(admin, "list_model_provider_catalog", {})["providers"][0]})])
            assert denied["exit_code"] != 0
            report["checks"].append("account_ids_and_provider_admin_permissions_are_enforced_before_http")

            transfer_project = call(first, "create_canvas_project", {"input": {"title": "account model transfer", "description": "provider slot ownership"}})
            transfer_graph = call(first, "save_canvas_graph", {"input": {"project_id": transfer_project["id"], "expected_version": None, "graph": {"id": None, "name": "account model transfer", "graph_kind": "video_studio", "viewport_json": None,
                "nodes": [{"client_id": "text", "node_kind": "LlmTextNode", "ref_type": None, "ref_id": None, "config_json": {"llm_config_id": models["llm"]["id"], "instruction": "inspect configuration ownership", "output_kind": "canvas_prompt", "max_tokens": 1024}, "position_json": {"x": 0, "y": 0}, "state": "idle"}], "edges": []}}})
            exported = call(first, "export_project_bundle_data", {"input": {"project_id": transfer_project["id"], "include_derived_projects": False}})
            upload = {"input": {"file_name": exported["file_name"], "data_base64": exported["data_base64"]}}
            inspection = call(second, "inspect_project_bundle_upload", upload)
            assert inspection["missing_provider_slots"], "another account's configuration was accepted as an import candidate"
            assert not call(first, "inspect_project_bundle_upload", upload)["missing_provider_slots"]
            report["checks"].append("project_bundle_model_resolution_is_scoped_to_the_importing_account")

            parameters = {key: value for key, value in fixture["llm"].items() if key not in {"id", "provider", "base_url", "api_key_encrypted", "is_default"}}
            second_connection = call(second, "create_provider_connection", {"input": {"provider_id": models["llm"]["binding"]["provider_id"], "name": "import connection", "scope": "personal", "base_url": args.provider_url, "api_key": "a4n-e2e-provider-key"}})
            second_input = {**parameters, "name": "import candidate", "binding": {**models["llm"]["binding"], "connection_id": second_connection["id"], "scope": "personal"}}
            second_model = call(second, "create_llm_config", {"input": second_input})
            assert not call(second, "inspect_project_bundle_upload", upload)["missing_provider_slots"]
            call(second, "create_llm_config", {"input": {**second_input, "name": "ambiguous import candidate"}})
            assert call(second, "inspect_project_bundle_upload", upload)["missing_provider_slots"], "ambiguous model candidates were resolved by order"
            imported = call(second, "import_project_bundle_upload", upload)
            imported_project = next(project for project in imported["project_summaries"] if project["project_kind"] == "canvas")
            imported_graph = call(second, "get_canvas_graph", {"input": {"project_id": imported_project["id"], "graph_id": None}})
            imported_node = imported_graph["nodes"][0]
            assert imported_node["config_json"]["a4n_provider_slot_unresolved"] is True
            rebound = call(second, "save_canvas_graph", {"input": {"project_id": imported_project["id"], "expected_version": imported_graph["graph"]["version"], "graph": {
                "id": imported_graph["graph"]["id"], "name": imported_graph["graph"]["name"], "graph_kind": imported_graph["graph"]["graph_kind"], "viewport_json": None, "edges": [],
                "nodes": [{**{key: imported_node[key] for key in ("node_kind", "ref_type", "ref_id", "position_json", "state")}, "client_id": str(imported_node["id"]), "config_json": {**imported_node["config_json"], "llm_config_id": second_model["id"]}}],
            }}})
            assert "a4n_provider_slot_unresolved" not in rebound["nodes"][0]["config_json"]
            report["checks"].append("project_bundle_requires_a_unique_account_model_candidate")

            system_connection = call(admin, "create_provider_connection", {"input": {"provider_id": models["llm"]["binding"]["provider_id"], "name": "transfer system connection", "scope": "system", "base_url": args.provider_url, "api_key": "a4n-e2e-provider-key"}})
            template = call(admin, "create_llm_config", {"input": {**parameters, "name": "transfer system template", "binding": {**models["llm"]["binding"], "connection_id": system_connection["id"], "scope": "system"}}})
            call(admin, "set_default_llm_config", {"configId": template["id"], "scope": "system"})
            call(first, "select_system_model", {"input": {"modality": "llm", "connection_id": models["llm"]["binding"]["connection_id"]}})
            source_node = transfer_graph["nodes"][0]
            graph_input = {"id": transfer_graph["graph"]["id"], "name": transfer_graph["graph"]["name"], "graph_kind": transfer_graph["graph"]["graph_kind"], "viewport_json": None,
                "nodes": [{**{key: source_node[key] for key in ("node_kind", "ref_type", "ref_id", "position_json", "state")}, "client_id": str(source_node["id"]), "config_json": {**source_node["config_json"], "llm_config_id": -1}}], "edges": []}
            transfer_graph = call(first, "save_canvas_graph", {"input": {"project_id": transfer_project["id"], "expected_version": transfer_graph["graph"]["version"], "graph": graph_input}})
            template_export = call(first, "export_project_bundle_data", {"input": {"project_id": transfer_project["id"], "include_derived_projects": False}})
            template_upload = {"input": {key: template_export[key] for key in ("file_name", "data_base64")}}
            with zipfile.ZipFile(io.BytesIO(base64.b64decode(template_export["data_base64"]))) as archive:
                manifest = json.loads(archive.read("a4n-project-bundle.json"))
            slot = next(slot for slot in manifest["provider_slots"] if slot["source_config_id"] == -1)
            assert slot["provider"] == models["llm"]["binding"]["provider_id"] and slot["service_id"] == models["llm"]["binding"]["service_id"]
            assert call(second, "inspect_project_bundle_upload", template_upload)["missing_provider_slots"], "unbound system template used system credentials"
            call(second, "select_system_model", {"input": {"modality": "llm", "connection_id": second_connection["id"]}})
            assert not call(second, "inspect_project_bundle_upload", template_upload)["missing_provider_slots"]
            call(first, "set_default_llm_config", {"configId": models["llm"]["id"], "scope": "personal"})
            report["checks"].append("project_bundle_exports_system_templates_and_requires_the_importers_own_connection")
            graph_input["nodes"][0]["config_json"].pop("llm_config_id")
            transfer_graph = call(first, "save_canvas_graph", {"input": {"project_id": transfer_project["id"], "expected_version": transfer_graph["graph"]["version"], "graph": graph_input}})
            implicit_export = call(first, "export_project_bundle_data", {"input": {"project_id": transfer_project["id"], "include_derived_projects": False}})
            with zipfile.ZipFile(io.BytesIO(base64.b64decode(implicit_export["data_base64"]))) as archive:
                implicit = json.loads(archive.read("a4n-project-bundle.json"))
            assert implicit["canvas_projects"][0]["canvas_nodes"][0]["config_json"]["llm_config_id"] == models["llm"]["id"]
            unchanged = call(first, "get_canvas_graph", {"input": {"project_id": transfer_project["id"], "graph_id": transfer_graph["graph"]["id"]}})
            assert unchanged["nodes"][0]["config_json"].get("llm_config_id") is None
            report["checks"].append("project_bundle_captures_the_source_default_without_changing_the_authored_canvas")

            for command, kind in [("test_llm_config", "llm"), ("test_image_config", "image"), ("test_embedding_config", "embedding")]:
                call(first, command, {"configId": models[kind]["id"], "scope": "personal"})
            report["checks"].append("text_image_and_embedding_make_actual_mock_provider_requests")

            directory = call(admin, "list_model_provider_catalog", {})
            retired = {"custom", "cliproxy", "newapi", "seedance", "siliconflow", "ollama", "comfyui", "stable-diffusion", "fastembed", "local-hash", "google-vertex"}
            assert not retired.intersection(row["id"] for row in directory["providers"]), "transport platforms leaked into the manufacturer catalog"
            secure_json(args.report.parent / "manufacturer-catalog.json", directory)
            report["manufacturers"] = [{"id": row["id"], "name": row["name"]} for row in directory["providers"] if row["id"] != "a4n-fixture"]
            report["catalog_model_count"] = len({(row["id"], preset["parameters"]["modality"], preset["model"]) for row in directory["providers"] if row["id"] != "a4n-fixture" for service in row["services"] for preset in service["model_presets"]})
            provider = next(row for row in directory["providers"] if row["id"] == "openai")
            provider = {**provider, "id": "fixture-" + uuid.uuid4().hex[:12], "name": "新增兼容厂家", "revision": 1, "services": [next(service for service in provider["services"] if service["id"] == "chat")]}
            provider = call(admin, "admin_create_model_provider", {"input": provider})
            connection = call(first, "create_provider_connection", {"input": {"provider_id": provider["id"], "name": "新厂家连接", "scope": "personal", "base_url": args.provider_url, "api_key": "a4n-e2e-provider-key"}})
            parameters = {key: value for key, value in fixture["llm"].items() if key not in {"id", "provider", "base_url", "api_key_encrypted", "is_default"}}
            parameters.update(name="新厂家模型", binding={"provider_id": provider["id"], "service_id": "chat", "connection_id": connection["id"], "scope": "personal"})
            added = call(first, "create_llm_config", {"input": parameters})
            call(first, "test_llm_config", {"configId": added["id"], "scope": "personal"})
            provider["enabled"] = False
            call(admin, "admin_update_model_provider", {"input": provider})
            rows = call(first, "list_llm_config", {"scope": "personal"})
            assert not next(model for model in rows if model["id"] == added["id"])["available"]
            before = len(provider_log_entries(args.provider_log))
            assert first.run(["call", "test_llm_config", "--args", json.dumps({"configId": added["id"], "scope": "personal"})])["exit_code"] != 0
            assert len(provider_log_entries(args.provider_log)) == before
            report["checks"].append("new_provider_reuses_adapter_and_disabling_it_prevents_dispatch")

            connection = next(row for row in call(first, "list_provider_connections", {"input": {"scope": "personal"}}) if row["id"] == models["llm"]["binding"]["connection_id"])
            change = {"connection_id": connection["id"], "scope": "personal", "expected_revision": connection["revision"], "name": "updated account connection", "base_url": connection["base_url"], "credential": {"action": "keep"}}
            changed = call(first, "update_provider_connection", {"input": change})
            assert changed["revision"] == connection["revision"] + 1 and changed["has_api_key"]
            stale = first.run(["call", "update_provider_connection", "--args", json.dumps({"input": change})])
            assert stale["exit_code"] != 0
            report["checks"].append("keep_credentials_and_reject_stale_connection_revision")

            video_configs = [models["video"]]
            for kind, provider_id, service_id in [
                ("llm", "openai", "responses"), ("llm", "anthropic", "text"),
                ("llm", "gemini", "text"), ("llm", "grok", "text"),
                ("llm", "deepseek", "text"), ("llm", "qwen", "text"),
                ("llm", "moonshot", "text"), ("llm", "zhipu", "text"),
                ("image", "openai", "image"), ("image", "doubao", "image"),
                ("image", "qwen", "image"), ("image", "grok", "image"),
                ("video", "grok", "video"), ("video", "doubao", "video"),
                ("video", "qwen", "video"), ("video", "gemini", "video-vertex"),
            ]:
                catalog = call(admin, "list_model_provider_catalog", {})
                provider = next(row for row in catalog["providers"] if row["id"] == provider_id)
                service = next(row for row in provider["services"] if row["id"] == service_id)
                preset = service["model_presets"][0]
                address = args.provider_url
                if service["adapter"] == "llm-anthropic":
                    address = address.removesuffix("/v1")
                if service["adapter"] == "llm-gemini":
                    address = address.removesuffix("/v1") + "/v1beta"
                service.update(default_base_url=address, trusted_internal_origin=True)
                call(admin, "admin_update_model_provider", {"input": provider})
                label = f"{provider_id}/{service_id}"
                connection = call(first, "create_provider_connection", {"input": {"provider_id": provider_id, "name": "preset " + label, "scope": "personal", "base_url": address, "api_key": "a4n-e2e-provider-key"}})
                parameters = {key: value for key, value in preset["parameters"].items() if key != "modality"}
                if kind == "llm":
                    parameters.update(timeout_secs=120, agent_protocol="native_tool_calling")
                if kind == "video":
                    durations = parameters.pop("supported_durations")
                    parameters.update(duration_mode="fixed" if durations else "range", supported_durations_json=durations or None)
                config = {"name": "preset " + label, "model": preset["model"], "max_concurrent": 1, **parameters,
                          "binding": {"provider_id": provider_id, "service_id": service_id, "connection_id": connection["id"], "scope": "personal"}}
                command = {"llm": "create_llm_config", "image": "add_image_config", "video": "add_video_config"}[kind]
                saved_model = call(first, command, {"input": config})
                if kind == "video":
                    video_configs.append(saved_model)
                else:
                    preview = call(first, f"preview_test_{kind}_config_request", {"configId": saved_model["id"], "scope": "personal"})
                    assert preview["steps"] and preview["steps"][0]["request"], preview
                    call(first, f"test_{kind}_config", {"configId": saved_model["id"], "scope": "personal"})
                    report["checks"].append("builtin preset makes a real Mock request: " + label)

            catalog = call(admin, "list_model_provider_catalog", {})
            qwen = next(row for row in catalog["providers"] if row["id"] == "qwen")
            service = next(row for row in qwen["services"] if row["id"] == "video-seedance2-video")
            service.update(default_base_url=args.provider_url, trusted_internal_origin=True)
            call(admin, "admin_update_model_provider", {"input": qwen})
            connection = call(first, "create_provider_connection", {"input": {
                "provider_id": "qwen", "name": "Wan gateway", "scope": "personal",
                "base_url": args.provider_url, "api_key": "a4n-e2e-provider-key",
            }})
            wan_input = {"name": "Wan gateway 30 seconds", "model": "wan3.0-video",
                "binding": {"provider_id": "qwen", "service_id": service["id"], "connection_id": connection["id"], "scope": "personal"},
                "max_concurrent": 1, "default_width": 1280, "default_height": 720, "default_fps": 24,
                "default_duration_secs": 5, "min_duration_secs": 4, "max_duration_secs": 15,
                "duration_mode": "range", "supported_durations_json": None}
            wan = call(first, "add_video_config", {"input": wan_input})
            wan = call(first, "update_video_config", {"configId": wan["id"], "input": {
                "expected_revision": wan["revision"], "config": {**wan_input, "max_duration_secs": 30, "default_duration_secs": 30},
            }})
            saved = next(row for row in call(first, "list_video_configs", {"scope": "personal"}) if row["id"] == wan["id"])
            assert saved == wan and saved["max_duration_secs"] == 30 and saved["default_duration_secs"] == 30
            start = len(provider_log_entries(args.provider_log))
            verify_video_config(call, first, wan, report)
            requests = provider_log_entries(args.provider_log)[start:]
            assert any(row["path"].endswith("/videos") and row["body"].get("model") == "wan3.0-video"
                       and row["body"].get("seconds") == "30" for row in requests), requests
            report["checks"].append("Wan compatibility config updates from 15 to 30 seconds and submits seconds=30 without clamping")

            for video_config in video_configs:
                verify_video_config(call, first, video_config, report)
            report["owner_user_id"] = first_user["id"]
            report["success"] = True
    except (RunnerError, OSError, ValueError, TypeError, KeyError, AssertionError, StopIteration) as error:
        report["error"] = f"{type(error).__name__}: {error}"
    finally:
        secure_json(args.report, report)
    print(json.dumps(report, ensure_ascii=False))
    return 0 if report["success"] else 1


def verify_video_config(call, first, video_config, report):
    project = call(first, "create_canvas_project", {"input": {"title": "provider video execution", "description": "isolated provider access regression"}})
    graph = call(first, "save_canvas_graph", {"input": {"project_id": project["id"], "expected_version": None, "graph": {"id": None, "name": "provider video", "graph_kind": "video_studio", "viewport_json": None,
        "nodes": [
            {"client_id": "source", "node_kind": "TextInputNode", "ref_type": None, "ref_id": None, "config_json": {"content": "雨夜里的仓库入口。"}, "position_json": {"x": 0, "y": 0}, "state": "idle"},
            {"client_id": "video", "node_kind": "GenerateVideoNode", "ref_type": None, "ref_id": None, "config_json": {"video_config_id": video_config["id"], "input_mode": "text_only", "width": 1280, "height": 720, "duration_secs": video_config["default_duration_secs"], "fps": 24}, "position_json": {"x": 200, "y": 0}, "state": "idle"}],
        "edges": [{"source_client_id": "source", "target_client_id": "video", "source_port": "text", "target_port": "text", "role": "context", "config_json": {}}]}}})
    run = call(first, "run_canvas_graph", {"input": {"project_id": project["id"], "graph_id": graph["graph"]["id"], "target_node_id": None}})
    deadline = time.monotonic() + 60
    while time.monotonic() < deadline:
        detail = call(first, "get_workflow_run_detail", {"input": {"workflow_run_id": run["workflow_run_id"], "include_generation_runs": False}})
        if detail["run"]["status"] in {"completed", "failed", "cancelled", "interrupted"}: break
        time.sleep(.1)
    assert detail["run"]["status"] == "completed", detail["run"]
    current = call(first, "get_canvas_graph", {"input": {"project_id": project["id"], "graph_id": graph["graph"]["id"]}})
    video = next(node for node in current["nodes"] if node["node_kind"] == "GenerateVideoNode")
    assert video["state"] == "completed" and video["config_json"]["generated_video_id"] > 0 and video["config_json"]["file_path"], video
    report["checks"].append("video submits, polls and persists an artifact: " + video_config["binding"]["provider_id"])


if __name__ == "__main__":
    raise SystemExit(main())
