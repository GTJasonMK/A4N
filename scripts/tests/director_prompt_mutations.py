"""Exercise prompt mutations against the disposable CLI stack."""

import json
import os
import time
from pathlib import Path
from urllib.parse import urlsplit

from run_cli_contract_e2e import provider_log_entries
from run_core_package_cli_e2e import isolated_project_sql


def verify_prompt_mutations(call, project_id, prompt, video, provider_log, report):
    database = urlsplit(os.environ["A4N_DATABASE_URL"])
    assert (database.hostname, database.username, database.path) == ("127.0.0.1", "a4n_test", "/a4n_test")
    sql = isolated_project_sql(database, project_id)
    prompt_id, video_id = prompt["id"], video["id"]
    video_file = Path(os.environ["A4N_DATA_DIR"]) / video["file_path"]

    def snapshot():
        result = json.loads(sql("""
            SELECT json_build_object(
              'prompt', (SELECT row_to_json(p) FROM chapter_video_prompt p WHERE id = :'prompt_id'::bigint),
              'video', (SELECT row_to_json(v) FROM generated_video v WHERE id = :'video_id'::bigint),
              'tail_frames', ARRAY(SELECT id FROM generated_image WHERE image_type = 'video_tail_frame'
                  AND metadata_json->'generation_context'->>'video_id' = :'video_id' ORDER BY id),
              'workflow_status', (SELECT status FROM workflow_run WHERE business_key = 'video_provider_job:' || :'video_id'
                  ORDER BY updated_at DESC, id DESC LIMIT 1),
              'audit', ARRAY(SELECT id FROM generation_run WHERE project_id = :'project_id'::bigint
                  AND step_key = 'optimize_chapter_video_prompt' ORDER BY id),
              'outbox', ARRAY(SELECT dedupe_key FROM project_cleanup_outbox
                  WHERE dedupe_key = 'generated-video-delete:' || :'video_id'));
        """, prompt_id=prompt_id, video_id=video_id))
        result["file"] = video_file.is_file()
        return result

    def reject_delete(table, record_id, command, args, *, raw=False):
        sql("SELECT setval('fixture_prompt_mutation_reached', 1, false);")
        sql(f"""
            CREATE TRIGGER fixture_reject_prompt_mutation BEFORE DELETE ON {table}
            FOR EACH ROW WHEN (OLD.id = :record_id)
            EXECUTE FUNCTION fixture_reject_prompt_mutation();
        """, record_id=record_id)
        try:
            call(command, args, raw=raw, destructive=True, failure="fixture_prompt_mutation")
            assert sql("SELECT is_called FROM fixture_prompt_mutation_reached;") == "t"
        finally:
            sql(f"DROP TRIGGER fixture_reject_prompt_mutation ON {table};")

    sql("""
        CREATE SEQUENCE fixture_prompt_mutation_reached;
        CREATE FUNCTION fixture_reject_prompt_mutation() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
          PERFORM nextval('fixture_prompt_mutation_reached');
          RAISE EXCEPTION 'fixture_prompt_mutation';
        END;
        $$;
    """)
    rows = call("list_chapter_video_prompts", {"projectId": project_id, "chapterId": prompt["chapter_id"]}, raw=True)
    current = next(row for row in rows if row["id"] == prompt_id)
    before = snapshot()
    assert before["prompt"]["generated_video_id"] == video_id and before["file"] and not before["outbox"]
    assert before["tail_frames"], "the fixture must exercise tail-frame cleanup"
    update = {"promptId": prompt_id, "input": {
        "expected_updated_at": current["updated_at"],
        "duration_secs": current["duration_secs"] + 1,
        "downstream_strategy": "reject",
    }}
    optimize = {"promptId": prompt_id, "input": {
        "expected_updated_at": current["updated_at"],
        "instruction": "调整灯光色温，保留人物和剧情。",
        "downstream_strategy": "reject",
    }}
    provider_before = len(provider_log_entries(provider_log))
    call("update_chapter_video_prompt", update, raw=True, failure="已有 1 个下游派生产物")
    call("optimize_chapter_video_prompt", optimize, raw=True, failure="已有 1 个下游派生产物")
    assert len(provider_log_entries(provider_log)) == provider_before and snapshot() == before
    report["checks"].append("reject strategy protects the current video and skips model I/O")
    update["input"]["downstream_strategy"] = "keep_downstream"
    kept = call("update_chapter_video_prompt", update, raw=True)
    assert kept["prompt"]["generated_video_id"] == video_id
    assert kept["deletion"] == {"deleted_prompt_ids": [], "deleted_image_ids": [], "deleted_video_ids": []}
    after_keep = snapshot()
    assert after_keep["video"] == before["video"] and after_keep["tail_frames"] == before["tail_frames"]
    assert after_keep["file"] and not after_keep["outbox"]
    before = after_keep
    update["input"]["expected_updated_at"] = kept["prompt"]["updated_at"]
    update["input"]["duration_secs"] += 1
    optimize["input"]["expected_updated_at"] = kept["prompt"]["updated_at"]
    report["checks"].append("keep strategy updates the prompt while retaining the linked video and tail frame")
    paused = sql("""
        UPDATE workflow_run SET status = 'interrupted', can_resume = TRUE
        WHERE business_key = 'video_provider_job:' || :'video_id' AND status = 'completed'
        RETURNING id;
    """, video_id=video_id)
    assert paused.isdigit()
    before = snapshot()
    assert before["workflow_status"] == "interrupted"
    update["input"]["downstream_strategy"] = "delete_downstream"
    optimize["input"]["downstream_strategy"] = "delete_downstream"
    delete = {"prompt_id": prompt_id, "downstream_strategy": "delete_downstream"}
    reject_delete("generated_video", video_id, "update_chapter_video_prompt", update, raw=True)
    assert snapshot() == before
    reject_delete("chapter_video_prompt", prompt_id, "delete_chapter_video_prompt", delete)
    assert snapshot() == before
    reject_delete("generated_video", video_id, "optimize_chapter_video_prompt", optimize, raw=True)
    assert snapshot() == before
    requests = provider_log_entries(provider_log)[provider_before:]
    first, corrected = [entry["body"] for entry in requests]
    assert all(entry["path"].endswith("/chat/completions") for entry in requests)
    assert corrected["messages"][:-1] == first["messages"]
    feedback = json.loads(corrected["messages"][-1]["content"])
    assert feedback["kind"] == "model_output_correction"
    assert "优化结果 motion_prompt 不能为空" in json.dumps(feedback, ensure_ascii=False)
    report["checks"].append("missing motion passes the output schema and triggers one business correction")
    report["checks"].append("edit, delete and optimization roll back prompt, video, tail frame, workflow, audit and file intent")

    optimized = call("optimize_chapter_video_prompt", optimize, raw=True)
    assert optimized["deletion"] == {
        "deleted_prompt_ids": [], "deleted_image_ids": [], "deleted_video_ids": [video_id],
    }
    assert "灰蓝色顶灯" in optimized["prompt"]["visual_prompt"]
    assert optimized["prompt"]["motion_prompt"]
    assert optimized["prompt"]["negative_prompt"] is None
    assert optimized["prompt"]["generated_video_id"] is None
    after = snapshot()
    assert after["video"] is None and after["tail_frames"] == []
    assert after["workflow_status"] == "cancelled"
    assert len(after["audit"]) == len(before["audit"]) + 1
    assert after["outbox"] == [f"generated-video-delete:{video_id}"]
    assert provider_log_entries(provider_log)[provider_before:] == requests
    deadline = time.monotonic() + 30
    while video_file.exists() and time.monotonic() < deadline:
        time.sleep(0.2)
    assert not video_file.exists()
    report["checks"].append("retry publishes the corrected optimization and cleans files without another model request")

    update["input"].update(
        expected_updated_at=optimized["prompt"]["updated_at"],
        downstream_strategy="keep_downstream",
    )
    updated = call("update_chapter_video_prompt", update, raw=True)
    assert updated["prompt"]["duration_secs"] == update["input"]["duration_secs"]
    call("update_chapter_video_prompt", update, raw=True, failure="已被其他操作修改")
    removed = call("delete_chapter_video_prompt", delete, destructive=True)
    assert removed["deletion"]["deleted_prompt_ids"] == [prompt_id] and snapshot()["prompt"] is None
    report["checks"].append("ordinary updates reject stale versions and deletion returns the removed prompt")
