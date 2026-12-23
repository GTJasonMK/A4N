#!/usr/bin/env python3
"""Verify Core CLI startup and authoring without optional programs, ONNX or Qdrant."""

import argparse
import base64
from concurrent.futures import ThreadPoolExecutor
import hashlib
import io
import json
import os
import secrets
import shutil
import signal
import subprocess
import sys
import time
import uuid
import wave
from pathlib import Path
from urllib.parse import urlencode, urlsplit
from urllib.request import Request, urlopen
from zipfile import ZIP_BZIP2, ZIP_DEFLATED, ZIP_STORED, ZipFile

from run_browser_full_project_e2e import free_port
from run_browser_full_project_e2e import start_process, stop_process, wait_http
from run_cli_contract_e2e import (
    Cli, checked, command_error, configure_mock_models, provider_log_entries, runtime_snapshot,
    secure_json, text_model_snapshot, wait_package_startup,
)
from runner_support import safe_report_dir

ROOT = Path(__file__).resolve().parents[2]


def isolated_project_sql(database, project_id):
    containers = subprocess.check_output([
        "docker", "ps", "--filter", "name=a4n-test-db-", "--format", "{{.Names}}",
    ], text=True, timeout=10).splitlines()
    container, = (name for name in containers if subprocess.check_output(
        ["docker", "port", name, "5432/tcp"], text=True, timeout=10,
    ).strip() == f"127.0.0.1:{database.port}")

    def sql(statement, **parameters):
        variables = [argument for key, value in parameters.items() for argument in ("-v", f"{key}={value}")]
        return subprocess.check_output([
            "docker", "exec", "-i", container, "psql", "-XqAt", "-U", "a4n_test", "-d", "a4n_test",
            "-v", "ON_ERROR_STOP=1", "-v", f"project_id={project_id}", *variables,
        ], input=statement, text=True, timeout=10).strip()

    return sql


def verify_agent_drain(call, lifecycle, database, project_id):
    sql = isolated_project_sql(database, project_id)
    # Simulate an admitted run left behind by a previous installation.
    run_id = sql("""
        UPDATE host_package_state SET host_state = 'enabled'
        WHERE host_scope = 'a4n-server' AND package_id = 'agent';

        WITH thread AS (
            INSERT INTO agent_thread
                (owner_user_id, thread_kind, profile_id, scope_json, project_id, status, is_default,
                 revision, next_turn_sequence, next_event_sequence, created_at, updated_at)
            VALUES (1, 'main', 'main', '{}', :project_id, 'running', false, 1, 1, 0, now(), now())
            RETURNING id
        ), message AS (
            INSERT INTO agent_message
                (thread_id, role, sender_kind, client_message_id, content_sha256, content, status,
                 created_at, updated_at)
            SELECT id, 'user', 'user', 'previous-agent-run', :'content_hash', 'queued work',
                   'complete', now(), now() FROM thread
            RETURNING id, thread_id
        ), turn AS (
            INSERT INTO agent_turn
                (thread_id, sequence, client_message_id, input_message_id, trigger, status,
                 execution_mode, created_at, updated_at)
            SELECT thread_id, 1, 'previous-agent-run', id, 'user', 'active', 'autonomous',
                   now(), now() FROM message
            RETURNING id, thread_id
        ), run AS (
            INSERT INTO agent_run
                (thread_id, turn_id, attempt, status, is_active, next_execution_sequence,
                 budget_json, usage_json, lease_token, lease_expires_at, next_attempt_at,
                 created_at, updated_at)
            SELECT thread_id, id, 1, 'running', true, 1, '{}', '{}', 'old-lease',
                   now() + interval '5 minutes', now(), now(), now() FROM turn
            RETURNING id
        )
        INSERT INTO agent_execution
            (run_id, sequence, execution_key, execution_kind, status, effect, replay_policy,
             created_at, updated_at)
        SELECT id, 1, 'previous-write', 'tool_call', 'running', 'write', 'reconcile_required',
               now(), now() FROM run
        RETURNING run_id;
    """, content_hash=hashlib.sha256(b"queued work").hexdigest())
    operation = lifecycle("disable", "agent")
    replay = call("start_package_lifecycle", {"input": {
        "operation_id": operation["operation_id"], "package_id": "agent", "action": "disable",
    }}, destructive=True)
    assert replay["state"] == "completed", replay
    assert sql("""
        SELECT concat_ws('|', run.status, run.is_active::text, (run.lease_token IS NULL)::text, turn.status,
                         thread.status, execution.status,
                         (SELECT count(*) FROM agent_event WHERE run_id = run.id AND kind = 'run_cancelled'))
        FROM agent_run run
        JOIN agent_turn turn ON turn.id = run.turn_id
        JOIN agent_thread thread ON thread.id = run.thread_id
        JOIN agent_execution execution ON execution.run_id = run.id
        WHERE run.id = :run_id;
    """, run_id=run_id) == "cancelled|false|true|cancelled|idle|outcome_unknown|1"


def verify_galgame_script_publication(cli, call, request, database, report_dir, report):
    sql = isolated_project_sql(database, request["project_id"])

    def publication():
        return json.loads(sql("""
            SELECT json_build_object(
                'script_ids', ARRAY(SELECT id FROM galgame_script WHERE project_id = :'project_id'::bigint ORDER BY id),
                'scene_ids', ARRAY(SELECT s.id FROM galgame_scene s JOIN galgame_script g ON g.id = s.script_id
                                   WHERE g.project_id = :'project_id'::bigint ORDER BY s.id),
                'graph_revisions', ARRAY(SELECT revision FROM galgame_story_graph WHERE project_id = :'project_id'::bigint ORDER BY revision),
                'checkpoint_script_ids', ARRAY(SELECT (c.checkpoint_json->>'script_id')::bigint FROM workflow_checkpoint c
                                              JOIN workflow_run r ON c.workflow_run_id = r.id
                                              WHERE r.project_id = :'project_id'::bigint AND c.step_key = 'persist_script'
                                                AND c.status = 'completed' ORDER BY c.id));
        """))

    def expect_failure(install, remove, message):
        sql(install)
        try:
            result = cli.run(["call", "start_galgame_pipeline", "--args", "-"],
                             json.dumps({"input": {**request, "task_id": str(uuid.uuid4())}}))
            assert result["exit_code"] != 0, result
            assert message in command_error(result)["message"], command_error(result)
        finally:
            sql(remove)

    sql("""
        CREATE FUNCTION fixture_reject_galgame_publication() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
          RAISE EXCEPTION '%', TG_ARGV[0];
        END;
        $$;
    """)
    try:
        expect_failure("""
            CREATE TRIGGER fixture_reject_galgame_checkpoint
            BEFORE INSERT OR UPDATE ON workflow_checkpoint
            FOR EACH ROW WHEN (NEW.step_key = 'persist_script' AND NEW.status = 'completed')
            EXECUTE FUNCTION fixture_reject_galgame_publication('fixture rejects Galgame script checkpoint');
        """, "DROP TRIGGER fixture_reject_galgame_checkpoint ON workflow_checkpoint;",
            "fixture rejects Galgame script checkpoint")
        after_checkpoint_failure = publication()
        assert not any(after_checkpoint_failure.values()), after_checkpoint_failure
        provider_log = report_dir / "provider.jsonl"
        before_resume = len(provider_log_entries(provider_log))

        expect_failure("""
            CREATE TRIGGER fixture_reject_galgame_progress
            BEFORE INSERT ON workflow_progress_event
            FOR EACH ROW WHEN (NEW.message = '已写入 Galgame 剧本')
            EXECUTE FUNCTION fixture_reject_galgame_publication('fixture rejects Galgame completion progress');
        """, "DROP TRIGGER fixture_reject_galgame_progress ON workflow_progress_event;",
            "fixture rejects Galgame completion progress")
        after_progress_failure = publication()
        assert len(after_progress_failure["script_ids"]) == 1, after_progress_failure
        assert after_progress_failure["checkpoint_script_ids"] == after_progress_failure["script_ids"]
        assert len(after_progress_failure["scene_ids"]) == 4 and after_progress_failure["graph_revisions"] == [1]
        assert len(provider_log_entries(provider_log)) == before_resume

        detail = call("start_galgame_pipeline", {"input": {**request, "task_id": str(uuid.uuid4())}})
        assert detail["id"] == after_progress_failure["script_ids"][0]
        assert publication() == after_progress_failure
        assert len(provider_log_entries(provider_log)) == before_resume
    finally:
        sql("DROP FUNCTION fixture_reject_galgame_publication();")

    report["galgame_script_publication"] = {
        "after_checkpoint_failure": after_checkpoint_failure,
        "after_progress_failure": after_progress_failure,
        "resume_added_provider_requests": 0,
        "resume_preserved_publication": True,
    }
    report["checks"].append({"name": "Galgame script publication rolls back and resumes by receipt", "exit_code": 0})
    return detail


def verify_galgame_audio_publication(cli, call, lifecycle, request, database, package, data_dir, report):
    project_id = request["project_id"]
    sql = isolated_project_sql(database, project_id)
    directory = data_dir / "projects" / str(project_id) / "audio"

    def records():
        return json.loads(sql("""
            SELECT json_build_object(
                'assets', count(DISTINCT a.id),
                'provenance', count(DISTINCT p.media_asset_id),
                'bindings', count(b.id))
            FROM media_asset a
            LEFT JOIN media_provenance p ON p.media_asset_id = a.id
            LEFT JOIN media_binding b ON b.media_asset_id = a.id
            WHERE a.project_id = :'project_id'::bigint
              AND a.media_kind = 'audio' AND a.origin = 'imported';
        """))

    before = records()
    files_before = sorted(path.name for path in directory.iterdir()) if directory.exists() else []
    sql("""
        CREATE FUNCTION fixture_reject_galgame_audio() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
          RAISE EXCEPTION '%', TG_ARGV[0];
        END;
        $$;
        CREATE TRIGGER fixture_reject_galgame_audio_binding
        BEFORE INSERT ON media_binding
        FOR EACH ROW WHEN (NEW.target_kind = 'galgame_line' AND NEW.role = 'bgm')
        EXECUTE FUNCTION fixture_reject_galgame_audio('fixture rejects Galgame audio binding');
        CREATE TRIGGER fixture_reject_galgame_audio_compensation
        BEFORE DELETE ON media_asset
        FOR EACH ROW WHEN (OLD.media_kind = 'audio' AND OLD.origin = 'imported')
        EXECUTE FUNCTION fixture_reject_galgame_audio('fixture rejects deleting published audio');
    """)
    try:
        result = cli.run(["call", "import_galgame_audio", "--args", "-"], json.dumps({"input": request}))
        assert result["exit_code"] != 0
        message = command_error(result)["message"]
        assert "fixture rejects Galgame audio binding" in message, message
        after = records()
        files_after = sorted(path.name for path in directory.iterdir())
        report["galgame_audio_failed_publication"] = {
            "before": before, "after": after,
            "files_unchanged": files_after == files_before, "error": message,
        }
        assert before == after and files_after == files_before, report["galgame_audio_failed_publication"]
    finally:
        sql("""
            DROP TRIGGER fixture_reject_galgame_audio_binding ON media_binding;
            DROP TRIGGER fixture_reject_galgame_audio_compensation ON media_asset;
            DROP FUNCTION fixture_reject_galgame_audio();
        """)
    report["checks"].append({"name": "Galgame audio publication rolls back before publishing its file", "exit_code": 0})

    sql("""
        CREATE FUNCTION fixture_reject_galgame_audio_commit() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
          PERFORM pg_sleep(8);
          RAISE EXCEPTION 'fixture rejects Galgame audio commit';
        END;
        $$;
        CREATE CONSTRAINT TRIGGER fixture_reject_galgame_audio_commit
        AFTER INSERT ON media_binding DEFERRABLE INITIALLY DEFERRED
        FOR EACH ROW WHEN (NEW.target_kind = 'galgame_line' AND NEW.role = 'bgm')
        EXECUTE FUNCTION fixture_reject_galgame_audio_commit();
    """)

    def galgame_workers():
        pids = set()
        for process in Path("/proc").glob("[0-9]*"):
            try:
                binary = (process / "exe").readlink()
            except (FileNotFoundError, PermissionError, ProcessLookupError):
                continue
            if binary.name == "a4n-galgame-record-worker" and binary.is_relative_to(package):
                pids.add(int(process.name))
        return pids

    try:
        worker_pid, = galgame_workers()
        with ThreadPoolExecutor(max_workers=1) as pool:
            pending = pool.submit(cli.run, ["call", "import_galgame_audio", "--args", "-"], json.dumps({"input": request}))
            deadline = time.monotonic() + 20
            while not pending.done() and time.monotonic() < deadline:
                promoted = {path.name for path in directory.iterdir() if path.name.startswith("galgame_audio_")} - set(files_before)
                if promoted:
                    orphan, = promoted
                    assert records() == before and not pending.done()
                    os.kill(worker_pid, signal.SIGKILL)
                    break
                time.sleep(0.05)
            else:
                raise AssertionError("Galgame audio was not promoted while the transaction was uncommitted")
            assert pending.result(timeout=15)["exit_code"] != 0
    finally:
        sql("DROP FUNCTION fixture_reject_galgame_audio_commit() CASCADE;")

    def intents():
        return json.loads(sql("""
            SELECT COALESCE(json_agg(json_build_object('paths', payload_json->'paths', 'status', status,
                                                      'attempt_count', attempt_count) ORDER BY id), '[]')
            FROM project_cleanup_outbox
            WHERE project_id = :'project_id'::bigint AND dedupe_key LIKE 'galgame-audio-publication:%';
        """))

    receipt = intents()
    assert records() == before
    report["galgame_audio_commit_failure"] = {"orphan": orphan, "worker_pid": worker_pid, "cleanup_intents": receipt}
    assert any(any(path.endswith("/" + orphan) for path in row["paths"]) for row in receipt), receipt

    for _ in range(100):
        restarted = galgame_workers() - {worker_pid}
        if restarted:
            probe = cli.run(["call", "get_galgame_script", "--args", "-"], json.dumps({"input": {"project_id": project_id}}))
            if probe["exit_code"] == 0:
                restarted_pid, = restarted
                break
        time.sleep(0.15)
    else:
        raise AssertionError("Galgame Worker did not restart after interruption")

    binding = call("import_galgame_audio", {"input": request})
    saved = data_dir / binding["asset"]["file_path"]
    assert saved.is_file()
    lifecycle("disable", "galgame")
    assert not galgame_workers()
    sql("""
        UPDATE project_cleanup_outbox SET next_attempt_at = clock_timestamp()
        WHERE project_id = :'project_id'::bigint AND dedupe_key LIKE 'galgame-audio-publication:%';
    """)
    deadline = time.monotonic() + 45
    while time.monotonic() < deadline:
        receipt = intents()
        if len(receipt) >= 2 and all(row["status"] == "completed" for row in receipt):
            break
        time.sleep(0.5)
    else:
        raise AssertionError(f"Galgame audio cleanup did not complete: {receipt}")
    assert not (directory / orphan).exists() and saved.is_file() and not galgame_workers()
    report["galgame_audio_commit_failure"].update(cleanup_intents=receipt, worker_restarted=restarted_pid,
        orphan_removed=True, saved_file_preserved=True, cleaned_while_galgame_disabled=True)
    lifecycle("enable", "galgame")
    report["checks"].append({"name": "Galgame audio cleanup removes an aborted publication and preserves a committed file", "exit_code": 0})
    return binding


def verify_galgame_source_sync(
    cli, call, lifecycle, database, root_id, project_id, chapter_id, report_dir, report, expect_correction,
):
    project = {"input": {"project_id": project_id}}
    previous = call("get_galgame_script", project)
    chapter, = (row for row in call("list_chapters", {"projectId": root_id}) if row["id"] == chapter_id)
    paragraphs = chapter["content"].split("\n\n")
    paragraphs[0] = "暴雨淹没了旧车站的入口。林岚举灯走过积水，怀表仍在倒退。"
    call("update_chapter_content", {"input": {"chapter_id": chapter_id,
        "expected_revision": chapter["edit_revision"], "content": "\n\n".join(paragraphs), "title": chapter["title"]}})
    preview = call("preview_source_sync", {"input": {"derived_project_id": project_id}})
    candidates = [item for item in preview["conflicts"]
                  if item["target_kind"] == "galgame_line" and item["regenerate_scene_id"] is not None]
    assert candidates, preview
    conflict = candidates[-1]
    scene_id = conflict["regenerate_scene_id"]
    target, = (detail["scene"] for detail in previous["scenes"] if detail["scene"]["id"] == scene_id)
    log = report_dir / "provider.jsonl"
    offset = len(provider_log_entries(log))
    request = {"input": {"sync_run_id": preview["run"]["id"], "decisions": [{
        "conflict_id": conflict["id"], "strategy": "regenerate_scene",
        "decision_payload_json": {"galgame_scene_id": scene_id, "reason": "开场正文已更新"},
    }]}}
    args = ["call", "apply_source_sync_decisions", "--allow-destructive", "--args", "-"]
    lifecycle("disable", "galgame")
    unavailable = cli.run(args, json.dumps(request))
    assert unavailable["exit_code"] != 0, unavailable
    assert "galgame" in command_error(unavailable)["message"], command_error(unavailable)
    assert len(provider_log_entries(log)) == offset
    lifecycle("enable", "galgame")

    invalid = {"input": {**request["input"], "decisions": request["input"]["decisions"] + [{
        "conflict_id": max(item["id"] for item in preview["conflicts"]) + 1,
        "strategy": "keep_local", "decision_payload_json": {},
    }]}}
    rejected = cli.run(args, json.dumps(invalid))
    assert rejected["exit_code"] != 0 and "源同步冲突不存在" in command_error(rejected)["message"], rejected
    assert len(provider_log_entries(log)) == offset

    sql = isolated_project_sql(database, project_id)
    sql("""
        CREATE FUNCTION fixture_reject_galgame_sync_scene() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
          RAISE EXCEPTION 'fixture rejects Galgame source sync scene';
        END;
        $$;
        CREATE TRIGGER fixture_reject_galgame_sync_scene
        BEFORE UPDATE ON galgame_scene FOR EACH ROW
        WHEN (NEW.source_snapshot_chapter_id IS DISTINCT FROM OLD.source_snapshot_chapter_id)
        EXECUTE FUNCTION fixture_reject_galgame_sync_scene();
    """)
    try:
        failed = cli.run(args, json.dumps(request))
        assert failed["exit_code"] != 0, failed
        assert "fixture rejects Galgame source sync scene" in command_error(failed)["message"], command_error(failed)
        assert call("get_galgame_script", project) == previous
    finally:
        sql("""
            DROP TRIGGER fixture_reject_galgame_sync_scene ON galgame_scene;
            DROP FUNCTION fixture_reject_galgame_sync_scene();
        """)
    completed_requests = provider_log_entries(log)
    result = call("apply_source_sync_decisions", request, destructive=True)
    assert provider_log_entries(log) == completed_requests
    resolved, = (item for item in result["conflicts"] if item["id"] == conflict["id"])
    assert resolved["resolution_strategy"] == "regenerate_scene", resolved
    assert resolved["status"] == "obsolete", resolved
    decisions = int(sql("""
        SELECT count(*) FROM source_sync_decision d
        JOIN source_sync_conflict c ON c.id = d.conflict_id
        WHERE c.derived_project_id = :'project_id'::bigint AND c.status = 'obsolete'
          AND d.strategy = 'regenerate_scene' AND d.strategy = c.resolution_strategy;
    """))
    assert decisions == 1, decisions
    current = call("get_galgame_script", project)
    updated, = (detail["scene"] for detail in current["scenes"] if detail["scene"]["id"] == scene_id)
    assert updated["source_snapshot_chapter_id"] != target["source_snapshot_chapter_id"]
    assert [detail for detail in current["scenes"] if detail["scene"]["id"] != scene_id] == [
        detail for detail in previous["scenes"] if detail["scene"]["id"] != scene_id]
    calls = [item["body"] for item in provider_log_entries(log)[offset:]]
    names = [body["response_format"]["json_schema"]["name"] for body in calls]
    staging = ["galgame_character_staging"] * (2 if expect_correction else 1)
    assert names == ["chapter_media_adaptation_plan", "galgame_script_adaptation",
                     *staging, "galgame_visual_planning"], names
    if expect_correction:
        assert any('"kind":"model_output_correction"' in message["content"]
                   for message in calls[3]["messages"] if isinstance(message.get("content"), str))
    report["galgame_source_sync"] = {
        "regenerated_scene_id": scene_id, "conflict_id": conflict["id"],
        "model_calls": names, "unselected_scenes_preserved": True,
        "disabled_requests_added": 0, "scene_rolled_back": True, "retry_requests_added": 0,
        "obsolete_line_decision_count": decisions, "invalid_batch_requests_added": 0,
    }


def verify_galgame_archive_import(cli, call, package, archives, report):
    assert not list(package.rglob("a4n-galgame-record-worker"))

    def upload(name, contents):
        return {"input": {"file_name": name, "data_base64": base64.b64encode(contents).decode()}}

    project_ids = []
    publication_receipts = 0
    for suffix, manifest_name, command in (
        ("a4n-family.zip", "a4n-project-family.json", "import_project_family_upload"),
        ("a4n-project.zip", "a4n-project-bundle.json", "import_project_bundle_upload"),
    ):
        archive_path = archives / f"galgame.{suffix}"
        contents = archive_path.read_bytes()
        payload = upload(archive_path.name, contents)
        if command == "import_project_bundle_upload":
            call("inspect_project_bundle_upload", payload)
        imported = call(command, payload)
        projects = imported if command == "import_project_family_upload" else imported["project_summaries"]
        game, = (project for project in projects if project["project_kind"] == "galgame")
        workspace = call("get_media_authoring_workspace", {"input": {"project_id": game["id"], "chapter_id": None}})
        assert any(item["record"]["kind"] == "galgame_branch_plan" for item in workspace["documents"])
        project_ids.append(game["id"])

        if command == "import_project_bundle_upload":
            root, = (project for project in projects if project["project_kind"] == "text")
            reexported = call("export_project_bundle_data", {"input": {
                "project_id": root["id"], "include_derived_projects": True,
            }})
            with ZipFile(io.BytesIO(base64.b64decode(reexported["data_base64"], validate=True))) as archive:
                history = json.loads(archive.read(manifest_name))["history"]
            for checkpoint in history["workflow_checkpoints"]:
                artifacts = checkpoint["artifacts_json"] or {}
                if checkpoint["step_key"] == "persist_script" and "original_publication_plan_sha256" in artifacts:
                    assert checkpoint["input_fingerprint_sha256"] is None
                    assert checkpoint["checkpoint_json"]["script_id"] == artifacts["galgame_script_id"]
                    publication_receipts += 1
            assert publication_receipts > 0

        tampered = io.BytesIO()
        with ZipFile(io.BytesIO(contents)) as archive, ZipFile(tampered, "w", ZIP_DEFLATED) as output:
            manifest = json.loads(archive.read(manifest_name))
            family = manifest if command == "import_project_family_upload" else manifest["family"]
            family["galgame_lines"][0]["line_index"] = 0
            for name in archive.namelist():
                output.writestr(name, json.dumps(manifest, ensure_ascii=False) if name == manifest_name else archive.read(name))
        before = call("list_projects", {"page": 1, "pageSize": 100})
        result = cli.run(["call", command, "--args", "-"], json.dumps(upload(archive_path.name, tampered.getvalue())))
        assert result["exit_code"] != 0 and "line_index 必须是正整数" in command_error(result)["message"]
        assert call("list_projects", {"page": 1, "pageSize": 100}) == before
    assert len(set(project_ids)) == 2
    report["galgame_archive_import"] = {
        "project_ids": project_ids, "galgame_worker_present": False,
        "publication_receipts": publication_receipts,
    }


def verify_canvas_media_publication(call, run, wait_for_status, database, provider_log):
    results = {}
    for kind, config in (("image", {"width": 1024, "height": 1024}),
                         ("video", {"input_mode": "text_only", "duration_secs": 1})):
        project = call("create_canvas_project", {"input": {"title": f"画布发布故障 {kind}", "description": ""}})
        project_id = project["id"]
        node_kind = f"Generate{kind.title()}Node"
        graph = call("save_canvas_graph", {"input": {"project_id": project_id, "expected_version": None,
            "graph": {"name": f"画布 {kind} 发布", "graph_kind": "video_studio", "nodes": [
                {"client_id": "source", "node_kind": "TextInputNode", "config_json": {"content": "A harbor at dawn."},
                 "position_json": {"x": 0, "y": 0}, "state": "idle"},
                {"client_id": "target", "node_kind": node_kind, "config_json": config,
                 "position_json": {"x": 220, "y": 0}, "state": "idle"},
            ], "edges": [{"source_client_id": "source", "target_client_id": "target",
                          "source_port": "text", "target_port": "text", "role": "context", "config_json": {}}]}}})
        node, = (node for node in graph["nodes"] if node["node_kind"] == node_kind)
        sql = isolated_project_sql(database, project_id)
        sql("""
            CREATE FUNCTION fixture_reject_canvas_media_reference() RETURNS trigger LANGUAGE plpgsql AS $$
            BEGIN
                RAISE EXCEPTION 'fixture rejects Canvas media reference';
            END;
            $$;
            CREATE TRIGGER fixture_reject_canvas_media_reference BEFORE UPDATE ON canvas_node FOR EACH ROW
            WHEN (NEW.state = 'completed' AND NEW.ref_type IN ('generated_image', 'generated_video'))
            EXECUTE FUNCTION fixture_reject_canvas_media_reference();
        """)
        snapshot_query = """
            SELECT json_build_object(
                'assets', (SELECT count(*) FROM media_asset WHERE project_id = :'project_id'::bigint),
                'images', (SELECT coalesce(json_agg(id ORDER BY id), '[]') FROM generated_image WHERE project_id = :'project_id'::bigint),
                'videos', (SELECT coalesce(json_agg(id ORDER BY id), '[]') FROM generated_video WHERE project_id = :'project_id'::bigint),
                'spec', (SELECT status FROM generation_spec WHERE project_id = :'project_id'::bigint),
                'node_ref', (SELECT n.ref_id FROM canvas_node n JOIN canvas_graph g ON g.id = n.graph_id
                             WHERE g.project_id = :'project_id'::bigint AND n.node_kind IN ('GenerateImageNode', 'GenerateVideoNode'))
            );
        """
        initial_calls = len(provider_log_entries(provider_log))
        try:
            started = call("run_canvas_graph", {"input": {"project_id": project_id, "graph_id": graph["graph"]["id"]}})
            workflow_id = started["workflow_run_id"]
            failed = wait_for_status(workflow_id, "failed")
            assert "fixture rejects Canvas media reference" in failed["run"]["error_message"], failed["run"]
            before_resume = json.loads(sql(snapshot_query))
        finally:
            sql("DROP TRIGGER fixture_reject_canvas_media_reference ON canvas_node; DROP FUNCTION fixture_reject_canvas_media_reference();")
        after_fault_calls = len(provider_log_entries(provider_log))
        assert after_fault_calls == initial_calls + 1, kind
        assert before_resume["node_ref"] is None and before_resume["spec"] == "failed", before_resume
        generated, = before_resume[f"{kind}s"]
        run(["workflow", "resume", str(workflow_id)], f"resume Canvas {kind} publication")
        completed = wait_for_status(workflow_id, "completed")
        checkpoint, = (row for row in completed["checkpoints"] if row["step_key"] == f"canvas_node:{node['id']}")
        assert checkpoint["artifacts_json"][f"generated_{kind}_id"] == generated, checkpoint
        after_resume = json.loads(sql(snapshot_query))
        assert after_resume == {**before_resume, "assets": 1, "node_ref": generated, "spec": "completed"}, after_resume
        assert len(provider_log_entries(provider_log)) == after_fault_calls, "resuming publication called the provider again"
        results[kind] = {"before_resume": before_resume, "after_resume": after_resume, "new_calls_on_resume": 0}
    return results


def verify_canvas_edits(call, run, wait_for_status, database, project_id, source_video_id, probe_gate):
    graph = call("save_canvas_graph", {"input": {"project_id": project_id, "expected_version": None,
        "graph": {"name": "编辑发布验收", "graph_kind": "video_studio", "nodes": [
            {"client_id": name, "node_kind": node_kind, "config_json": config,
             "ref_type": "generated_video" if name == "source" else None,
             "ref_id": source_video_id if name == "source" else None,
             "position_json": {"x": index * 220, "y": 0}, "state": "idle"}
            for index, (name, node_kind, config) in enumerate([
                ("source", "VideoInputNode", {}), ("trim", "TrimVideoNode", {"start_secs": 0.0, "end_secs": 0.25}),
                ("frame", "ExtractFrameNode", {"frame_kind": "first"}), ("assemble", "AssembleVideoNode", {}),
            ])
        ], "edges": [
            {"source_client_id": "source", "target_client_id": target, "source_port": "video",
             "target_port": "video", "role": "source_video", "config_json": {}} for target in ("trim", "frame")
        ] + [
            {"source_client_id": name, "target_client_id": "assemble", "source_port": "video",
             "target_port": "clip", "role": "assembly_clip", "config_json": {"order_index": index}}
            for index, name in enumerate(("source", "trim"), 1)
        ]}}})
    sql = isolated_project_sql(database, project_id)
    def assets():
        return int(sql("SELECT count(*) FROM media_asset WHERE project_id = :'project_id'::bigint;"))
    initial_assets = assets()
    sql("""
        CREATE FUNCTION fixture_reject_canvas_trim_reference() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            RAISE EXCEPTION 'fixture rejects Canvas edit reference';
        END;
        $$;
        CREATE TRIGGER fixture_reject_canvas_trim_reference BEFORE UPDATE ON canvas_node FOR EACH ROW
        WHEN (NEW.node_kind = 'TrimVideoNode' AND NEW.state = 'completed')
        EXECUTE FUNCTION fixture_reject_canvas_trim_reference();
    """)
    try:
        started = call("run_canvas_graph", {"input": {"project_id": project_id, "graph_id": graph["graph"]["id"]}})
        run_id = started["workflow_run_id"]
        failed = wait_for_status(run_id, "failed")
        assert "fixture rejects Canvas edit reference" in failed["run"]["error_message"], failed["run"]
        asset_delta = assets() - initial_assets
        trim_id = int(sql("SELECT max(id) FROM generated_video WHERE project_id = :'project_id'::bigint AND video_type = 'trimmed_clip';"))
    finally:
        sql("DROP TRIGGER fixture_reject_canvas_trim_reference ON canvas_node; DROP FUNCTION fixture_reject_canvas_trim_reference();")
    run(["workflow", "resume", str(run_id)], "resume Canvas edit publication")
    complete = wait_for_status(run_id, "completed")
    artifacts = {row["step_key"]: row["artifacts_json"] for row in complete["checkpoints"] if row["artifacts_json"]}
    edited = {node["node_kind"]: artifacts[f"canvas_node:{node['id']}"] for node in graph["nodes"]
              if node["node_kind"] != "VideoInputNode"}
    assert edited["ExtractFrameNode"]["generated_image_id"] > 0
    assert edited["AssembleVideoNode"]["media_asset_id"] > 0
    assert int(sql("SELECT count(*) FROM assembly_clip c JOIN assembly_timeline t ON t.id=c.timeline_id WHERE t.project_id = :'project_id'::bigint;")) == 2
    assemble, = (node for node in graph["nodes"] if node["node_kind"] == "AssembleVideoNode")
    fault = probe_gate / "fail-assembly-probe"
    fault.touch()
    try:
        started = call("run_canvas_node", {"input": {"project_id": project_id,
                       "graph_id": graph["graph"]["id"], "node_id": assemble["id"]}})
        failed = wait_for_status(started["workflow_run_id"], "failed")
        assert "fixture rejects Canvas assembly audio probe" in failed["run"]["error_message"], failed["run"]
    finally:
        fault.unlink()
    assembly_status = sql("""
        SELECT status FROM generated_video
        WHERE project_id = :'project_id'::bigint AND video_type = 'canvas_assembly'
        ORDER BY id DESC LIMIT 1;
    """)
    assert assembly_status == "failed", assembly_status
    return {"asset_delta_on_failure": asset_delta, "initial_trim_id": trim_id,
            "published_trim_id": edited["TrimVideoNode"]["generated_video_id"],
            "edited_nodes": sorted(edited), "assembly_probe_failure_status": assembly_status}


def verify_canvas_result_publication(call, run, wait_for_status, database):
    project = call("create_canvas_project", {"input": {"title": "画布输出事务验收"}})
    text = "海面仍然亮着。"
    graph = call("save_canvas_graph", {"input": {"project_id": project["id"], "graph": {
        "name": "输出与探针", "graph_kind": "video_studio", "nodes": [
            {"client_id": name, "node_kind": kind, "config_json": config,
             "position_json": {"x": index * 220, "y": 0}, "state": "idle"}
            for index, (name, kind, config) in enumerate((
                ("source", "TextInputNode", {"content": text}),
                ("probe", "TextProbeNode", {}),
                ("output", "TextOutputNode", {"title": "保存的字幕"}),
            ))
        ], "edges": [
            {"source_client_id": "source", "target_client_id": target, "source_port": "text",
             "target_port": "text", "role": "context", "config_json": {}}
            for target in ("probe", "output")
        ],
    }}})
    scope = {"project_id": project["id"], "graph_id": graph["graph"]["id"]}
    probe, = (node for node in graph["nodes"] if node["node_kind"] == "TextProbeNode")
    output, = (node for node in graph["nodes"] if node["node_kind"] == "TextOutputNode")
    source, = (node for node in graph["nodes"] if node["node_kind"] == "TextInputNode")
    probe_run = call("run_canvas_node", {"input": {**scope, "node_id": probe["id"]}})
    probe_step, = wait_for_status(probe_run["workflow_run_id"], "completed")["checkpoints"]
    assert probe_step["artifacts_json"]["text"] == text
    probe_input = {**scope, "node_id": probe["id"], "graph_version": graph["graph"]["version"],
                   "source_node_ids": [source["id"]], "data_type": "text"}
    assert probe_step["input_fingerprint_json"] == probe_input, probe_step
    output_input = {**probe_input, "node_id": output["id"], "generated_image_id": None,
                    "generated_video_id": None, "media_asset_id": None}

    sql = isolated_project_sql(database, project["id"])
    def text_asset_ids():
        return json.loads(sql("""
            SELECT COALESCE(json_agg(id ORDER BY id), '[]')
            FROM canvas_text_asset WHERE project_id = :'project_id'::bigint;
        """))

    sql("""
        CREATE FUNCTION fixture_reject_canvas_text_output() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            RAISE EXCEPTION 'fixture rejects Canvas text output reference';
        END;
        $$;
        CREATE TRIGGER fixture_reject_canvas_text_output BEFORE UPDATE ON canvas_node FOR EACH ROW
        WHEN (NEW.node_kind = 'TextOutputNode' AND NEW.state = 'completed')
        EXECUTE FUNCTION fixture_reject_canvas_text_output();
    """)
    try:
        output_run = call("run_canvas_node", {"input": {**scope, "node_id": output["id"]}})
        run_id = output_run["workflow_run_id"]
        failed = wait_for_status(run_id, "failed")
        assert "fixture rejects Canvas text output reference" in failed["run"]["error_message"]
        failed_step, = failed["checkpoints"]
        assert failed_step["input_fingerprint_json"] == output_input, failed_step
        failed_asset_ids = text_asset_ids()
    finally:
        sql("DROP TRIGGER fixture_reject_canvas_text_output ON canvas_node; DROP FUNCTION fixture_reject_canvas_text_output();")
    run(["workflow", "resume", str(run_id)], "resume Canvas text output publication")
    step, = wait_for_status(run_id, "completed")["checkpoints"]
    assert step["input_fingerprint_json"] == output_input, step
    artifact = step["artifacts_json"]
    assert artifact["text"] == text and artifact["title"] == "保存的字幕"
    return {"failed_asset_ids": failed_asset_ids, "assets_after_resume": text_asset_ids(),
            "published_asset_id": artifact["canvas_text_asset_id"], "probe_observed": text}


def verify_canvas_import_registration(cli, database, data, project_id, image_base64, video_base64):
    sql = isolated_project_sql(database, project_id)

    def snapshot():
        return json.loads(sql("""
            SELECT json_build_object(
                'assets', ARRAY(SELECT id FROM media_asset WHERE project_id = :'project_id'::bigint ORDER BY id),
                'image', ARRAY(SELECT file_path FROM generated_image
                               WHERE project_id = :'project_id'::bigint ORDER BY id),
                'video', ARRAY(SELECT file_path FROM generated_video
                               WHERE project_id = :'project_id'::bigint ORDER BY id));
        """))

    sql("""
        CREATE FUNCTION fixture_reject_canvas_import() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            RAISE EXCEPTION 'fixture rejects Canvas import registration';
        END;
        $$;
    """)
    outcomes = {}
    try:
        for outcome, trigger in (
            ("rolled_back", "TRIGGER fixture_import_registration BEFORE INSERT ON media_asset"),
            ("commit_error", "CONSTRAINT TRIGGER fixture_import_registration AFTER INSERT ON media_asset "
                             "DEFERRABLE INITIALLY DEFERRED"),
        ):
            sql(f"""
                CREATE {trigger}
                FOR EACH ROW WHEN (NEW.project_id = :'project_id'::bigint AND NEW.origin = 'imported')
                EXECUTE FUNCTION fixture_reject_canvas_import();
            """)
            try:
                outcomes[outcome] = {}
                for kind, file_name, mime_type, content in (
                    ("image", "registration.png", "image/png", image_base64),
                    ("video", "registration.mp4", "video/mp4", video_base64),
                ):
                    before = snapshot()
                    result = cli.run(["call", "import_canvas_media", "--args", "-"], json.dumps({"input": {
                        "project_id": project_id, "media_kind": kind, "file_name": file_name,
                        "mime_type": mime_type, "data_base64": content,
                    }}))
                    assert result["exit_code"] != 0, result["stdout"]
                    message = command_error(result)["message"]
                    assert "fixture rejects Canvas import registration" in message, message
                    after = snapshot()
                    assert after["assets"] == before["assets"], after
                    if outcome == "rolled_back":
                        assert after == before, after
                    else:
                        paths = set(after[kind]) - set(before[kind])
                        path, = paths
                        assert after == {**before, kind: [*before[kind], path]}, after
                        assert (data / path).is_file(), path
                    outcomes[outcome][kind] = {"retained_uploads": len(after[kind]) - len(before[kind]),
                                               "registered_assets": len(after["assets"]) - len(before["assets"])}
            finally:
                sql("DROP TRIGGER fixture_import_registration ON media_asset;")
    finally:
        sql("DROP FUNCTION fixture_reject_canvas_import();")
    return outcomes


def canvas_probe_gate(report_dir):
    gate = report_dir / "probe-gate"
    gate.mkdir()
    executable = shutil.which("ffprobe")
    assert executable, "Canvas acceptance requires ffprobe"
    ffprobe = gate / "ffprobe"
    ffprobe.write_text(f"""#!{sys.executable}
import os
import sys
import time
from pathlib import Path

gate = Path(__file__).resolve().parent
path = Path(sys.argv[-1])
if "a:0" in sys.argv and "csv=p=0" in sys.argv and (gate / "fail-assembly-probe").exists():
    sys.exit("fixture rejects Canvas assembly audio probe")
if path.name.startswith(".canvas_video_") and (gate / "armed").exists():
    (gate / "entered").write_text(str(path))
    deadline = time.monotonic() + 25
    while not (gate / "release").exists():
        if time.monotonic() >= deadline:
            sys.exit("fixture Canvas probe gate timed out")
        time.sleep(0.02)
os.execv({executable!r}, [{executable!r}, *sys.argv[1:]])
""")
    ffprobe.chmod(0o700)
    return gate


def verify_canvas_video_file_publication(call, run, lifecycle, wait_for_status, wait_for_startup,
                                         database, package, data, scope, provider_log, probe_gate):
    project_id = scope["project_id"]
    sql = isolated_project_sql(database, project_id)
    video_dir = data / "projects" / str(project_id) / "videos"
    saved = {path: hashlib.sha256(path.read_bytes()).hexdigest()
             for path in video_dir.glob("canvas_video_*")}
    before = len(provider_log_entries(provider_log))

    def videos_for(run_id):
        rows = json.loads(sql("""
            SELECT COALESCE(json_agg(json_build_object(
                'id', id, 'status', status, 'file_path', file_path, 'provider_job_id', provider_job_id,
                'workflow_run_id', metadata_json->'canvas'->'workflow_run_id')), '[]')
            FROM generated_video WHERE project_id = :'project_id'::bigint AND metadata_json->'canvas' IS NOT NULL;
        """))
        return [row for row in rows if row["workflow_run_id"] == run_id]

    def kill_component(name):
        def matches(process):
            binary = current_executable(process)
            return binary is not None and binary.name == name and binary.is_relative_to(package)

        process, = (entry for entry in Path("/proc").glob("[0-9]*") if matches(entry))
        descriptor = os.pidfd_open(int(process.name))
        try:
            assert matches(process)
            signal.pidfd_send_signal(descriptor, signal.SIGKILL)
        finally:
            os.close(descriptor)

    def reservation_count(path):
        return int(sql("""
            SELECT count(*) FROM project_cleanup_outbox
            WHERE project_id = :'project_id'::bigint AND dedupe_key LIKE 'canvas-video-publication:%'
            AND payload_json->'paths' ? :'path';
        """, path=path.relative_to(data).as_posix()))

    def reclaim_file(orphan):
        assert reservation_count(orphan) == 1, orphan
        sql("""
            UPDATE project_cleanup_outbox SET next_attempt_at = clock_timestamp()
            WHERE project_id = :'project_id'::bigint AND dedupe_key LIKE 'canvas-video-publication:%'
            AND payload_json->'paths' ? :'path';
        """, path=orphan.relative_to(data).as_posix())
        deadline = time.monotonic() + 45
        while orphan.exists() and time.monotonic() < deadline:
            time.sleep(0.2)
        assert not orphan.exists(), orphan
        assert all(hashlib.sha256(path.read_bytes()).hexdigest() == digest for path, digest in saved.items())

    sql("""
        CREATE FUNCTION fixture_canvas_video_ledger() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            RAISE EXCEPTION 'fixture aborts Canvas video registration';
        END;
        $$;
        CREATE CONSTRAINT TRIGGER fixture_canvas_video_ledger AFTER INSERT ON generation_run
        DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
        WHEN (NEW.project_id = :'project_id'::bigint AND NEW.step_key = 'generate_canvas_video')
        EXECUTE FUNCTION fixture_canvas_video_ledger();
    """)
    try:
        rejected = call("run_canvas_graph", {"input": scope})["workflow_run_id"]
        failure = wait_for_status(rejected, "failed")
        assert "fixture aborts Canvas video registration" in failure["run"]["error_message"], failure
        assert not videos_for(rejected), videos_for(rejected)
        assert len(provider_log_entries(provider_log)) == before
    finally:
        sql("DROP FUNCTION fixture_canvas_video_ledger() CASCADE;")

    (probe_gate / "armed").touch()
    try:
        staged_run = call("run_canvas_graph", {"input": scope})["workflow_run_id"]
        marker = probe_gate / "entered"
        deadline = time.monotonic() + 40
        while not marker.is_file() and time.monotonic() < deadline:
            time.sleep(0.05)
        assert marker.is_file(), "Canvas video did not reach its deferred probe"
        staged = Path(marker.read_text())
        assert staged.is_file() and staged.is_relative_to(data), staged
        staged_video, = videos_for(staged_run)
        assert staged_video["provider_job_id"] and staged_video["file_path"] is None, staged_video
        assert reservation_count(staged) == 1, staged
        run(["health"], "Core remains available while Media probes a staged video")
        kill_component("a4n-control")
    finally:
        (probe_gate / "release").touch()
        (probe_gate / "armed").unlink()
    run(["local", "stop", "--force"], "stop after killing Control before staged video handoff")
    assert staged.is_file(), staged
    staged_bytes = staged.stat().st_size
    run(["local", "start"], "restart with the staged Canvas video")
    wait_for_startup()
    lifecycle("disable", "canvas")
    reclaim_file(staged)
    lifecycle("enable", "canvas")
    run(["workflow", "resume", str(staged_run)], "resume the original provider job after staged video cleanup")
    wait_for_status(staged_run, "completed")
    staged_published, = videos_for(staged_run)
    assert staged_published["id"] == staged_video["id"] and staged_published["status"] == "completed"
    assert staged_published["provider_job_id"] == staged_video["provider_job_id"], staged_published
    assert len(provider_log_entries(provider_log)) == before + 1
    before += 1
    saved[data / staged_published["file_path"]] = hashlib.sha256(
        (data / staged_published["file_path"]).read_bytes()
    ).hexdigest()

    sql("""
        CREATE FUNCTION fixture_canvas_video_commit() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            PERFORM pg_sleep(8);
            RAISE EXCEPTION 'fixture aborts Canvas video commit';
        END;
        $$;
        CREATE CONSTRAINT TRIGGER fixture_canvas_video_commit AFTER UPDATE ON generated_video
        DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
        WHEN (NEW.project_id = :'project_id'::bigint AND NEW.status = 'completed'
              AND OLD.status <> 'completed' AND NEW.metadata_json->'canvas' IS NOT NULL)
        EXECUTE FUNCTION fixture_canvas_video_commit();
    """)
    try:
        run_id = call("run_canvas_graph", {"input": scope})["workflow_run_id"]
        deadline = time.monotonic() + 40
        while time.monotonic() < deadline:
            if sql("SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE wait_event = 'PgSleep');") == "t":
                orphan, = set(video_dir.glob("canvas_video_*")) - saved.keys()
                first, = videos_for(run_id)
                assert first["provider_job_id"] and first["file_path"] is None, first
                traces = sql("""
                    SELECT count(*) FROM generation_run_target t
                    JOIN generation_run r ON r.id = t.generation_run_id
                    JOIN video_provider_execution e ON e.video_id = t.target_id
                    WHERE t.target_table = 'generated_video' AND t.target_id = :'video_id'::bigint
                    AND r.project_id = :'project_id'::bigint AND r.step_key = 'generate_canvas_video';
                """, video_id=first["id"])
                assert traces == "1", traces
                kill_component("a4n-canvas-record-worker")
                break
            time.sleep(0.1)
        else:
            raise AssertionError("Canvas video did not reach its uncommitted publication")
    finally:
        sql("DROP FUNCTION fixture_canvas_video_commit() CASCADE;")

    wait_for_status(run_id, "failed")
    run(["health"], "Core is healthy after Canvas video publisher exits")
    lifecycle("disable", "canvas")
    orphan_path = orphan.relative_to(data).as_posix()
    assert videos_for(run_id) == [first], videos_for(run_id)
    reclaim_file(orphan)

    lifecycle("enable", "canvas")
    duplicate = sql("""
        INSERT INTO generated_video (
            project_id, video_type, workflow_mode, prompt, model, width, height, duration_secs,
            fps, status, provider_job_id, metadata_json, is_favorite, created_at, updated_at)
        SELECT project_id, video_type, workflow_mode, prompt, model, width, height, duration_secs,
            fps, status, provider_job_id || '-fixture', metadata_json, false, now(), now()
        FROM generated_video WHERE id = :'video_id'::bigint AND project_id = :'project_id'::bigint
        RETURNING id;
    """, video_id=first["id"])
    assert int(duplicate) > 0, duplicate
    try:
        run(["workflow", "resume", str(run_id)], "reject ambiguous Canvas video resume")
        failed = wait_for_status(run_id, "failed")
        assert "有多个历史视频提交" in failed["run"]["error_message"], failed["run"]
        assert len(provider_log_entries(provider_log)) == before + 1
    finally:
        sql("DELETE FROM generated_video WHERE id = :'duplicate'::bigint AND project_id = :'project_id'::bigint;",
            duplicate=duplicate)
    run(["workflow", "resume", str(run_id)], "resume Canvas video after publication rollback")
    wait_for_status(run_id, "completed")
    published, = videos_for(run_id)
    assert published["status"] == "completed" and published["file_path"] != orphan_path, published
    assert published["id"] == first["id"] and published["provider_job_id"] == first["provider_job_id"], published
    playback = call("load_video_playback_data", {"videoId": published["id"]})
    assert base64.b64decode(playback["data_base64"], validate=True)[4:8] == b"ftyp"
    assert len(provider_log_entries(provider_log)) == before + 1, "resume must reuse the existing supplier job"
    return {"workflow_run_id": run_id, "video_id": published["id"], "provider_job_id": published["provider_job_id"],
            "registration_rollback_before_provider_submission": True,
            "interrupted_staging": {
                "workflow_run_id": staged_run, "video_id": staged_video["id"],
                "provider_job_id": staged_video["provider_job_id"], "staged_bytes": staged_bytes,
                "removed_while_canvas_disabled": True, "new_provider_submissions_on_resume": 0,
            },
            "orphan_removed_while_canvas_disabled": True, "ambiguous_history_rejected": True,
            "new_provider_submissions_on_resume": 0}


def verify_canvas_audio_publication(cli, call, lifecycle, database, package, data, *,
                                    publisher="a4n-canvas-record-worker"):
    project_id = call("create_canvas_project", {"input": {"title": "音频发布验收"}})["id"]
    sql = isolated_project_sql(database, project_id)
    audio = io.BytesIO()
    with wave.open(audio, "wb") as wav:
        wav.setparams((1, 2, 8000, 0, "NONE", "not compressed"))
        wav.writeframes(bytes(4000))
    source = audio.getvalue()
    request = {"project_id": project_id, "media_kind": "audio", "file_name": "source.wav",
               "mime_type": "audio/wav", "data_base64": base64.b64encode(source).decode("ascii")}
    first = call("import_canvas_media", {"input": request})["asset"]
    path = package / "local-audio.wav"
    path.write_bytes(source)
    local = {"project_id": project_id, "media_kind": "audio", "file_path": str(path)}
    second = call("import_canvas_media", {"input": local})["asset"]
    assert first["id"] != second["id"]
    assert all(asset["checksum"] == hashlib.sha256(source).hexdigest()
               and asset["file_size"] == len(source) and asset["duration_secs"] == 0.25
               for asset in (first, second)), (first, second)
    saved = {data / asset["file_path"] for asset in (first, second)}
    directory = data / "projects" / str(project_id) / "audio"
    assert all(path.read_bytes() == source for path in saved)

    def assets():
        return json.loads(sql("""
            SELECT COALESCE(json_agg(id ORDER BY id), '[]') FROM media_asset
            WHERE project_id = :'project_id'::bigint AND media_kind = 'audio';
        """))

    def intents():
        return json.loads(sql("""
            SELECT COALESCE(json_agg(json_build_object('paths', payload_json->'paths', 'status', status) ORDER BY id), '[]')
            FROM project_cleanup_outbox WHERE project_id = :'project_id'::bigint
            AND dedupe_key LIKE 'canvas-audio-publication:%';
        """))

    before = assets()
    assert sorted((first["id"], second["id"])) == before
    sql("""
        CREATE FUNCTION fixture_wait_canvas_audio_commit() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            PERFORM pg_sleep(8);
            RAISE EXCEPTION 'fixture aborts Canvas audio commit';
        END;
        $$;
        CREATE CONSTRAINT TRIGGER fixture_wait_canvas_audio_commit AFTER INSERT ON media_asset
        DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
        WHEN (NEW.project_id = :'project_id'::bigint AND NEW.media_kind = 'audio')
        EXECUTE FUNCTION fixture_wait_canvas_audio_commit();
    """)
    try:
        workers = [int(entry.name) for entry in Path("/proc").glob("[0-9]*")
                   if (binary := current_executable(entry)) is not None
                   and binary.name == publisher and binary.is_relative_to(package)]
        pid, = workers
        with ThreadPoolExecutor(max_workers=1) as pool:
            pending = pool.submit(cli.run, ["call", "import_canvas_media", "--args", "-"],
                                  json.dumps({"input": request}))
            deadline = time.monotonic() + 25
            while not pending.done() and time.monotonic() < deadline:
                if sql("SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE wait_event = 'PgSleep');") == "t":
                    orphan, = {path for path in directory.glob("canvas_audio_*")} - saved
                    assert assets() == before
                    os.kill(pid, signal.SIGKILL)
                    break
                time.sleep(0.05)
            else:
                raise AssertionError("Canvas audio did not reach its uncommitted publication")
            assert pending.result(timeout=15)["exit_code"] != 0
    finally:
        sql("DROP FUNCTION fixture_wait_canvas_audio_commit() CASCADE;")

    assert assets() == before
    matching = [row for row in intents() if orphan.relative_to(data).as_posix() in row["paths"]]
    if matching:
        lifecycle("disable", "canvas")
        assert not any((exe := current_executable(entry)) is not None
                       and exe.name == publisher and exe.is_relative_to(package)
                       for entry in Path("/proc").glob("[0-9]*"))
        sql("""
            UPDATE project_cleanup_outbox SET next_attempt_at = clock_timestamp()
            WHERE project_id = :'project_id'::bigint AND dedupe_key LIKE 'canvas-audio-publication:%';
        """)
        deadline = time.monotonic() + 45
        while time.monotonic() < deadline:
            if not orphan.exists() and all(row["status"] == "completed" for row in intents()):
                break
            time.sleep(0.25)
        else:
            raise AssertionError(f"Canvas audio cleanup did not complete: {intents()}")
    return {"publisher": publisher, "aborted_file": orphan.name, "assets_preserved": assets() == before,
            "successful_files_preserved": all(path.is_file() for path in saved),
            "orphan_removed": not orphan.exists(), "cleanup_while_disabled": bool(matching),
            "remaining_staging_files": sorted(path.name for path in directory.glob(".canvas_audio_*"))}


def current_executable(process):
    try:
        return (process / "exe").readlink()
    except (FileNotFoundError, PermissionError, ProcessLookupError):
        return None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binaries-dir", type=Path, required=True)
    parser.add_argument("--runtime-dir", type=Path, help="shared libraries from the same Release build")
    parser.add_argument("--offline-capabilities", type=Path,
                        help="signed index and bundles trusted by the supplied Host")
    parser.add_argument("--managed-qdrant", action="store_true",
                        help="install and supervise the signed local Qdrant backend")
    parser.add_argument("--report-dir", type=Path, required=True)
    parser.add_argument("--with-vector", action="store_true", help="also verify RAG enable, rebuild and disable using Qdrant and a Mock embedding provider")
    parser.add_argument("--with-prompts", action="store_true", help="verify the standalone Prompt and LLM services, generation and model request history")
    parser.add_argument("--with-canvas", action="store_true", help="verify Canvas video generation and editing without the Video package")
    parser.add_argument("--with-galgame", action="store_true", help="verify the standalone Galgame installation")
    parser.add_argument("--galgame-publication-faults", action="store_true",
                        help="inject Galgame script and audio publication failures in the disposable database")
    parser.add_argument("--galgame-request-previews", action="store_true",
                        help="verify Galgame model previews before and after saved checkpoints")
    parser.add_argument("--galgame-text-execution", action="store_true",
                        help="verify automatic Galgame adaptation and one semantic model correction")
    parser.add_argument("--galgame-source-sync", action="store_true",
                        help="verify local Galgame scene regeneration after a source edit")
    parser.add_argument("--with-import", action="store_true", help="verify theme packages with the standalone External Import installation")
    parser.add_argument("--galgame-archives", type=Path,
                        help="export fixtures with --with-galgame or restore them with --with-import")
    args = parser.parse_args()
    media_package = "canvas" if args.with_canvas else "galgame" if args.with_galgame else None
    canvas_generation_packages = ("ai-workflow", "video-provider", "image-generation")
    if media_package and (args.with_vector or args.with_prompts or (args.with_canvas and args.with_galgame)):
        parser.error("Canvas and Galgame each test an independent installation")
    if args.with_import and (args.with_vector or args.with_prompts or media_package):
        parser.error("--with-import tests an independent installation")
    if args.galgame_archives and not (args.with_galgame or args.with_import):
        parser.error("--galgame-archives requires --with-galgame or --with-import")
    if args.galgame_publication_faults and not args.with_galgame:
        parser.error("--galgame-publication-faults requires --with-galgame")
    if args.galgame_request_previews and not args.with_galgame:
        parser.error("--galgame-request-previews requires --with-galgame")
    if args.galgame_text_execution and not args.with_galgame:
        parser.error("--galgame-text-execution requires --with-galgame")
    if args.galgame_source_sync and not args.with_galgame:
        parser.error("--galgame-source-sync requires --with-galgame")
    if args.offline_capabilities and not (args.with_vector or args.with_prompts or media_package or args.with_import):
        parser.error("--offline-capabilities requires a capability to test")
    if args.managed_qdrant and not (args.with_vector and args.offline_capabilities):
        parser.error("--managed-qdrant requires --with-vector and --offline-capabilities")
    database_url = os.environ.get("A4N_TEST_DATABASE_URL", "")
    database = urlsplit(database_url)
    if database.hostname != "127.0.0.1" or database.username != "a4n_test" or database.path != "/a4n_test":
        parser.error("run through run_with_test_database.py with its isolated a4n_test database")
    report_dir = safe_report_dir(args.report_dir)
    package = report_dir / "安装 前缀"
    binary_dir = package / "bin"
    runtime_dir = binary_dir / "services"
    runtime_dir.mkdir(parents=True)
    (package / ".env").write_text("")
    package_ids = ["vector-rag", "embedding-api"] if args.with_vector else ["core"]
    if args.with_prompts:
        package_ids.append("ai-workflow")
    if media_package:
        package_ids.append(media_package)
    if args.with_canvas and not args.offline_capabilities:
        package_ids.extend(canvas_generation_packages)
    if args.with_import:
        package_ids.append("external-import")
    package_set = "core" if args.offline_capabilities else ",".join(package_ids)
    if args.offline_capabilities:
        shutil.copytree(args.offline_capabilities, package / "capabilities")
    selection_args = ["ruby", str(ROOT / "scripts/release_manifest.rb"), "selection", "--package-set", package_set]
    selection = json.loads(subprocess.check_output(selection_args, text=True))
    hashes = {}
    source_hashes = {}
    for name in selection["tools"]:
        destination = binary_dir / name
        source = args.binaries_dir.resolve() / name
        with source.open("rb") as handle:
            source_hashes[name] = hashlib.file_digest(handle, "sha256").hexdigest()
        shutil.copy2(source, destination)
        if not args.runtime_dir:
            subprocess.run(["strip", "--strip-debug", str(destination)], check=True)
        hashes[name] = hashlib.sha256(destination.read_bytes()).hexdigest()
    if args.runtime_dir:
        for library in args.runtime_dir.iterdir():
            if library.name == "liba4n_db.so" or library.match("libstd-*.so"):
                shutil.copy2(library, runtime_dir / library.name)
    else:
        toolchain = Path(subprocess.check_output(["rustc", "--print", "target-libdir"], text=True).strip())
        for library in toolchain.glob("libstd-*.so"):
            shutil.copy2(library, runtime_dir / library.name)
    bundled_prompts = bool(args.with_prompts or media_package) and not args.offline_capabilities
    if bundled_prompts:
        shutil.copytree(ROOT / "prompts", package / "prompts")
    manifest_path = package / "release-manifest.json"
    subprocess.run(["ruby", str(ROOT / "scripts/release_manifest.rb"), "generate",
                    "--package-root", str(package), "--package", "a4n-server", "--target", "linux-x86_64",
                    "--package-set", package_set, "--output", str(manifest_path)], check=True)
    subprocess.run(["ruby", str(ROOT / "scripts/release_manifest.rb"), "verify",
                    "--package-root", str(package), "--manifest", str(manifest_path)], check=True)
    manifest = json.loads(manifest_path.read_text())
    data = package / "data"
    installed_lock_path = data / "packages/installed-packages.json"
    manifest_sha256 = hashlib.sha256(manifest_path.read_bytes()).hexdigest()
    replaced_core = package_set == "core" and not args.offline_capabilities
    previous_core_version = "0.0.9"
    previous_core_hash = "0" * 64
    secure_json(installed_lock_path, {
        "schema_version": 1,
        "packages": [{"id": name, "version": previous_core_version if replaced_core else manifest["version"],
                      "root": "builtin", "manifest_sha256": previous_core_hash if replaced_core else manifest_sha256}
                     for name in selection["packages"]],
    })
    env = {key: value for key, value in os.environ.items()
           if not key.startswith(("A4N_", "ORT_")) and key not in ("LD_LIBRARY_PATH", "DYLD_LIBRARY_PATH")}
    if args.with_canvas:
        probe_gate = canvas_probe_gate(report_dir)
        env["PATH"] = os.pathsep.join((str(probe_gate), env["PATH"]))
    password = secrets.token_urlsafe(24)
    ports = set()

    def port():
        value = free_port()
        while value in ports:
            value = free_port()
        ports.add(value)
        return value

    env.update({
        "A4N_DATABASE_URL": database_url, "A4N_JWT_SECRET": secrets.token_urlsafe(32),
        "A4N_PROVIDER_CREDENTIAL_KEY": base64.b64encode(secrets.token_bytes(32)).decode(),
        "A4N_CONTROL_ADDR": f"127.0.0.1:{port()}",
        "A4N_BOOTSTRAP_ADMIN_USERNAME": "core-package-e2e",
        "A4N_BOOTSTRAP_ADMIN_EMAIL": "core-package-e2e@example.invalid",
        "A4N_BOOTSTRAP_ADMIN_PASSWORD": password,
        "A4N_DATA_DIR": str(data), "A4N_CACHE_DIR": str(data / "cache"),
        "A4N_TEMP_DIR": str(data / "tmp"), "A4N_LOG_DIR": str(data / "logs"),
        "XDG_DATA_HOME": str(data / "xdg"),
        "TOKIO_WORKER_THREADS": "2", "RUST_LOG": os.environ.get("RUST_LOG", "warn"),
    })
    workers = json.loads((ROOT / "crates/process/a4n-process-catalog/worker-catalog.json").read_text())
    for worker in workers:
        if worker["name"] in selection["workers"]:
            env[worker["addr_env"]] = f"127.0.0.1:{port()}"
    cli = Cli(str(binary_dir / "a4n"), f"http://127.0.0.1:{port()}", package / "cli.json",
              package / "context.json", 60, env, cwd=package)
    report = {"success": False, "goal_complete": False, "binaries": hashes,
              "source_binaries": source_hashes,
              "packages": selection["packages"], "checks": [],
              "scope": "Linux programs and disposable PostgreSQL; model requests use a local Mock provider",
              "optional_installation": "offline signed bundles" if args.offline_capabilities else "prebundled fixture lock",
              "runtime_source": "packaged shared libraries" if args.runtime_dir else "local Rust toolchain"}
    processes = []

    def run(parts, label, stdin=None):
        envelope, result = checked(cli, parts, label, stdin)
        report["checks"].append({"name": label, "exit_code": result["exit_code"]})
        secure_json(report_dir / "report.json", report)
        return envelope["data"]

    def call(command, value, *, destructive=False):
        parts = ["call", command]
        if destructive:
            parts.append("--allow-destructive")
        return run([*parts, "--args", "-"], command, json.dumps(value, ensure_ascii=False))

    def verify_provider_request_history(workflow, project_id, first_request, endpoint):
        observed, = provider_log_entries(report_dir / "provider.jsonl")[first_request:]
        assert observed["path"] == urlsplit(provider_url).path + endpoint, observed["path"]
        usage = call("get_model_usage_report", {"input": {"projectId": project_id, "days": 1, "limit": 20}})
        entry, = (row for row in usage["recent"] if row["workflow"] == workflow)
        assert entry["requestAvailable"] and entry["status"] == "completed"
        snapshot = call("get_model_usage_request", {"input": {"id": entry["id"]}})
        assert snapshot["requestJson"] == observed["body"], "saved body differs from the actual provider request"
        return entry["id"]

    def reset_and_resume(project_id):
        scope = {"projectId": project_id}
        before = call("get_project", scope)["content_revision"]
        reset = call("reset_project_generated_data", scope, destructive=True)
        assert reset["status"] == "completed" and reset["database_committed"], reset
        assert call("list_chapters", scope) == []
        run(["local", "stop"], "stop after project reset with RAG unavailable")
        run(["local", "start"], "restart after project reset with RAG unavailable")
        assert call("get_project", scope)["content_revision"] == before + 1
        text = "潮水退去以后，渔夫在石堤上捡到一把青铜钥匙。"
        chapter = call("import_chapter", {"input": {"project_id": project_id, "chapter_number": 1,
                                                   "title": "青铜钥匙", "content": text}})
        assert chapter["material_sync"]["content_index"] == "pending", chapter
        assert call("list_chapters", scope)[0]["content"] == text
        return text

    def lifecycle(action, package_id, expected="completed"):
        operation_id = str(uuid.uuid4())
        run(["call", "start_package_lifecycle", "--allow-destructive", "--args", "-"],
            action + " " + package_id, json.dumps({"input": {
                "package_id": package_id, "action": action, "operation_id": operation_id}}))
        return wait_lifecycle(operation_id, expected)

    def wait_lifecycle(operation_id, expected="completed"):
        for _ in range(100):
            result = call("get_package_operation", {"input": {"operation_id": operation_id}})
            if result["state"] in {"completed", "failed", "cancelled"}:
                assert result["state"] == expected, result
                return result
            time.sleep(0.1)
        raise AssertionError("package lifecycle did not complete")

    def package_installation(package_id):
        overview = call("get_package_overview", {})
        return next(item["installation"] for item in overview if item["package_id"] == package_id)

    def read_frontend(path):
        token = json.loads(cli.config.read_text())["access_token"]
        request = Request(f"{cli.server}/api/{path}", headers={"Authorization": f"Bearer {token}"})
        with urlopen(request, timeout=15) as response:
            return json.load(response)

    available_versions = {}

    def install_offline(package_id):
        run(["package", "install", package_id, "--version", available_versions[package_id], "--yes"],
            f"install signed {package_id}")

    def canvas_workflow(run_id):
        detail, _ = checked(cli, ["workflow", "show", str(run_id)], "read Canvas workflow")
        return detail["data"]

    def wait_for_canvas_status(run_id, expected):
        for _ in range(125):
            detail = canvas_workflow(run_id)
            status = detail["run"]["status"]
            if status == expected:
                return detail
            assert status in {"pending", "running"}, detail["run"]
            time.sleep(0.4)
        raise AssertionError(f"Canvas workflow {run_id} did not reach {expected}")

    def wait_for_canvas_completion(run_id):
        return wait_for_canvas_status(run_id, "completed")

    def qdrant_pids():
        found = []
        for process in Path("/proc").glob("[0-9]*"):
            try:
                binary = (process / "exe").readlink()
            except (FileNotFoundError, PermissionError, ProcessLookupError):
                continue
            if binary.is_relative_to(package) and binary.name.removesuffix(" (deleted)") == "qdrant":
                found.append(int(process.name))
        return found

    def wait_for_qdrant(previous=None):
        for _ in range(250):
            pids = qdrant_pids()
            assert len(pids) <= 1, pids
            if pids and pids[0] != previous:
                overview, _ = checked(cli, ["package", "overview"], "wait for RAG health")
                rag = next(item for item in overview["data"] if item["package_id"] == "vector-rag")
                if rag["health"] == "healthy":
                    return pids[0]
            time.sleep(0.1)
        raise AssertionError("RAG did not start a healthy local Qdrant process")

    def qdrant_storage_hashes():
        storage = data / "qdrant/storage"
        hashes = {}
        for path in storage.rglob("*"):
            if path.is_file():
                with path.open("rb") as handle:
                    hashes[path.relative_to(storage).as_posix()] = hashlib.file_digest(handle, "sha256").hexdigest()
        return hashes

    try:
        assert (package / "prompts").exists() == bundled_prompts
        assert not any("onnxruntime" in path.name for path in package.rglob("*"))
        assert "a4n-embedding-local-service" not in hashes
        if args.with_vector:
            if not args.managed_qdrant:
                qdrant_http, qdrant_grpc = port(), port()
                env["A4N_QDRANT_URL"] = f"http://127.0.0.1:{qdrant_grpc}"
                secure_json(report_dir / "qdrant.yaml", {
                    "storage": {"storage_path": str(data / "qdrant"), "snapshots_path": str(data / "qdrant-snapshots")},
                    "service": {"host": "127.0.0.1", "http_port": qdrant_http, "grpc_port": qdrant_grpc},
                    "telemetry_disabled": True})
                qdrant, log = start_process([str(ROOT / "tools/qdrant/bin/qdrant"), "--config-path", str(report_dir / "qdrant.yaml")],
                                           cwd=package, env=env, log_path=report_dir / "qdrant.log")
                processes.append((qdrant, log))
                wait_http(f"http://127.0.0.1:{qdrant_http}/healthz", process=qdrant, timeout=30)
        if args.with_vector or args.with_prompts or media_package:
            provider_port = port()
            provider_url = f"http://127.0.0.1:{provider_port}/v1"
            provider, log = start_process(["python3", str(ROOT / "scripts/tests/mock_openai_provider.py"),
                                           "--port", str(provider_port), "--log", str(report_dir / "provider.jsonl"),
                                           "--embedding-dimension", "384"], cwd=package, env=env, log_path=report_dir / "provider.log")
            processes.append((provider, log))
            wait_http(f"http://127.0.0.1:{provider_port}/health", process=provider, timeout=15)
        if not args.with_vector:
            assert not {"a4n-agent-worker", "a4n-rag-service", "a4n-embedding-service",
                        "a4n-embedding-api-service"} & set(hashes)
        assert ("a4n-image-service" in hashes) == bool(media_package and not args.offline_capabilities)
        run(["local", "start"], "start selected programs")
        run(["health"], "Core health")
        run(["capabilities", "check"], "CLI Host contract")
        run(["auth", "login", "--username", "core-package-e2e", "--password-stdin"], "Core login", password + "\n")
        wait_package_startup(cli)
        if args.offline_capabilities or not args.with_prompts:
            backup = call("export_all_configs_json", {})
            assert json.loads(backup)["prompts_modified"] == []
            call("import_all_configs", {"input": {"settings_json": backup, "overwrite": False}}, destructive=True)
        if args.offline_capabilities:
            available = run(["package", "available", "--refresh"], "load offline signed index")
            available_versions.update({item["package_id"]: item["version"] for item in available["packages"]})
        if args.offline_capabilities and args.with_vector:
            assert package_installation("vector-rag") == "missing"
            install_offline("vector-rag")
            if args.managed_qdrant:
                assert not qdrant_pids()
                assert "本机 Qdrant" in lifecycle("enable", "vector-rag", expected="failed")["error"]
                run(["health"], "Core remains healthy after missing vector storage")
                install_offline("qdrant-local")
                lifecycle("enable", "qdrant-local")
                assert not qdrant_pids(), "enabling storage alone started a process"
                old_disable = lifecycle("disable", "qdrant-local")["operation_id"]
                lifecycle("enable", "qdrant-local")
            lifecycle("enable", "vector-rag")
            if args.managed_qdrant:
                first_qdrant = wait_for_qdrant()
                repeated = run(["call", "start_package_lifecycle", "--allow-destructive", "--args", "-"],
                               "repeat the previous storage disable", json.dumps({"input": {
                                   "package_id": "qdrant-local", "action": "disable", "operation_id": old_disable}}))
                assert repeated["state"] == "completed" and qdrant_pids() == [first_qdrant]
            assert package_installation("embedding-api") == "missing"
        elif args.with_vector:
            lifecycle("disable", "embedding-api")
        if media_package and not args.offline_capabilities:
            generation = canvas_generation_packages if args.with_canvas else ("image-generation", "ai-workflow")
            for package_id in (media_package, *generation):
                lifecycle("disable", package_id)
        if args.with_prompts and not args.offline_capabilities:
            lifecycle("disable", "ai-workflow")
        if args.with_import and not args.offline_capabilities:
            lifecycle("disable", "external-import")
        run(["doctor", "--strict"], "Vector strict doctor" if args.with_vector else "Core strict doctor without Qdrant")
        overview = call("get_package_overview", {})
        core_ids = {"platform", "novel-management", "export"}
        assert all(item["host_state"] == "enabled" for item in overview if item["package_id"] in core_ids)
        for item in overview:
            if item["package_id"] in core_ids:
                assert item["installed_version"] == manifest["version"], item
        if replaced_core:
            current_lock = json.loads(installed_lock_path.read_text())
            assert all(entry["manifest_sha256"] == manifest_sha256 for entry in current_lock["packages"])
        enabled_ids = core_ids | ({"vector-rag"} if args.with_vector else set())
        if args.managed_qdrant:
            enabled_ids.add("qdrant-local")
        assert all(item["host_state"] == ("enabled" if item["package_id"] in enabled_ids else "disabled")
                   for item in overview), overview
        project = run(["project", "create", "--title", "Core 独立创作验收", "--project-type", "novel_long"], "Core create project")
        if package_set == "core" and not args.offline_capabilities:
            assert package_installation("agent") == "missing"
            verify_agent_drain(call, lifecycle, database, project["id"])
        original = "夜雨里，林岚在旧车站找到一只停在七分钟前的钟。"
        imported = call("import_chapter", {"input": {"project_id": project["id"], "chapter_number": 1,
                                                    "title": "旧钟", "content": original}})
        report["chapter_sync"] = {key: imported.get(key) for key in ("derived_sync_status", "derived_sync_error", "material_sync")}
        assert imported["derived_sync_status"] == "completed", report["chapter_sync"]
        assert imported["derived_sync_error"] is None
        assert imported["material_sync"]["content_index"] == "pending"
        assert imported["derived_sync_can_resume"] is False
        waiting = run(["workflow", "show", str(imported["derived_sync_workflow_run_id"])], "durable optional index checkpoint")
        assert waiting["run"]["status"] == "interrupted"
        assert waiting["run"]["current_step_key"] == "chapter_content_sync.waiting_rag"
        assert any(cp["step_key"] == "chapter_content_sync.postprocess" and cp["status"] == "completed" for cp in waiting["checkpoints"])
        chapter = call("list_chapters", {"projectId": project["id"]})[0]
        assert chapter["content"] == original
        edited = original + "\n\n她记下时间，把怀表放回口袋。"
        updated = call("update_chapter_content", {"input": {"chapter_id": chapter["id"], "expected_revision": chapter["edit_revision"],
                                                            "content": edited, "title": chapter["title"]}})
        assert updated["derived_sync_status"] == "completed" and updated["derived_sync_error"] is None
        assert updated["material_sync"]["content_index"] == "pending"
        assert call("list_chapters", {"projectId": project["id"]})[0]["content"] == edited
        exported = call("export_txt_data", {"input": {"project_id": project["id"]}, "taskId": "core-e2e-export"})
        assert edited in base64.b64decode(exported["data_base64"], validate=True).decode("utf-8")
        state = json.loads((package / "local.json").read_text())
        assert state["qdrant_pid"] is None
        run(["local", "stop"], "stop Core after saving")
        if args.managed_qdrant:
            assert not qdrant_pids(), "Host shutdown left Qdrant running"
        run(["local", "start"], "restart Core with deferred index")
        if args.managed_qdrant:
            qdrant_after_restart = wait_for_qdrant(first_qdrant)
        restored = call("list_chapters", {"projectId": project["id"]})[0]
        assert restored["content"] == edited
        assert restored["derived_sync_status"] == "completed" and restored["derived_sync_error"] is None
        assert restored["material_sync"]["content_index"] == "pending"
        if not args.with_vector:
            reset_and_resume(project["id"])
            scope = {"projectId": project["id"]}
            before = call("get_project", scope)
            if before["status"] != "writing":
                call("forward_project_status", {**scope, "target": "writing"})
            rewound = call("rollback_project_status", {**scope, "expectedFrom": "writing", "target": "draft"},
                           destructive=True)
            assert rewound["to"] == "draft" and not rewound["post_commit_errors"], rewound
            assert call("list_chapters", scope) == []
            assert call("get_project", scope)["content_revision"] == before["content_revision"] + 1
        else:
            snapshot = runtime_snapshot(provider_url, embedding_dimension=384)
            snapshot = {"schema_version": snapshot["schema_version"], "embedding": snapshot["embedding"],
                        "client_context": snapshot["client_context"]}
            secure_json(report_dir / "runtime.json", snapshot)
            if args.offline_capabilities:
                install_offline("embedding-api")
            lifecycle("enable", "embedding-api")
            configure_mock_models(cli, report_dir / "runtime.json")
            assert not provider_log_entries(report_dir / "provider.jsonl"), "enabling RAG triggered an unsolicited embedding request"
            indexed = call("rag_ingest_all", {"projectId": project["id"], "input": {"rebuild": True}, "taskId": "optional-index-first"})
            assert indexed["added_count"] > 0, indexed
            indexed_chapter = call("list_chapters", {"projectId": project["id"]})[0]
            assert indexed_chapter["material_sync"]["content_index"] == "completed", indexed_chapter
            search_args = {"projectId": project["id"], "input": {"query": "旧车站的怀表", "top_k": 5,
                            "chapter_number": None, "data_types": ["chapter"]}}
            assert call("rag_enhanced_search", search_args)["results"]
            lifecycle("disable", "embedding-api")
            calls_before_edit = len(provider_log_entries(report_dir / "provider.jsonl"))
            second_text = edited + "\n\n清晨，她发现钟面多出一道刻痕。"
            deferred = call("update_chapter_content", {"input": {"chapter_id": restored["id"],
                            "expected_revision": restored["edit_revision"], "content": second_text, "title": restored["title"]}})
            assert deferred["derived_sync_status"] == "completed" and deferred["material_sync"]["content_index"] == "pending"
            lifecycle("enable", "embedding-api")
            rejected = cli.run(["call", "rag_enhanced_search", "--args", json.dumps(search_args)])
            assert rejected["exit_code"] != 0, "stale index was readable after re-enable"
            assert "chapter_index_pending" in json.dumps(command_error(rejected)), command_error(rejected)
            assert len(provider_log_entries(report_dir / "provider.jsonl")) == calls_before_edit
            report["checks"].append({"name": "reject stale chapter index after re-enable",
                                      "exit_code": rejected["exit_code"], "expected_error": "chapter_index_pending"})
            call("rag_ingest_all", {"projectId": project["id"], "input": {"rebuild": False}, "taskId": "optional-index-second"})
            final = call("list_chapters", {"projectId": project["id"]})[0]
            assert final["content"] == second_text and final["material_sync"]["content_index"] == "completed"
            assert any(second_text in item["content"] for item in call("rag_enhanced_search", search_args)["results"])
            lifecycle("disable", "embedding-api")
            before_client_ingest = len(provider_log_entries(report_dir / "provider.jsonl"))
            prepared = call("rag_prepare_ingest_all", {"projectId": project["id"], "input": {"rebuild": True}})
            request = Request(provider_url + "/embeddings", method="POST", headers={"Content-Type": "application/json"},
                              data=json.dumps({"model": prepared["embedding_identity"]["model"],
                                               "input": [record["text"] for record in prepared["records"]]}).encode())
            with urlopen(request, timeout=15) as response:
                vectors = json.load(response)["data"]
            assert len(vectors) == len(prepared["records"])
            uploaded = [{"chunk_id": record["chunk_id"], "content_hash": record["content_hash"], "embedding": vector["embedding"]}
                        for record, vector in zip(prepared["records"], vectors)]
            call("rag_upload_ingest_embeddings", {"projectId": project["id"], "input": {
                "operation_trace_id": prepared["operation_trace_id"], "embedding_identity": prepared["embedding_identity"],
                "rebuild": True, "embeddings": uploaded}})
            assert len(provider_log_entries(report_dir / "provider.jsonl")) == before_client_ingest + 1
            lifecycle("enable", "embedding-api")
            assert any(second_text in item["content"] for item in call("rag_enhanced_search", search_args)["results"])
            requests = provider_log_entries(report_dir / "provider.jsonl")
            assert len(requests) == 6 and all(item["path"].endswith("/embeddings") for item in requests), requests
            report["mock_embedding_calls"] = len(requests)
            if args.offline_capabilities:
                assert package_installation("embedding-local") == "missing"
                assert not any("onnxruntime" in path.name for path in package.rglob("*"))
                install_offline("embedding-local")
                lifecycle("enable", "embedding-local")
                models = call("list_local_embedding_models", {})
                assert any(model["name"] == "BGESmallZHV15" for model in models)
                lifecycle("disable", "embedding-local")
                run(["package", "remove-bundle", "embedding-local", "--yes"], "remove local Embedding")
                assert package_installation("embedding-local") == "missing"
                assert not any("onnxruntime" in path.name for path in (data / "packages").rglob("*"))
                assert call("list_chapters", {"projectId": project["id"]})[0]["content"] == second_text
                assert call("rag_enhanced_search", search_args)["results"]
                assert len(provider_log_entries(report_dir / "provider.jsonl")) == 7
                report["mock_embedding_calls"] = 7

            lifecycle("disable", "vector-rag")
            calls_before_reset = len(provider_log_entries(report_dir / "provider.jsonl"))
            after_reset = reset_and_resume(project["id"])
            assert len(provider_log_entries(report_dir / "provider.jsonl")) == calls_before_reset
            lifecycle("enable", "vector-rag")
            rejected = cli.run(["call", "rag_enhanced_search", "--args", json.dumps(search_args)])
            assert rejected["exit_code"] != 0 and "project_index_pending" in json.dumps(command_error(rejected))
            report["checks"].append({"name": "reject pre-reset vectors after RAG re-enable",
                                      "exit_code": rejected["exit_code"], "expected_error": "project_index_pending"})
            rebuilt = call("rag_ingest_all", {"projectId": project["id"], "input": {"rebuild": False},
                                             "taskId": "optional-index-after-reset"})
            assert rebuilt["added_count"] > 0 and rebuilt["deleted_count"] == 0, rebuilt
            results = call("rag_enhanced_search", search_args)["results"]
            assert results and all(after_reset in item["content"] and edited not in item["content"] for item in results)
            second_text = after_reset
            report["mock_embedding_calls"] = len(provider_log_entries(report_dir / "provider.jsonl"))
            if args.managed_qdrant:
                qdrant_after_restart = wait_for_qdrant(qdrant_after_restart)
                assert qdrant_pids() == [qdrant_after_restart]
                os.kill(qdrant_after_restart, signal.SIGKILL)
                qdrant_after_crash = wait_for_qdrant(qdrant_after_restart)
                assert call("rag_enhanced_search", search_args)["results"]
                parent_pid = int(Path(f"/proc/{qdrant_after_crash}/stat").read_text().rsplit(")", 1)[1].split()[1])
                rag_binary = Path(f"/proc/{parent_pid}/exe").readlink()
                assert rag_binary.is_relative_to(package) and rag_binary.name == "a4n-rag-service"
                os.kill(parent_pid, signal.SIGKILL)
                qdrant_after_rag_crash = wait_for_qdrant(qdrant_after_crash)
                assert call("rag_enhanced_search", search_args)["results"]
                denied = cli.run(["call", "start_package_lifecycle", "--allow-destructive", "--args",
                                  json.dumps({"input": {"package_id": "qdrant-local", "action": "disable",
                                                       "operation_id": str(uuid.uuid4())}})])
                assert denied["exit_code"] != 0 and "先停用向量检索" in json.dumps(command_error(denied), ensure_ascii=False)
                qdrant_binary = Path(f"/proc/{qdrant_after_rag_crash}/exe").readlink()
                lifecycle("disable", "vector-rag")
                assert not qdrant_pids(), "RAG disable left Qdrant running"
                binary_size = qdrant_binary.stat().st_size
                try:
                    with qdrant_binary.open("ab") as binary:
                        binary.write(b"\0")
                    failure = lifecycle("enable", "vector-rag", expected="failed")
                    assert "SHA-256" in failure["error"] and "qdrant" in failure["error"], failure
                    assert not qdrant_pids(), "tampered Qdrant started"
                    run(["health"], "Core remains healthy after the Qdrant integrity check")
                finally:
                    with qdrant_binary.open("r+b") as binary:
                        binary.truncate(binary_size)
                lifecycle("enable", "vector-rag")
                last_qdrant = wait_for_qdrant(qdrant_after_rag_crash)
                assert call("rag_enhanced_search", search_args)["results"]
                lifecycle("disable", "vector-rag")
                storage_hashes = qdrant_storage_hashes()
                assert any(path.startswith("collections/") for path in storage_hashes)
                lifecycle("disable", "qdrant-local")
                run(["package", "remove-bundle", "qdrant-local", "--yes"], "remove local Qdrant")
                assert not qdrant_pids()
                assert not list((data / "packages").glob("bundles/*/bin/services/qdrant"))
                assert qdrant_storage_hashes() == storage_hashes
                assert call("list_chapters", {"projectId": project["id"]})[0]["content"] == second_text
                report["managed_qdrant"] = {
                    "pids": [first_qdrant, qdrant_after_restart, qdrant_after_crash, qdrant_after_rag_crash, last_qdrant],
                    "program_removed": True, "storage_preserved": True,
                    "storage_files_verified": len(storage_hashes), "tamper_rejected": True,
                }
                report["mock_embedding_calls"] = len(provider_log_entries(report_dir / "provider.jsonl"))
        if args.with_prompts:
            if args.offline_capabilities:
                assert package_installation("ai-workflow") == "missing"
                assert read_frontend("meta/frontend-modules") == {"schema_version": 3, "modules": []}
                install_offline("ai-workflow")
            lifecycle("enable", "ai-workflow")
            if args.offline_capabilities:
                modules = read_frontend("meta/frontend-modules")["modules"]
                module, = modules
                assert module["settings_tab"] == "prompt" and module["routes"] == []
                assert module["module_id"] == "prompt-settings" and module["package_id"] == "ai-workflow"
                query = urlencode({"manifest_sha256": module["manifest_sha256"]})
                artifact = read_frontend(f"capability-modules/prompt-settings?{query}")
                assert hashlib.sha256(artifact["manifest"].encode()).hexdigest() == module["manifest_sha256"]
                name = "frontend/prompt-settings/module.js"
                file = next(entry for entry in json.loads(artifact["manifest"])["files"] if entry["path"] == name)
                assert hashlib.sha256(artifact["source"].encode()).hexdigest() == file["sha256"]
                report["signed_prompt_settings"] = True
            assert package_installation("canvas") == "missing"
            draft_command = "generate_canvas_text_asset_draft"
            preview_command = "preview_canvas_text_asset_draft_request"
            import_command = "import_project_text_asset_upload"
            available = {item["command"]: item for item in call("list_package_command_availability", {
                "input": {"commands": [draft_command, preview_command, import_command]}})}
            assert all(available[name]["package_id"] == "ai-workflow" and available[name]["available"]
                       for name in (draft_command, preview_command)), available
            assert not available[import_command]["available"], available
            secure_json(report_dir / "text-model.json", text_model_snapshot(provider_url))
            configure_mock_models(cli, report_dir / "text-model.json")
            before_probe = len(provider_log_entries(report_dir / "provider.jsonl"))
            call("test_llm_config", {"configId": cli.model_config_ids["llm"], "scope": "personal"})
            probe_usage_id = verify_provider_request_history(
                "llm_connectivity_test", None, before_probe, "/chat/completions")
            draft_input = {"input": {"project_id": project["id"], "instruction": "补写钟楼里的镜头。"}}
            before_draft = len(provider_log_entries(report_dir / "provider.jsonl"))
            preview = call(preview_command, draft_input)
            assert preview["steps"][0]["prompt_name"] == "canvas_text_asset_draft", preview
            assert len(provider_log_entries(report_dir / "provider.jsonl")) == before_draft
            assert "钟楼窗外" in call(draft_command, draft_input)["content"]
            draft_usage_id = verify_provider_request_history(
                "canvas_text_asset_draft", project["id"], before_draft, "/chat/completions")
            definitions_report = report_dir / "prompt-definitions.json"
            result = subprocess.run([
                "python3", str(ROOT / "scripts/tests/run_custom_output_cli_e2e.py"),
                "--a4n", str(binary_dir / "a4n"), "--server", cli.server,
                "--username", "core-package-e2e", "--provider-url", provider_url,
                "--provider-log", str(report_dir / "provider.jsonl"),
                "--report", str(definitions_report),
            ], env={**env, "A4N_PASSWORD": password}, cwd=package, timeout=600, check=False)
            definitions = json.loads(definitions_report.read_text())
            assert result.returncode == 0 and definitions["success"], definitions.get("error", "prompt definition acceptance failed")
            report["prompt_definition_checks"] = len(definitions["checks"])
            lifecycle("disable", "ai-workflow")
            for usage_id in (probe_usage_id, draft_usage_id):
                call("get_model_usage_request", {"input": {"id": usage_id}})
            other_password = secrets.token_urlsafe(24)
            call("create_user", {"input": {"username": "request-history-outsider",
                "email": "request-history-outsider@example.invalid", "password": other_password, "role": "user"}})
            outsider = Cli(str(binary_dir / "a4n"), cli.server, package / "outsider.json",
                           package / "outsider-context.json", 60, env, cwd=package)
            checked(outsider, ["auth", "login", "--username", "request-history-outsider", "--password-stdin"],
                    "log in as unrelated account", other_password + "\n")
            for usage_id in (probe_usage_id, draft_usage_id):
                denied = outsider.run(["call", "get_model_usage_request", "--args", "-"],
                                      json.dumps({"input": {"id": usage_id}}))
                assert denied["exit_code"] != 0 and command_error(denied)["code"] in ("forbidden", "not_found")
            report["llm_request_history"] = {"probe_matches_wire": True, "draft_matches_wire": True,
                                             "readable_after_disable": True, "denied_to_unrelated_account": True}
            if args.offline_capabilities:
                assert read_frontend("meta/frontend-modules")["modules"] == []
        if args.with_canvas:
            if args.offline_capabilities:
                assert package_installation("canvas") == "missing"
                install_offline("canvas")
                installed = json.loads(installed_lock_path.read_text())["packages"]
                assert {entry["id"] for entry in installed if entry["root"] != "builtin"} == {
                    "canvas", "media-runtime",
                }, installed
            lifecycle("enable", "canvas")
            if args.offline_capabilities:
                expected_lock = json.loads(installed_lock_path.read_text())
                assert any(entry["id"] == "canvas" and entry["root"] != "builtin"
                           for entry in expected_lock["packages"])
                run(["local", "stop"], "stop Core before replacing the base release")
                stale_lock = json.loads(installed_lock_path.read_text())
                for entry in stale_lock["packages"]:
                    if entry["root"] == "builtin":
                        entry["version"] = previous_core_version
                        entry["manifest_sha256"] = previous_core_hash
                secure_json(installed_lock_path, stale_lock)
                run(["local", "start"], "restart Core with the previous release's installation lock")
                overview = {item["package_id"]: item for item in wait_package_startup(cli)}
                assert json.loads(installed_lock_path.read_text()) == expected_lock
                assert all(overview[name]["installed_version"] == manifest["version"] for name in core_ids)
                assert overview["canvas"]["host_state"] == "enabled" and overview["canvas"]["health"] == "healthy"
            assert package_installation("video") == "missing"
            assert not list(package.rglob("a4n-video-record-worker")), "director Worker shipped with Canvas"
            log = report_dir / "provider.jsonl"
            editing_project = call("create_canvas_project", {"input": {"title": "独立画布剪辑"}})
            clip = report_dir / "edit-source.mp4"
            subprocess.run(
                ["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "color=c=navy:s=320x180:r=24",
                 "-t", "1", "-c:v", "libx264", "-pix_fmt", "yuv420p", str(clip)],
                check=True, timeout=20,
            )
            imported_edit = call("import_canvas_media", {"input": {
                "project_id": editing_project["id"], "media_kind": "video", "file_name": clip.name,
                "mime_type": "video/mp4", "data_base64": base64.b64encode(clip.read_bytes()).decode("ascii"),
            }})
            edits = verify_canvas_edits(call, run, wait_for_canvas_status, database,
                                       editing_project["id"], imported_edit["video"]["id"], probe_gate)
            assert not provider_log_entries(log)
            assert edits["asset_delta_on_failure"] == 0 and edits["initial_trim_id"] == edits["published_trim_id"], edits
            report["canvas_edit_publication"] = edits
            video_model = runtime_snapshot(provider_url)
            secure_json(report_dir / "video-model.json", {key: video_model[key] for key in (
                "schema_version", "video", "video_configs", "video_default_source", "client_context")})
            canvas = call("create_canvas_project", {"input": {"title": "独立画布", "description": "Canvas video fixture"}})
            nodes = []
            for index, (kind, config) in enumerate((
                ("TextInputNode", {"content": "A lighthouse turns slowly in the rain."}),
                ("GenerateVideoNode", {"input_mode": "text_only", "duration_secs": 1}),
                ("TrimVideoNode", {"start_secs": 0.0, "end_secs": 0.5}),
            )):
                nodes.append({"client_id": str(index), "node_kind": kind, "ref_type": None,
                              "ref_id": None, "config_json": config,
                              "position_json": {"x": index * 220, "y": 0}, "state": "idle"})
            graph = call("save_canvas_graph", {"input": {"project_id": canvas["id"], "expected_version": None,
                "graph": {"name": "独立视频节点", "graph_kind": "video_studio", "nodes": nodes, "edges": [
                    {"source_client_id": "0", "target_client_id": "1", "source_port": "text", "target_port": "text", "role": "context", "config_json": {}},
                    {"source_client_id": "1", "target_client_id": "2", "source_port": "video", "target_port": "video", "role": "source_video", "config_json": {}},
                ]}}})
            scope = {"project_id": canvas["id"], "graph_id": graph["graph"]["id"]}
            video_node, = (node for node in graph["nodes"] if node["node_kind"] == "GenerateVideoNode")
            requested = json.dumps({"input": scope})
            refused = cli.run(["call", "run_canvas_graph", "--args", "-"], requested)
            assert refused["exit_code"] != 0 and "package_id=ai-workflow" in command_error(refused)["message"], refused
            started_runs = run(["workflow", "list", "--project-id", str(canvas["id"]), "--kind", "video_canvas_graph"],
                               "verify rejected generation created no Canvas workflow")
            assert not started_runs
            if args.offline_capabilities:
                install_offline("video-provider")
                assert package_installation("ai-workflow") == "installed"
                assert package_installation("image-generation") == "missing"
            lifecycle("enable", "ai-workflow")
            refused = cli.run(["call", "run_canvas_graph", "--args", "-"], requested)
            assert refused["exit_code"] != 0 and "package_id=video-provider" in command_error(refused)["message"], refused
            lifecycle("enable", "video-provider")
            configure_mock_models(cli, report_dir / "video-model.json")
            video_preview = call("preview_canvas_node_request", {"input": {**scope, "node_id": video_node["id"]}})
            video_step, = video_preview["steps"]
            assert video_step["state"] == "ready" and video_step["request"]["request"]["prompt"] == "A lighthouse turns slowly in the rain."
            assert not provider_log_entries(log), "a video request preview must not submit a job"
            started = call("run_canvas_graph", {"input": scope})
            dependency_sql = isolated_project_sql(database, canvas["id"])
            dependencies = dependency_sql("""
                SELECT d.package_id FROM workflow_package_dependency d
                JOIN workflow_run w ON w.id = d.workflow_run_id
                WHERE w.project_id = :'project_id'::bigint AND w.id = :'workflow_id'::bigint
                ORDER BY d.package_id;
            """, workflow_id=started["workflow_run_id"])
            assert dependencies.splitlines() == ["ai-workflow", "video-provider"], dependencies
            deadline = time.monotonic() + 10
            while not provider_log_entries(log) and time.monotonic() < deadline:
                time.sleep(0.1)
            submission, = provider_log_entries(log)
            assert submission["body"]["prompt"] == "A lighthouse turns slowly in the rain."
            operation_id = str(uuid.uuid4())
            stopping = call("start_package_lifecycle", {"input": {
                "package_id": "video-provider", "action": "disable", "operation_id": operation_id,
            }}, destructive=True)
            assert stopping["state"] == "draining", stopping
            refused = cli.run(["call", "run_canvas_graph", "--args", "-"], requested)
            assert refused["exit_code"] != 0 and "package_id=video-provider" in command_error(refused)["message"]
            detail = wait_for_canvas_completion(started["workflow_run_id"])
            wait_lifecycle(operation_id)
            video_ids = []
            for kind in ("GenerateVideoNode", "TrimVideoNode"):
                node, = (node for node in graph["nodes"] if node["node_kind"] == kind)
                checkpoint, = (row for row in detail["checkpoints"]
                               if row["step_key"] == f"canvas_node:{node['id']}")
                assert checkpoint["status"] == "completed"
                video_ids.append(checkpoint["artifacts_json"]["generated_video_id"])
            assert provider_log_entries(log) == [submission]
            verify_provider_request_history("canvas_video_generation", canvas["id"], 0, "/videos/generations")
            lifecycle("disable", "canvas")
            unavailable, = call("list_package_command_availability", {"input": {"commands": ["run_canvas_node"]}})
            assert unavailable["package_id"] == "canvas" and not unavailable["available"], unavailable
            lifecycle("enable", "canvas")
            lifecycle("enable", "video-provider")
            assert package_installation("video") == "missing"
            assert package_installation("external-import") == "missing"
            for video_id in video_ids:
                playback = call("load_video_playback_data", {"videoId": video_id})
                assert base64.b64decode(playback["data_base64"], validate=True)[4:8] == b"ftyp"
            video = call("trim_video", {"videoId": video_ids[0], "startSecs": 0, "endSecs": 0.5}, destructive=True)
            updated = call("update_video", {"videoId": video["id"], "input": {
                "expected_updated_at": video["updated_at"], "negative_prompt": "avoid blur", "is_favorite": True,
            }})
            assert updated["negative_prompt"] == "avoid blur" and updated["is_favorite"]
            stale = cli.run(["call", "update_video", "--args", "-"], json.dumps({
                "videoId": video["id"], "input": {"expected_updated_at": video["updated_at"], "is_favorite": False},
            }))
            assert stale["exit_code"] and "已被其他操作修改" in json.dumps(command_error(stale), ensure_ascii=False)
            cleared = call("update_video", {"videoId": video["id"], "input": {
                "expected_updated_at": updated["updated_at"], "negative_prompt": None,
            }})
            assert cleared["negative_prompt"] is None and cleared["is_favorite"]
            scrub = call("load_video_scrub_playback_data", {"videoId": video["id"], "includeAudio": True})
            assert base64.b64decode(scrub["data_base64"], validate=True)[4:8] == b"ftyp"
            removed = call("delete_video", {"videoId": video["id"]}, destructive=True)
            assert removed["deleted_video_ids"] == [video["id"]]
            from_canvas = call("import_canvas_media", {"input": {"project_id": canvas["id"],
                "media_kind": "video", "file_name": "existing.mp4", "mime_type": "video/mp4",
                "data_base64": playback["data_base64"]}})
            imported_video = call("load_video_playback_data", {"videoId": from_canvas["video"]["id"]})
            assert imported_video["data_base64"] == playback["data_base64"]
            report["canvas_without_video_package"] = {
                "project_id": canvas["id"], "video_ids": video_ids,
                "drained_workflow_run_id": started["workflow_run_id"], "disable_operation_id": operation_id,
                "generation_dependencies": dependencies.splitlines(),
            }
            resumed_id = call("run_canvas_graph", {"input": scope})["workflow_run_id"]
            for _ in range(40):
                jobs, _ = checked(cli, ["workflow", "list", "--project-id", str(canvas["id"]),
                    "--kind", "video_provider_job", "--status", "running"], "wait for the submitted video job")
                if jobs["data"]:
                    job, = jobs["data"]
                    break
                time.sleep(0.15)
            else:
                raise AssertionError("Canvas provider job did not persist")
            assert job["input_fingerprint_json"]["provider_job_id"]
            assert not any(row["status"] == "completed" for row in canvas_workflow(resumed_id)["checkpoints"])
            control = []
            for process in Path("/proc").glob("[0-9]*"):
                try:
                    if (process / "exe").readlink() == (binary_dir / "a4n-control").resolve():
                        control.append(int(process.name))
                except (FileNotFoundError, PermissionError, ProcessLookupError):
                    continue
            control_pid, = control
            os.kill(control_pid, signal.SIGKILL)
            run(["local", "stop", "--force"], "stop after killing the isolated Control during video generation")
            run(["local", "start"], "restart with a persisted Canvas video job")
            wait_package_startup(cli)
            interrupted = canvas_workflow(resumed_id)["run"]
            assert interrupted["status"] == "interrupted" and interrupted["can_resume"], interrupted
            run(["workflow", "resume", str(resumed_id)], "resume Canvas from the original provider job")
            detail = wait_for_canvas_completion(resumed_id)
            steps = {row["step_key"]: row for row in detail["checkpoints"]}
            persisted_ids = [
                steps[f"canvas_node:{node['id']}"]["artifacts_json"]["generated_video_id"]
                for node in graph["nodes"] if node["node_kind"] in ("GenerateVideoNode", "TrimVideoNode")
            ]
            assert len(persisted_ids) == 2 and persisted_ids[0] == job["scope_id"], persisted_ids
            replay = call("load_video_playback_data", {"videoId": persisted_ids[1]})
            assert base64.b64decode(replay["data_base64"], validate=True)[4:8] == b"ftyp"
            assert len(provider_log_entries(log)) == 2, "resuming Canvas must not submit another video"
            report["canvas_provider_restart"] = {"workflow_run_id": resumed_id, "video_ids": persisted_ids,
                                                  "provider_job_id": job["input_fingerprint_json"]["provider_job_id"]}
            report["canvas_video_file_publication"] = verify_canvas_video_file_publication(
                call, run, lifecycle, wait_for_canvas_status, lambda: wait_package_startup(cli),
                database, package, data, scope, log, probe_gate)
            if args.offline_capabilities:
                install_offline("image-generation")
            lifecycle("enable", "image-generation")
            secure_json(report_dir / "canvas-image-model.json", {key: video_model[key] for key in (
                "schema_version", "image", "image_configs", "image_default_source", "client_context")})
            configure_mock_models(cli, report_dir / "canvas-image-model.json")
            calls_after_video_publication = len(provider_log_entries(log))
            text_project = call("create_canvas_project", {"input": {"title": "指定节点规划", "description": ""}})
            text = "灯塔在雨中缓慢转动。"
            text_nodes = [
                {"client_id": name, "node_kind": kind, "ref_type": None, "ref_id": None, "config_json": config,
                 "position_json": {"x": index * 220, "y": 0}, "state": "idle"}
                for index, (name, kind, config) in enumerate((
                    ("source", "TextInputNode", {"content": text}),
                    ("output", "TextOutputNode", {}),
                    ("unrelated", "GenerateVideoNode", {}),
                    ("render", "RenderTextNode", {"template": "镜头：{{context}}", "output_kind": "canvas_prompt"}),
                    ("model", "LlmTextNode", {"instruction": "改写为镜头说明", "output_kind": "canvas_prompt"}),
                    ("converted", "TextOutputNode", {}),
                ))
            ]
            text_graph = call("save_canvas_graph", {"input": {"project_id": text_project["id"],
                "expected_version": None, "graph": {"name": "输出节点范围", "graph_kind": "video_studio",
                    "nodes": text_nodes,
                    "edges": [{"source_client_id": source, "target_client_id": target,
                               "source_port": "text", "target_port": port, "role": "context", "config_json": {}}
                              for source, target, port in (("source", "output", "text"),
                                                           ("source", "render", "input"),
                                                           ("render", "model", "input"),
                                                           ("model", "converted", "text"))],
                }}})
            text_scope = {"project_id": text_project["id"], "graph_id": text_graph["graph"]["id"]}
            model, = (node for node in text_graph["nodes"] if node["node_kind"] == "LlmTextNode")
            converted_id, = (edge["target_node_id"] for edge in text_graph["edges"] if edge["source_node_id"] == model["id"])
            output, = (node for node in text_graph["nodes"] if node["node_kind"] == "TextOutputNode" and node["id"] != converted_id)
            for command, target, mode in (("run_canvas_graph", "target_node_id", "run_to_node"),
                                          ("run_canvas_node", "node_id", "single_node")):
                run_summary = call(command, {"input": {**text_scope, target: output["id"]}})
                assert run_summary["mode"] == mode
                detail = wait_for_canvas_completion(run_summary["workflow_run_id"])
                checkpoint, = detail["checkpoints"]
                assert checkpoint["step_key"] == f"canvas_node:{output['id']}"
                assert checkpoint["artifacts_json"]["text"] == text
            assert len(provider_log_entries(log)) == calls_after_video_publication, "plans for one node must exclude unrelated provider calls"
            frame_graph = call("save_canvas_graph", {"input": {"project_id": canvas["id"], "expected_version": None,
                "graph": {"name": "用图片生成视频", "graph_kind": "video_studio", "nodes": [
                    {"client_id": name, "node_kind": kind, "config_json": config,
                     "position_json": {"x": index * 220, "y": 0}, "state": "idle"}
                    for index, (name, kind, config) in enumerate([
                        ("text", "TextInputNode", {"content": "A red lighthouse at dusk."}),
                        ("image", "GenerateImageNode", {"width": 1024, "height": 1024}),
                        ("video", "GenerateVideoNode", {"input_mode": "first_frame", "duration_secs": 1}),
                    ])],
                    "edges": [
                        {"source_client_id": "text", "target_client_id": target, "source_port": "text",
                         "target_port": "text", "role": "context", "config_json": {}}
                        for target in ("image", "video")
                    ] + [{"source_client_id": "image", "target_client_id": "video", "source_port": "image",
                          "target_port": "first_frame", "role": "first_frame", "config_json": {}}],
                }}})
            frame_scope = {"project_id": canvas["id"], "graph_id": frame_graph["graph"]["id"]}
            image_node, = (node for node in frame_graph["nodes"] if node["node_kind"] == "GenerateImageNode")
            image_preview = call("preview_canvas_node_request", {"input": {**frame_scope, "node_id": image_node["id"]}})
            image_step, = image_preview["steps"]
            assert image_step["state"] == "ready" and "A red lighthouse at dusk." in json.dumps(image_step["request"])
            assert len(provider_log_entries(log)) == calls_after_video_publication, "an image request preview must not generate an image"
            report["canvas_media_previews"] = {"video": video_step["request"], "image": image_step["request"]}
            started = call("run_canvas_graph", {"input": frame_scope})
            detail = wait_for_canvas_completion(started["workflow_run_id"])
            video_node, = (node for node in frame_graph["nodes"] if node["node_kind"] == "GenerateVideoNode")
            checkpoint, = (item for item in detail["checkpoints"] if item["step_key"] == f"canvas_node:{video_node['id']}")
            video_id = checkpoint["artifacts_json"]["generated_video_id"]
            _, video_request = provider_log_entries(log)[calls_after_video_publication:]
            assert video_request["body"]["image"]["url"].startswith("data:image/png;base64,")
            report["canvas_first_frame_video"] = video_id
            assert base64.b64decode(call("load_video_playback_data", {"videoId": video_id})["data_base64"])[4:8] == b"ftyp"

            text_model = text_model_snapshot(provider_url)
            text_model["llm"]["model"] = "a4n-llm-lifecycle-ok"
            secure_json(report_dir / "canvas-text-model.json", text_model)
            configure_mock_models(cli, report_dir / "canvas-text-model.json")
            render, = (node for node in text_graph["nodes"] if node["node_kind"] == "RenderTextNode")
            before = len(provider_log_entries(log))
            started = call("run_canvas_graph", {"input": {**text_scope, "target_node_id": converted_id}})
            detail = wait_for_canvas_completion(started["workflow_run_id"])
            checkpoints = {row["step_key"]: row for row in detail["checkpoints"]}
            render_step, model_step = (f"canvas_node:{node['id']}" for node in (render, model))
            output_step = f"canvas_node:{converted_id}"
            assert set(checkpoints) == {render_step, model_step, f"{model_step}:llm_transform", output_step}
            rendered = f"镜头：{text}"
            assert checkpoints[render_step]["artifacts_json"]["text"] == rendered
            submission, = provider_log_entries(log)[before:]
            assert rendered in json.dumps(submission["body"]["messages"], ensure_ascii=False)
            preview = call("preview_canvas_node_request", {"input": {**text_scope, "node_id": model["id"]}})
            assert preview["ready_step_count"] == 1 and rendered in json.dumps(preview["steps"], ensure_ascii=False)
            saved = call("get_canvas_graph", {"input": text_scope})
            published, = (node for node in saved["nodes"] if node["id"] == model["id"])
            artifacts = checkpoints[model_step]["artifacts_json"]
            assert published["ref_type"] == "prompt_artifact" and published["ref_id"] == artifacts["prompt_artifact_id"]
            assert published["config_json"]["text"] == artifacts["text"]
            assert checkpoints[output_step]["artifacts_json"]["text"] == artifacts["text"]
            assert len(provider_log_entries(log)) == before + 1
            report["canvas_text_execution"] = {"workflow_run_id": started["workflow_run_id"],
                                                "prompt_artifact_id": published["ref_id"], "model_calls": 1}
            report["canvas_media_publication"] = verify_canvas_media_publication(call, run, wait_for_canvas_status, database, log)
            assert all(result["before_resume"]["assets"] == 0 for result in report["canvas_media_publication"].values()), report["canvas_media_publication"]
            from mock_openai.protocol import PNG_1X1_BASE64
            image_import = call("import_canvas_media", {"input": {"project_id": canvas["id"],
                "media_kind": "image", "file_name": "existing.png", "mime_type": "image/png", "data_base64": PNG_1X1_BASE64}})
            assert image_import["asset"]["origin"] == from_canvas["asset"]["origin"] == "imported"
            assert image_import["asset"]["media_kind"] == "image" and from_canvas["asset"]["media_kind"] == "video"
            report["canvas_import_registration"] = verify_canvas_import_registration(
                cli, database, data, canvas["id"], PNG_1X1_BASE64, playback["data_base64"])
            report["checks"].append({"name": "Canvas import compensates only confirmed Worker rollbacks", "exit_code": 0})
            outputs = verify_canvas_result_publication(call, run, wait_for_canvas_status, database)
            report["canvas_result_publication"] = outputs
            assert outputs["failed_asset_ids"] == [] and outputs["assets_after_resume"] == [outputs["published_asset_id"]], outputs
            audio = verify_canvas_audio_publication(cli, call, lifecycle, database, package, data)
            report["canvas_audio_publication"] = audio
            assert audio["assets_preserved"] and audio["successful_files_preserved"], audio
            assert audio["orphan_removed"] and audio["cleanup_while_disabled"], audio
            assert not audio["remaining_staging_files"], audio
            report["checks"].append({"name": "Canvas audio cleanup survives interruption and package disable", "exit_code": 0})
        if args.with_import:
            from mock_openai.protocol import PNG_1X1_BASE64

            theme = call("create_theme", {"input": {"name": "主题包原件", "mode": "light",
                "document": {"version": 1, "tokens": {"--color-primary": "151 72 29"}}}})
            call("upload_theme_resource", {"input": {"theme_id": theme["id"], "resource_key": "global",
                "file_name": "background.png", "mime_type": "image/png", "data_base64": PNG_1X1_BASE64}})
            exported = call("export_theme_package", {"themeId": theme["id"]})
            with ZipFile(io.BytesIO(base64.b64decode(exported["data_base64"], validate=True))) as archive:
                manifest = json.loads(archive.read("theme.json"))
                path = manifest["resources"][0]["path"]
                resource = archive.read(path)
            assert resource == base64.b64decode(PNG_1X1_BASE64)

            def theme_upload(compression, name, image=resource, *, duplicate_name=False):
                stream = io.BytesIO()
                with ZipFile(stream, "w", compression=compression) as archive:
                    raw_manifest = json.dumps({**manifest, "name": name}, ensure_ascii=False)
                    if duplicate_name:
                        raw_manifest = raw_manifest[:-1] + ',"name":"duplicate"}'
                    archive.writestr("theme.json", raw_manifest)
                    archive.writestr(path, image)
                return {"input": {"file_name": "theme.zip", "data_base64": base64.b64encode(stream.getvalue()).decode()}}

            def refused_theme(value):
                result = cli.run(["call", "import_theme_package", "--args", "-"], json.dumps(value))
                assert result["exit_code"] != 0, result["stdout"]
                return command_error(result)

            upload = theme_upload(ZIP_BZIP2, "Bzip2 主题")
            assert refused_theme(upload)["code"] == "package_unavailable"
            if args.offline_capabilities:
                assert package_installation("external-import") == "missing"
                install_offline("external-import")
            lifecycle("enable", "external-import")
            for compression, name in ((ZIP_STORED, "Stored"), (ZIP_DEFLATED, "Deflate"), (ZIP_BZIP2, "Bzip2")):
                fixture = theme_upload(compression, name + " 主题")
                imported_theme = call("import_theme_package", fixture)
                assert imported_theme["name"] == name + " 主题" and imported_theme["document"] == theme["document"]
                archive_export = call("export_theme_package", {"themeId": imported_theme["id"]})
                with ZipFile(io.BytesIO(base64.b64decode(archive_export["data_base64"], validate=True))) as archive:
                    assert archive.read(path) == resource
            themes = call("list_themes", {})
            assert "主题资源校验失败" in refused_theme(theme_upload(ZIP_DEFLATED, "损坏主题", resource + b"wrong"))["message"]
            assert "duplicate field `name`" in refused_theme(theme_upload(ZIP_DEFLATED, "重复字段", duplicate_name=True))["message"]
            assert call("list_themes", {}) == themes
            if args.galgame_archives:
                verify_galgame_archive_import(cli, call, package, args.galgame_archives, report)
            lifecycle("disable", "external-import")
            assert refused_theme(upload)["code"] == "package_unavailable"
            assert call("list_themes", {}) == themes
            report["theme_archive"] = {"codecs": ["stored", "deflate", "bzip2"], "resource_sha256": hashlib.sha256(resource).hexdigest()}
        if args.with_galgame:
            if args.offline_capabilities:
                assert package_installation("galgame") == "missing"
                install_offline("galgame")
            for package_id in ("ai-workflow", "image-generation", "galgame"):
                lifecycle("enable", package_id)
            assert package_installation("video") == "missing"
            assert package_installation("external-import") == "missing"
            for binary in ("a4n-video-service", "a4n-video-record-worker"):
                assert not list(package.rglob(binary)), f"{binary} shipped with Galgame"
            assert list(package.rglob("a4n-media-service")), "Galgame requires audio probing"
            galgame_model = text_model_snapshot(provider_url, "openai")
            if args.galgame_text_execution:
                galgame_model["llm"]["model"] = "a4n-galgame-staging-correction"
            secure_json(report_dir / "galgame-model.json", galgame_model)
            configure_mock_models(cli, report_dir / "galgame-model.json")
            from mock_openai.fixtures.story import chapter_body_response

            root = run(["project", "create", "--title", "独立 Galgame 原作", "--project-type", "novel_long",
                        "--use-context"], "create Galgame source novel")
            chapter = call("import_chapter", {"input": {"project_id": root["id"], "chapter_number": 1,
                                                        "title": "旧车站", "content": chapter_body_response()}})
            for name in ("林岚", "周衡"):
                call("create_profile", {"input": {"project_id": root["id"], "name": name,
                    "base_attributes": {"explicit_attributes": {}, "implicit_attributes": {}, "social_attributes": {}}}})
            game = call("create_derived_project", {"input": {"root_project_id": root["id"], "derived_kind": "galgame",
                "title": "独立 Galgame", "description": "旧车站改编", "start_chapter": 1, "end_chapter": 1}})
            project_input = {"project_id": game["id"]}
            game_scope = {"projectId": game["id"]}
            assert call("get_galgame_script", {"input": project_input}) is None
            if args.galgame_request_previews:
                cold_preview = call("preview_galgame_pipeline_request", {"input": project_input})
                assert [step["prompt_name"] for step in cold_preview["steps"]] == ["chapter_media_adaptation_plan"]
                assert not provider_log_entries(report_dir / "provider.jsonl")
            if not args.galgame_text_execution:
                plan = call("generate_media_adaptation_plan", {"input": {**project_input,
                    "chapter_id": chapter["id"], "task_id": str(uuid.uuid4()), "resume_from_checkpoint": True,
                    "instruction": "保留原作因果，以视觉小说独立改编"}})
                call("adopt_media_authoring_document", {"input": {**project_input,
                    "record_id": plan["id"], "expected_revision": plan["revision"]}})
            pipeline = {**project_input, "resume_from_checkpoint": True}
            assert call("start_galgame_pipeline", {"input": {**pipeline,
                "task_id": str(uuid.uuid4()), "stop_after": "branch_design"}}) is None
            workspace = call("get_media_authoring_workspace", {"input": {**project_input, "chapter_id": None}})
            if args.galgame_text_execution:
                adopted, = (item["record"] for item in workspace["documents"]
                            if item["record"]["kind"] == "adaptation_plan" and item["record"]["status"] == "adopted")
                assert adopted["source_chapter_id"] == chapter["id"]
            branch, = (item["record"] for item in workspace["documents"]
                       if item["record"]["kind"] == "galgame_branch_plan" and item["record"]["status"] == "draft")
            branch_base = {**project_input, "record_id": branch["id"], "expected_revision": branch["revision"]}
            save_branch = {**branch_base, "kind": branch["kind"], "document": branch["document"]}

            def branch_error(command, payload, client=cli):
                result = client.run(["call", command, "--args", "-"], json.dumps({"input": payload}))
                assert result["exit_code"] != 0, result
                return command_error(result)

            lifecycle("disable", "galgame")
            for command, payload in (("save_media_authoring_document", save_branch),
                                     ("adopt_media_authoring_document", branch_base)):
                error = branch_error(command, payload)
                assert error["code"] == "invalid_state" and "galgame-record-worker is unavailable" in error["message"], error
            assert call("get_media_authoring_workspace", {"input": {**project_input, "chapter_id": None}}) == workspace
            lifecycle("enable", "galgame")
            assert call("save_media_authoring_document", {"input": save_branch}) == branch
            invalid_branch = json.loads(json.dumps(branch["document"]))
            invalid_branch["choices"][0]["after_beat_ref"]["beat_id"] = "temporal-mismatch"
            assert "after_beat_ref 不存在" in branch_error("save_media_authoring_document", {
                **save_branch, "document": invalid_branch,
            })["message"]
            edited_branch = json.loads(json.dumps(branch["document"]))
            edited_branch["choices"][0]["question"] = "作者修改的选择"
            saved_branch = call("save_media_authoring_document", {"input": {
                **save_branch, "document": edited_branch,
            }})
            assert saved_branch["id"] == branch["id"] and saved_branch["revision"] == branch["revision"] + 1
            assert saved_branch["document"] == edited_branch and saved_branch["inputs"] == branch["inputs"]
            for command, payload in (("save_media_authoring_document", save_branch),
                                     ("adopt_media_authoring_document", branch_base)):
                error = branch_error(command, payload)
                assert error["code"] == "invalid_state" and "媒体创作文档版本冲突" in error["message"], error
            branch = call("save_media_authoring_document", {"input": {
                **save_branch, "expected_revision": saved_branch["revision"],
            }})
            branch_base["expected_revision"] = branch["revision"]
            adopted_branch = call("adopt_media_authoring_document", {"input": branch_base})
            assert adopted_branch == {**branch, "status": "adopted"}
            report["checks"].append({"name": "Galgame branch save and adopt share Worker admission and revision checks", "exit_code": 0})
            if args.galgame_request_previews:
                missing = cli.run(["call", "preview_galgame_pipeline_request", "--args", "-"], json.dumps({"input": {
                    **pipeline, "start_from_stage": "visual_planning"}}))
                assert missing["exit_code"] != 0 and "required_stage=script_adaptation" in command_error(missing)["message"]
                report["checks"].append({"name": "Galgame preview requires saved prerequisite stages", "exit_code": 0})
            script_request = {**pipeline, "stop_after": "script"}
            if args.galgame_publication_faults:
                script = verify_galgame_script_publication(cli, call, script_request, database, report_dir, report)
            else:
                script = call("start_galgame_pipeline", {"input": {**script_request, "task_id": str(uuid.uuid4())}})
            assert call("get_galgame_script", {"input": project_input}) == script
            if args.galgame_text_execution:
                calls = [entry["body"] for entry in provider_log_entries(report_dir / "provider.jsonl")]
                names = [body.get("response_format", {}).get("json_schema", {}).get("name") for body in calls]
                assert names == ["chapter_media_adaptation_plan", "galgame_branch_design", "galgame_script_adaptation",
                                 "galgame_character_staging", "galgame_character_staging", "galgame_visual_planning"], names
                assert any('"kind":"model_output_correction"' in message["content"]
                           for message in calls[4]["messages"] if isinstance(message.get("content"), str))
                report["galgame_text_execution"] = {"adopted_plan_id": adopted["id"], "model_calls": names,
                                                     "staging_corrections": 1}
                report["checks"].append({"name": "Galgame auto-adaptation and one staging correction", "exit_code": 0})
            if args.galgame_request_previews:
                checkpoint_before = call("get_galgame_pipeline_status", {"input": project_input})
                provider_log = report_dir / "provider.jsonl"
                before = provider_log_entries(provider_log)
                warm = call("preview_galgame_pipeline_request", {"input": {
                    **pipeline, "start_from_stage": "visual_planning"}})
                visual, = warm["steps"]
                assert visual["prompt_name"] == "galgame_visual_planning"
                observed, = (entry["body"] for entry in before
                             if entry["body"].get("response_format", {}).get("json_schema", {}).get("name") == visual["prompt_name"])
                for field in ("messages", "response_format", "temperature"):
                    assert visual["request"][field] == observed[field], field
                from_script = call("preview_galgame_pipeline_request", {"input": {
                    **pipeline, "start_from_stage": "script_adaptation"}})
                assert [step["prompt_name"] for step in from_script["steps"]] == ["galgame_script_adaptation"]
                asset_only = call("preview_galgame_pipeline_request", {"input": {
                    **pipeline, "start_from_stage": "asset_generation"}})
                assert asset_only["steps"] == []
                assert call("get_galgame_pipeline_status", {"input": project_input}) == checkpoint_before
                assert provider_log_entries(provider_log) == before
                report["galgame_request_previews"] = {
                    "cold": cold_preview, "warm_visual": warm,
                    "restarted_script": from_script, "asset_only_steps": 0,
                    "provider_fields_match": ["messages", "response_format", "temperature"],
                    "provider_requests_added": 0, "checkpoints_unchanged": True,
                }
            assert call("get_galgame_asset_plan", {"input": project_input}) is None
            parts = ["call", "plan_galgame_assets", "--args", "-"]
            plan_args = json.dumps({"input": project_input})
            with ThreadPoolExecutor(max_workers=2) as pool:
                requests = [
                    pool.submit(checked, cli, parts, "concurrent plan_galgame_assets", plan_args)
                    for _ in range(2)
                ]
                plans = [request.result()[0]["data"] for request in requests]
            reused_plan, asset_plan = sorted(plans, key=lambda plan: plan["summary"]["created_specs"])
            asset_groups = ("backgrounds", "portrait_expressions", "event_cgs")
            spec_count = sum(len(asset_plan[group]) for group in asset_groups)
            assert asset_plan["backgrounds"] and asset_plan["portrait_expressions"]
            assert asset_plan["summary"]["created_specs"] == spec_count
            assert reused_plan["summary"] == {**asset_plan["summary"], "created_specs": 0, "reused_specs": spec_count}
            for group in asset_groups:
                assert [item["generation_spec_id"] for item in reused_plan[group]] == [
                    item["generation_spec_id"] for item in asset_plan[group]
                ]
            report["checks"].append({"name": "concurrent plan_galgame_assets reuses spec IDs", "exit_code": 0})
            expected_plan = {
                "summary": {**asset_plan["summary"], "created_specs": 0, "updated_specs": 0, "reused_specs": 0},
                **{group: [{**item, "outcome": None} for item in asset_plan[group]] for group in asset_groups},
            }
            model_calls = len(provider_log_entries(report_dir / "provider.jsonl"))
            assert call("start_galgame_pipeline", {"input": {**pipeline, "task_id": str(uuid.uuid4()),
                "start_from_stage": "asset_generation"}}) == script
            assert len(provider_log_entries(report_dir / "provider.jsonl")) == model_calls
            status = call("get_galgame_pipeline_status", {"input": project_input})
            checkpoint, = (row for row in status["checkpoints"] if row["step_key"] == "asset_generation")
            assert status["run"]["status"] == "completed" and checkpoint["status"] == "completed"
            assert checkpoint["checkpoint_json"] == {**expected_plan["summary"], "reused_specs": spec_count}
            assert checkpoint["artifacts_json"] == {"galgame_script_id": script["id"], "generation_spec_count": spec_count}
            assert call("get_galgame_asset_plan", {"input": project_input}) == expected_plan
            report["galgame_asset_planning"] = {"manual_plan": asset_plan, "pipeline_summary": checkpoint["checkpoint_json"],
                                                "concurrent_plan_summary": reused_plan["summary"],
                                                "models_called_during_asset_resume": 0}
            scene = next(scene for scene in script["scenes"] if scene["lines"])
            scene_input = {"scene_id": scene["scene"]["id"]}
            line = scene["lines"][0]
            updated = call("update_galgame_line", {**game_scope, "input": {
                "line_id": line["id"], "text": "手工修改的剧本行"}})
            assert updated == {**line, "text": "手工修改的剧本行"}
            call("update_galgame_scene", {**game_scope, "input": {**scene_input, "location": "站台"}})
            scene_title = "手工修改的剧本场"
            updated_scene = call("update_galgame_scene", {**game_scope, "input": {
                **scene_input, "title": scene_title}})
            assert updated_scene["title"] == scene_title and updated_scene["location"] == "站台"
            cleared_scene = call("update_galgame_scene", {**game_scope, "input": {
                **scene_input, "location": None}})
            assert cleared_scene == {**updated_scene, "location": None}
            added = call("insert_galgame_line", {**game_scope, "input": {
                **scene_input, "after_line_id": line["id"], "line_type": "narration", "text": "灯亮了。",
                "presentation": {"schema_version": "galgame_line_presentation_v3", "origin": "added",
                    "visible_cast": [], "enter": [], "exit": [], "hold": False, "player_knowledge": [],
                    **dict.fromkeys(("beat_ref", "focus_character_profile_id", "cg", "cg_note", "cg_importance",
                                     "transition", "branch", "branch_id", "returns_to_scene_index", "after_beat_ref"))}}})
            original_ids = [row["id"] for row in scene["lines"]]
            line_ids = [added["id"], *original_ids]
            reordered = call("reorder_galgame_lines", {**game_scope, "input": {**scene_input, "line_ids": line_ids}})
            assert [row["id"] for row in reordered] == line_ids
            assert call("delete_galgame_line", {**game_scope, "input": {"line_id": added["id"]}}, destructive=True) is None

            choice_scene = next(scene for scene in script["scenes"] if scene["choices"])
            choices = choice_scene["choices"]
            branch_scene = next(scene["scene"] for scene in script["scenes"]
                                if scene["scene"]["id"] == choices[0]["target_scene_id"])
            assert branch_scene["entry_kind"] == "branch" and branch_scene["next_scene_id"] is not None
            assert call("update_galgame_scene", {**game_scope, "input": {
                "scene_id": branch_scene["id"], "next_scene_id": branch_scene["next_scene_id"]}}) == branch_scene
            options = [{"option_text": "手工" + choice["option_text"], "target_scene_id": choice["target_scene_id"]}
                       for choice in choices]
            updated_choices = call("update_galgame_choices", {**game_scope, "input": {
                "line_id": choices[0]["line_id"], "choices": options}})
            assert [{key: choice[key] for key in ("option_text", "target_scene_id")}
                    for choice in updated_choices] == options
            edited_script = call("get_galgame_script", {"input": project_input})
            edited_scene = next(scene for scene in edited_script["scenes"] if scene["scene"]["id"] == scene_input["scene_id"])
            assert edited_scene["scene"] == cleared_scene
            assert edited_scene["lines"][0] == updated and [row["id"] for row in edited_scene["lines"]] == original_ids
            call("plan_galgame_assets", {"input": project_input})
            edited_asset_plan = call("get_galgame_asset_plan", {"input": project_input})
            assert next(item for item in edited_asset_plan["backgrounds"]
                        if item["target_entity_id"] == scene_input["scene_id"])["params_json"]["scene"]["title"] == scene_title

            viewer_password = secrets.token_urlsafe(24)
            viewer_name = "galgame-script-viewer"
            call("create_user", {"input": {"username": viewer_name, "email": f"{viewer_name}@example.invalid",
                                             "password": viewer_password, "role": "user"}})
            invite = call("invite_project_member", {"projectId": root["id"],
                "input": {"username_or_email": viewer_name, "role": "viewer"}})
            viewer = Cli(str(binary_dir / "a4n"), cli.server, package / "viewer.json",
                         package / "viewer-context.json", 60, env, cwd=package)
            checked(viewer, ["auth", "login", "--username", viewer_name, "--password-stdin"],
                    "log in as Galgame viewer", viewer_password + "\n")
            checked(viewer, ["call", "accept_project_invite", "--args", "-"],
                    "accept viewer invitation", json.dumps({"inviteId": invite["id"]}))
            read, _ = checked(viewer, ["call", "get_galgame_script", "--args", "-"],
                              "view Galgame script", json.dumps({"input": project_input}))
            assert read["data"] == edited_script
            denied = viewer.run(["call", "update_galgame_line", "--args", "-"], json.dumps({
                **game_scope, "input": {"line_id": line["id"], "text": "viewer denied"}}))
            denial = command_error(denied)
            assert denied["exit_code"] != 0 and "项目权限不足，需要 editor 权限" in denial["message"], denial
            if args.galgame_request_previews:
                denied_preview = viewer.run(["call", "preview_galgame_pipeline_request", "--args", "-"],
                                            json.dumps({"input": {**project_input, "start_from_stage": "asset_generation"}}))
                assert denied_preview["exit_code"] != 0 and "项目权限不足，需要 editor 权限" in command_error(denied_preview)["message"]
                report["checks"].append({"name": "Galgame preview requires editor access", "exit_code": 0})
            viewed, _ = checked(viewer, ["call", "get_galgame_asset_plan", "--args", "-"],
                                "view Galgame asset plan", json.dumps({"input": project_input}))
            assert viewed["data"] == edited_asset_plan
            denied_plan = viewer.run(["call", "plan_galgame_assets", "--args", "-"], json.dumps({"input": project_input}))
            assert denied_plan["exit_code"] != 0 and "项目权限不足，需要 editor 权限" in command_error(denied_plan)["message"]
            report["galgame_script_edits"] = {"scene_id": scene_input["scene_id"], "line_id": line["id"],
                                               "viewer_mutation_denied": True}
            audio = io.BytesIO()
            with wave.open(audio, "wb") as wav:
                wav.setparams((1, 2, 8000, 0, "NONE", "not compressed"))
                wav.writeframes(bytes(16000))
            audio_input = {**project_input,
                "target_line_id": line["id"], "role": "bgm", "mime_type": "audio/wav", "file_name": "music.wav",
                "data_base64": base64.b64encode(audio.getvalue()).decode()}
            if args.galgame_publication_faults:
                binding = verify_galgame_audio_publication(cli, call, lifecycle, audio_input, database, package, data, report)
            else:
                binding = call("import_galgame_audio", {"input": audio_input})
            assert binding["asset"]["media_kind"] == "audio"
            manual_binding = {**project_input, "media_asset_id": binding["asset"]["id"],
                              "target_kind": "galgame_line", "target_id": line["id"], "role": "sfx"}
            denied = viewer.run(["call", "bind_galgame_media", "--args", "-"],
                                json.dumps({"input": manual_binding}))
            assert denied["exit_code"] != 0 and "项目权限不足，需要 editor 权限" in command_error(denied)["message"]
            for command, payload in (("save_media_authoring_document", save_branch),
                                     ("adopt_media_authoring_document", branch_base)):
                assert "项目权限不足，需要 editor 权限" in branch_error(command, payload, viewer)["message"]
            assert call("bind_galgame_media", {"input": manual_binding})["asset"] == binding["asset"]
            assert call("unbind_galgame_media", {"input": manual_binding}, destructive=True) == 1
            graph = script["story_graph"]
            revision = graph["revision"]
            graph["nodes"][0]["title"] = "手工修改的场景"
            save_input = {"projectId": game["id"], "input": {"expected_revision": revision, "graph": graph}}
            saved_graph = call("save_galgame_story_graph", save_input)
            assert saved_graph["revision"] == revision + 1 and saved_graph["nodes"][0]["title"] == "手工修改的场景"
            conflict = cli.run(["call", "save_galgame_story_graph", "--args", "-"], json.dumps(save_input))
            assert conflict["exit_code"] != 0 and "story_graph_revision" in command_error(conflict)["message"]
            if args.galgame_publication_faults:
                script_after_edit = call("get_galgame_script", {"input": project_input})
                model_calls = len(provider_log_entries(report_dir / "provider.jsonl"))
                assert call("start_galgame_pipeline", {"input": {**pipeline, "task_id": str(uuid.uuid4()),
                    "start_from_stage": "asset_generation"}}) == script_after_edit
                assert len(provider_log_entries(report_dir / "provider.jsonl")) == model_calls
                denied = cli.run(["call", "start_galgame_pipeline", "--args", "-"], json.dumps({"input": {
                    **pipeline, "task_id": str(uuid.uuid4()), "stop_after": "script"}}))
                assert denied["exit_code"] != 0 and "story_graph_manual_edits" in command_error(denied)["message"]
            slot = {"projectId": game["id"], "input": {"save_slot": "worker-check"}}
            assert call("get_galgame_story_runtime_state", slot) is None
            started = call("start_galgame_story_runtime", slot)
            edge = started["available_edges"][0]["id"]
            step = call("advance_galgame_story_runtime", {
                **slot, "input": {**slot["input"], "expected_step_index": started["state"]["step_index"], "edge_id": edge},
            })
            assert step["state"]["step_index"] == started["state"]["step_index"] + 1
            assert call("get_galgame_story_runtime_state", slot) == step

            exported = call("export_galgame_webgal", {"input": project_input})
            assert exported["mime_type"] == "application/zip"
            with ZipFile(io.BytesIO(base64.b64decode(exported["data_base64"], validate=True))) as archive:
                audio_path, = (name for name in archive.namelist() if name.endswith(".wav"))
                assert archive.read(audio_path) == audio.getvalue()
                assert any(name.endswith("start.txt") for name in archive.namelist())
                webgal_files = {name: hashlib.sha256(archive.read(name)).hexdigest()
                                for name in archive.namelist()}

            lifecycle("disable", "galgame")
            if args.galgame_request_previews:
                unavailable = cli.run(["call", "preview_galgame_pipeline_request", "--args", "-"],
                                      json.dumps({"input": project_input}))
                assert unavailable["exit_code"] != 0 and command_error(unavailable)["code"] == "package_unavailable"
                report["checks"].append({"name": "Galgame preview unavailable when the capability is disabled", "exit_code": 0})
            refused = cli.run(["call", "export_galgame_webgal", "--args", "-"],
                              json.dumps({"input": project_input}))
            refusal = {"exit_code": refused["exit_code"],
                       "code": command_error(refused)["code"] if refused["exit_code"] != 0 else None}
            report["galgame_export_disabled"] = refusal
            report["galgame_webgal_files"] = webgal_files
            assert refusal["code"] == "package_unavailable", refusal
            assert call("get_project", {"projectId": root["id"]})["id"] == root["id"]
            lifecycle("enable", "galgame")
            assert call("get_galgame_story_runtime_state", slot) == step
            restored_script = call("get_galgame_script", {"input": project_input})
            assert restored_script["scenes"] == edited_script["scenes"]
            assert call("get_galgame_asset_plan", {"input": project_input}) == edited_asset_plan

            from mock_openai.protocol import PNG_1X1_BASE64

            image_model = runtime_snapshot(provider_url)
            secure_json(report_dir / "galgame-image-model.json", {key: image_model[key] for key in (
                "schema_version", "image", "image_configs", "image_default_source", "client_context")})
            configure_mock_models(cli, report_dir / "galgame-image-model.json")
            portrait_spec = edited_asset_plan["portrait_expressions"][0]
            call("upload_portrait", {"input": {
                "project_id": root["id"], "profile_id": portrait_spec["target_entity_id"],
                "file_name": "galgame-reference.png", "mime_type": "image/png", "data_base64": PNG_1X1_BASE64,
                "portrait_type": "face", "prompt": "原作角色参考立绘", "set_primary": True,
            }})
            planned_specs = [edited_asset_plan["backgrounds"][0], edited_asset_plan["event_cgs"][0], portrait_spec]
            ids = {item["generation_spec_id"] for item in planned_specs}
            generation_input = {"input": {**project_input, "generation_spec_ids": sorted(ids),
                                           "width": 1024, "height": 1024}}
            before = len(provider_log_entries(report_dir / "provider.jsonl"))
            denied = viewer.run(["call", "run_galgame_asset_generation", "--args", "-"], json.dumps(generation_input))
            assert denied["exit_code"] != 0 and "权限不足" in command_error(denied)["message"]
            generated = call("run_galgame_asset_generation", generation_input)
            assert generated["generated_count"] == 3 and generated["skipped_completed_count"] == 0, generated
            assert {item["generation_spec_id"] for item in generated["items"]} == ids
            assert sum(item["generated_image_id"] is not None and item["binding_id"] is not None
                       for item in generated["items"]) == 2
            assert sum(item["portrait_id"] is not None for item in generated["items"]) == 1
            assert all(item["status"] == "completed" for item in generated["items"])
            after_generation = len(provider_log_entries(report_dir / "provider.jsonl"))
            assert after_generation > before
            reused = call("run_galgame_asset_generation", generation_input)
            assert reused == {**generated, "generated_count": 0, "skipped_completed_count": 3,
                              "items": [{**item, "generated_image_id": None} for item in generated["items"]]}
            assert len(provider_log_entries(report_dir / "provider.jsonl")) == after_generation
            report["galgame_asset_execution"] = {
                "generated": generated, "reused": reused, "provider_requests": after_generation - before,
            }
            report["galgame_without_video_service"] = {
                "project_id": game["id"], "script_id": script["id"], "audio_asset_id": binding["asset"]["id"],
                "story_graph_revision": saved_graph["revision"], "save_slot_step": step["state"]["step_index"],
                "webgal_audio_path": audio_path,
            }
            if args.galgame_source_sync:
                configure_mock_models(cli, report_dir / "galgame-model.json")
                verify_galgame_source_sync(
                    cli, call, lifecycle, database, root["id"], game["id"], chapter["id"],
                    report_dir, report, args.galgame_text_execution)
            if args.galgame_archives:
                args.galgame_archives.mkdir(parents=True, exist_ok=True)
                for command, project_key, suffix in (
                    ("export_project_family_data", "root_project_id", "a4n-family.zip"),
                    ("export_project_bundle_data", "project_id", "a4n-project.zip"),
                ):
                    result = call(command, {"input": {project_key: root["id"], "include_derived_projects": True}})
                    (args.galgame_archives / f"galgame.{suffix}").write_bytes(base64.b64decode(result["data_base64"], validate=True))
        report["project_id"] = project["id"]
        report["success"] = True
    except Exception as error:
        report["error"] = str(error)
        raise
    finally:
        stop = cli.run(["local", "stop", "--force"])
        report["cleanup_exit_code"] = stop["exit_code"]
        if stop["exit_code"] != 0:
            report["success"] = False
        secure_json(report_dir / "report.json", report)
        for process, log in reversed(processes):
            stop_process(process, log)
        assert stop["exit_code"] == 0, "Core local stop failed"
    print(json.dumps({"success": report["success"], "checks": len(report["checks"]), "goal_complete": False}))


if __name__ == "__main__":
    main()
