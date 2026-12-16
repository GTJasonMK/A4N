use super::super::CreateGeneratedVideoRecordInput;
use crate::generation::{RecordStartedGenerationRunInput, record_started_generation_run};
use crate::video::VideoDbError;
use a4n_db_models::models::ai::generated_video;
use a4n_domain::generation::GenerationRunTraceTarget;
use a4n_domain::media::CreateGeneratedVideoRecordDraftInput;
use sea_orm::ConnectionTrait;
use serde_json::{Map, Value, json};

/// 组装「视频 provider 生成已开始」的 generation_run 输入。
#[inline]
pub fn started_video_generation_run_input(
    video: &CreateGeneratedVideoRecordDraftInput,
    step_key: &str,
    title: &str,
    provider: String,
    prompt_template_name: Option<&str>,
    request_json: Value,
) -> RecordStartedGenerationRunInput {
    let prompt_template_names_json = prompt_template_name.map(|name| json!([name]));
    let metadata = video.metadata_json.as_ref();
    let source_refs_json = metadata
        .and_then(|value| value.get("source"))
        .map(|source| json!({ "source": source }));
    let media_refs_json = metadata.and_then(|value| {
        let mut media = Map::new();
        for key in [
            "material_reference_image_ids",
            "material_reference_image_count",
            "prompt_reference_image_ids",
            "prompt_reference_image_count",
            "provider_reference_image_ids",
            "provider_reference_image_count",
            "start_frame_image_id",
            "boundary_frame_image_ids",
            "boundary_frame_image_count",
            "reference_media",
        ] {
            if let Some(field) = value.get(key) {
                media.insert(key.to_string(), field.clone());
            }
        }
        (!media.is_empty()).then_some(Value::Object(media))
    });
    RecordStartedGenerationRunInput {
        project_id: video.project_id,
        workflow: "video_generation".to_string(),
        step_key: step_key.to_string(),
        title: title.to_string(),
        model_kind: "video".to_string(),
        provider: Some(provider),
        model: Some(video.model.clone()),
        prompt_template_names_json,
        prompt_template_hashes_json: None,
        rendered_messages_json: None,
        rendered_prompts_json: Some(json!({
            "prompt": video.prompt,
            "negative_prompt": video.negative_prompt,
        })),
        input_variables_json: None,
        source_refs_json,
        media_refs_json,
        request_json: Some(request_json),
        targets: Vec::new(),
    }
}

#[cfg(test)]
mod trace_tests {
    use super::*;
    fn draft() -> CreateGeneratedVideoRecordDraftInput {
        CreateGeneratedVideoRecordDraftInput {
            project_id: 7,
            chapter_id: Some(1),
            video_type: a4n_domain::video_workflow::VIDEO_TYPE_CHAPTER.into(),
            workflow_mode: Some("boundary_frames".into()),
            prompt: "p".into(),
            negative_prompt: None,
            model: "m".into(),
            width: 1280,
            height: 720,
            duration_secs: 4.0,
            fps: 24,
            source_video_id: None,
            source_image_id: None,
            provider_job_id: None,
            metadata_json: Some(json!({
                "source": {"kind": "prompt"},
                "prompt_reference_image_ids": [1, 2],
            })),
        }
    }

    #[test]
    fn started_run_copies_project_model_and_media_refs() {
        let input = started_video_generation_run_input(
            &draft(),
            "generate_chapter_video",
            "章节视频 provider 生成",
            "backend".into(),
            Some("chapter_video_prompt"),
            json!({"preview": true}),
        );
        assert_eq!(input.project_id, 7);
        assert_eq!(input.workflow, "video_generation");
        assert_eq!(input.step_key, "generate_chapter_video");
        assert_eq!(input.model_kind, "video");
        assert_eq!(input.provider.as_deref(), Some("backend"));
        assert_eq!(input.model.as_deref(), Some("m"));
        assert!(input.source_refs_json.is_some());
        assert!(input.media_refs_json.is_some());
        assert_eq!(
            input
                .prompt_template_names_json
                .as_ref()
                .and_then(|v| v.as_array())
                .map(|a| a.len()),
            Some(1)
        );
    }
}

pub(super) fn validate_generation_run_for_video(
    input: &CreateGeneratedVideoRecordInput,
    generation_run: &RecordStartedGenerationRunInput,
) -> Result<(), VideoDbError> {
    if generation_run.project_id != input.project_id {
        return Err(VideoDbError::InvalidArgument(
            "视频生成运行记录 project_id 与视频资产不一致".to_string(),
        ));
    }
    if !generation_run.targets.is_empty() {
        return Err(VideoDbError::InvalidArgument(
            "视频生成运行记录目标由视频服务绑定，调用方不能预填 targets".to_string(),
        ));
    }
    Ok(())
}

pub(super) async fn record_video_generation_run<C>(
    db: &C,
    video: &generated_video::Model,
    mut generation_run: RecordStartedGenerationRunInput,
) -> Result<(), VideoDbError>
where
    C: ConnectionTrait,
{
    generation_run.targets = vec![GenerationRunTraceTarget {
        target_kind: video.video_type.clone(),
        target_table: "generated_video".to_string(),
        target_id: video.id,
    }];
    record_started_generation_run(db, generation_run)
        .await
        .map_err(VideoDbError::from)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video_input(project_id: i64) -> CreateGeneratedVideoRecordInput {
        CreateGeneratedVideoRecordInput {
            project_id,
            chapter_id: None,
            video_type: a4n_domain::video_workflow::VIDEO_TYPE_CANVAS.to_string(),
            workflow_mode: a4n_domain::video_workflow::WORKFLOW_MODE_CANVAS_VIDEO.to_string(),
            prompt: "prompt".to_string(),
            negative_prompt: None,
            model: "test".to_string(),
            width: 1280,
            height: 720,
            duration_secs: 5.0,
            fps: 24,
            source_video_id: None,
            source_image_id: None,
            provider_job_id: None,
            metadata_json: None,
        }
    }

    fn generation_run(project_id: i64) -> RecordStartedGenerationRunInput {
        RecordStartedGenerationRunInput {
            project_id,
            workflow: "video_generation".to_string(),
            step_key: "provider_request".to_string(),
            title: "视频生成".to_string(),
            model_kind: "video".to_string(),
            provider: None,
            model: None,
            prompt_template_names_json: None,
            prompt_template_hashes_json: None,
            rendered_messages_json: None,
            rendered_prompts_json: None,
            input_variables_json: None,
            source_refs_json: None,
            media_refs_json: None,
            request_json: None,
            targets: Vec::new(),
        }
    }

    #[test]
    fn generated_video_generation_run_rejects_scope_mismatch_or_prefilled_targets() {
        let input = video_input(7);
        let error = validate_generation_run_for_video(&input, &generation_run(8)).unwrap_err();
        assert!(matches!(
            error,
            VideoDbError::InvalidArgument(message)
                if message == "视频生成运行记录 project_id 与视频资产不一致"
        ));

        let mut run = generation_run(7);
        run.targets.push(GenerationRunTraceTarget {
            target_kind: "generated_video".to_string(),
            target_table: "generated_video".to_string(),
            target_id: 1,
        });
        let error = validate_generation_run_for_video(&input, &run).unwrap_err();
        assert!(matches!(
            error,
            VideoDbError::InvalidArgument(message)
                if message == "视频生成运行记录目标由视频服务绑定，调用方不能预填 targets"
        ));
    }
}
