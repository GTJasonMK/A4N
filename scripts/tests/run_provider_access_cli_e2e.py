#!/usr/bin/env python3
"""Exercise account model migration, isolation and four modalities through the real CLI/Host."""
import json
import secrets
import tempfile
import time
import uuid
from pathlib import Path

from run_cli_contract_e2e import Cli, RunnerError, checked, cli_e2e_parser, configure_mock_models, logged_in_cli, provider_log_entries, runtime_snapshot, secure_json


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
            before = len(provider_log_entries(args.provider_log))
            denied = second.run(["call", "test_llm_config", "--args", json.dumps({"configId": models["llm"]["id"], "scope": "personal"})])
            assert denied["exit_code"] != 0
            assert len(provider_log_entries(args.provider_log)) == before
            denied = second.run(["call", "admin_update_model_provider", "--args", json.dumps({"input": call(admin, "list_model_provider_catalog", {})["providers"][0]})])
            assert denied["exit_code"] != 0
            report["checks"].append("account_ids_and_provider_admin_permissions_are_enforced_before_http")

            for command, kind in [("test_llm_config", "llm"), ("test_image_config", "image"), ("test_embedding_config", "embedding")]:
                call(first, command, {"configId": models[kind]["id"], "scope": "personal"})
            report["checks"].append("text_image_and_embedding_make_actual_mock_provider_requests")

            directory = call(admin, "list_model_provider_catalog", {})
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

            project = call(first, "create_canvas_project", {"input": {"title": "provider video execution", "description": "isolated provider access regression"}})
            graph = call(first, "save_canvas_graph", {"input": {"project_id": project["id"], "expected_version": None, "graph": {"id": None, "name": "provider video", "graph_kind": "video_studio", "viewport_json": None,
                "nodes": [
                    {"client_id": "source", "node_kind": "TextInputNode", "ref_type": None, "ref_id": None, "config_json": {"content": "雨夜里的仓库入口。"}, "position_json": {"x": 0, "y": 0}, "state": "idle"},
                    {"client_id": "video", "node_kind": "GenerateVideoNode", "ref_type": None, "ref_id": None, "config_json": {"video_config_id": models["video"]["id"], "input_mode": "text_only", "width": 1280, "height": 720, "duration_secs": 1, "fps": 24}, "position_json": {"x": 200, "y": 0}, "state": "idle"}],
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
            report["checks"].append("video_submits_polls_and_persists_an_artifact_with_account_configuration")
            report["owner_user_id"] = first_user["id"]
            report["success"] = True
    except (RunnerError, OSError, ValueError, TypeError, KeyError, AssertionError, StopIteration) as error:
        report["error"] = f"{type(error).__name__}: {error}"
    finally:
        secure_json(args.report, report)
    print(json.dumps(report, ensure_ascii=False))
    return 0 if report["success"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
