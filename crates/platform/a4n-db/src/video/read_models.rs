use a4n_db_models::models::ai::{generated_image, generated_video};
use a4n_domain::media::{
    CreateGeneratedImageRecordDraftInput, CreateGeneratedVideoRecordDraftInput,
    GeneratedImageRecord, GeneratedImageReferenceRecord, GeneratedVideoErrorStatusBatchInput,
    GeneratedVideoRecord, ImagePublicationFileFacts, UpdateGeneratedImageRecordInput,
    UpdateGeneratedVideoRecordInput, VideoFileProperties,
};
use a4n_domain::video_prompt::{
    ChapterVideoPromptPatch, ChapterVideoPromptRecord, ChapterVideoPromptSyncDraft,
    ChapterVideoPromptSyncPolicy, UpdateChapterVideoPromptRecordInput,
};
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, DatabaseTransaction, DbErr, EntityTrait, QueryFilter,
    QuerySelect, TransactionTrait, sea_query::Expr,
};
use serde_json::Value;

use super::VideoDbError;
use super::media_mapping::{
    generated_image_record_from_model, generated_image_reference_record_from_model,
    generated_video_record_from_model,
};
use super::prompts::record_mapping::{
    chapter_video_prompt_model_from_record, chapter_video_prompt_record_from_model,
};
use crate::generation::{
    RecordCompletedGenerationRunWithCheckpointInput, RecordStartedGenerationRunInput,
};

pub async fn generated_images_for_video_prompt_references<C: ConnectionTrait>(
    db: &C,
    project_id: i64,
    chapter_id: i64,
) -> Result<Vec<GeneratedImageReferenceRecord>, VideoDbError> {
    let project_ids = super::video_asset_project_ids_record(db, project_id).await?;
    generated_images_for_projects_chapter_by_id_desc(db, &project_ids, chapter_id)
        .await
        .map_err(VideoDbError::from)
}

fn image_records(images: Vec<generated_image::Model>) -> Vec<GeneratedImageRecord> {
    images
        .into_iter()
        .map(generated_image_record_from_model)
        .collect()
}

fn image_reference_records(
    images: Vec<generated_image::Reference>,
) -> Vec<GeneratedImageReferenceRecord> {
    images
        .into_iter()
        .map(generated_image_reference_record_from_model)
        .collect()
}

fn chapter_video_prompt_records(
    prompts: Vec<a4n_db_models::models::chapter::chapter_video_prompt::Model>,
) -> Vec<ChapterVideoPromptRecord> {
    prompts
        .into_iter()
        .map(chapter_video_prompt_record_from_model)
        .collect()
}

pub(crate) async fn generated_images_for_chapter_by_id_desc<C: ConnectionTrait>(
    db: &C,
    project_id: i64,
    chapter_id: i64,
) -> Result<Vec<GeneratedImageReferenceRecord>, DbErr> {
    super::generated_images_for_chapter_by_id_desc(db, project_id, chapter_id)
        .await
        .map(image_reference_records)
}

pub async fn generated_images_for_projects_chapter_by_id_desc<C: ConnectionTrait>(
    db: &C,
    project_ids: &[i64],
    chapter_id: i64,
) -> Result<Vec<GeneratedImageReferenceRecord>, DbErr> {
    super::generated_images_for_projects_chapter_by_id_desc(db, project_ids, chapter_id)
        .await
        .map(image_reference_records)
}

pub async fn generated_image_by_id<C: ConnectionTrait>(
    db: &C,
    image_id: i64,
) -> Result<Option<GeneratedImageRecord>, DbErr> {
    super::generated_image_by_id(db, image_id)
        .await
        .map(|image| image.map(generated_image_record_from_model))
}

pub async fn generated_images_by_ids(
    db: &impl crate::DbExecutor,
    image_ids: &[i64],
) -> Result<Vec<GeneratedImageRecord>, VideoDbError> {
    super::generated_images_by_ids(db, image_ids)
        .await
        .map(image_records)
}

pub async fn generated_images_for_project<C: ConnectionTrait>(
    db: &C,
    project_id: i64,
    image_ids: Option<Vec<i64>>,
) -> Result<Vec<GeneratedImageRecord>, DbErr> {
    super::generated_images_for_project(db, project_id, image_ids)
        .await
        .map(image_records)
}

pub async fn generated_images_for_projects<C: ConnectionTrait>(
    db: &C,
    project_ids: &[i64],
) -> Result<Vec<GeneratedImageRecord>, VideoDbError> {
    super::generated_images_for_projects(db, project_ids)
        .await
        .map(image_records)
}

pub async fn generated_images_for_chapter<C: ConnectionTrait>(
    db: &C,
    project_id: i64,
    chapter_id: i64,
) -> Result<Vec<GeneratedImageRecord>, DbErr> {
    super::generated_images_for_chapter(db, project_id, chapter_id)
        .await
        .map(image_records)
}

pub async fn video_library_explicit_image_records<C: ConnectionTrait>(
    db: &C,
    project_ids: &[i64],
    image_ids: &[i64],
) -> Result<Vec<GeneratedImageRecord>, DbErr> {
    super::video_library_explicit_image_records(db, project_ids, image_ids)
        .await
        .map(image_records)
}

pub async fn video_library_chapter_image_records<C: ConnectionTrait>(
    db: &C,
    project_ids: &[i64],
    chapter_id: i64,
) -> Result<Vec<GeneratedImageRecord>, DbErr> {
    super::video_library_chapter_image_records(db, project_ids, chapter_id)
        .await
        .map(image_records)
}

pub async fn portrait_reference_images_by_ids<C: ConnectionTrait>(
    db: &C,
    project_id: i64,
    image_ids: &[i64],
) -> Result<Vec<GeneratedImageRecord>, crate::character::CharacterPortraitRecordError> {
    crate::character::portrait_reference_images_by_ids(db, project_id, image_ids)
        .await
        .map(image_records)
}

pub async fn validated_video_reference_image_records<C: ConnectionTrait>(
    db: &C,
    project_id: i64,
    chapter_id: Option<i64>,
    reference_image_ids_json: Option<&Value>,
) -> Result<Vec<GeneratedImageRecord>, VideoDbError> {
    super::validated_video_reference_image_records(
        db,
        project_id,
        chapter_id,
        reference_image_ids_json,
    )
    .await
    .map(image_records)
}

pub async fn video_reference_images_for_editor(
    db: &impl crate::DbExecutor,
    user_id: i64,
    project_id: i64,
    chapter_id: Option<i64>,
    reference_image_ids_json: Option<&Value>,
) -> Result<Vec<GeneratedImageRecord>, a4n_error::AppError> {
    use a4n_domain::collaboration::ProjectAccessRole::Editor;

    crate::collaboration::verify_project_permission(db, project_id, user_id, Editor).await?;
    let images = validated_video_reference_image_records(
        db,
        project_id,
        chapter_id,
        reference_image_ids_json,
    )
    .await?;
    let project_ids: Vec<_> = images.iter().map(|image| image.project_id).collect();
    crate::collaboration::verify_project_permissions(db, &project_ids, user_id, Editor).await?;
    Ok(images)
}

pub async fn video_reference_candidate_image_records<C: ConnectionTrait>(
    db: &C,
    project_ids: &[i64],
    chapter_id: i64,
) -> Result<Vec<GeneratedImageRecord>, VideoDbError> {
    super::video_reference_candidate_image_records(db, project_ids, chapter_id)
        .await
        .map(image_records)
}

pub async fn update_generated_image_record<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    image_id: i64,
    input: UpdateGeneratedImageRecordInput,
) -> Result<GeneratedImageRecord, VideoDbError> {
    super::update_generated_image_record(db, image_id, input)
        .await
        .map(generated_image_record_from_model)
}

pub async fn create_generated_image_record<C>(
    db: &C,
    input: CreateGeneratedImageRecordDraftInput,
) -> Result<GeneratedImageRecord, VideoDbError>
where
    C: ConnectionTrait + TransactionTrait,
{
    super::create_generated_image_record(db, input)
        .await
        .map(generated_image_record_from_model)
}

pub async fn publish_image_publication<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    publication_id: &str,
    facts: ImagePublicationFileFacts,
) -> Result<GeneratedImageRecord, VideoDbError> {
    super::publish_image_publication(db, publication_id, facts)
        .await
        .map(generated_image_record_from_model)
}

pub async fn publish_image_publication_with_generation_run_checkpoint<C>(
    db: &C,
    publication_id: &str,
    facts: ImagePublicationFileFacts,
    generation_run: RecordCompletedGenerationRunWithCheckpointInput,
) -> Result<GeneratedImageRecord, VideoDbError>
where
    C: ConnectionTrait + TransactionTrait,
{
    super::publish_image_publication_with_generation_run_checkpoint(
        db,
        publication_id,
        facts,
        generation_run,
    )
    .await
    .map(generated_image_record_from_model)
}

pub async fn generated_video_by_id<C: ConnectionTrait>(
    db: &C,
    video_id: i64,
) -> Result<Option<GeneratedVideoRecord>, DbErr> {
    super::generated_video_by_id(db, video_id)
        .await
        .map(|video| video.map(generated_video_record_from_model))
}

pub async fn canvas_video_records_for_resume<C: ConnectionTrait>(
    db: &C,
    project_id: i64,
    graph_id: i64,
    node_id: i64,
    workflow_run_id: i64,
) -> Result<Vec<GeneratedVideoRecord>, DbErr> {
    use a4n_domain::video_workflow::{
        VIDEO_STATUS_COMPLETED, VIDEO_TYPE_CANVAS, WORKFLOW_MODE_CANVAS_VIDEO,
    };
    use generated_video::Column;

    let videos = generated_video::Entity::find()
        .filter(Column::ProjectId.eq(project_id))
        .filter(Column::ChapterId.is_null())
        .filter(Column::VideoType.eq(VIDEO_TYPE_CANVAS))
        .filter(Column::WorkflowMode.eq(WORKFLOW_MODE_CANVAS_VIDEO))
        .filter(Expr::cust_with_values(
            "(generated_video.metadata_json->'canvas')::jsonb @> $1::jsonb",
            [serde_json::json!({
                "graph_id": graph_id,
                "node_id": node_id,
                "workflow_run_id": workflow_run_id,
            })],
        ))
        .filter(
            Condition::any()
                .add(Column::Status.eq(VIDEO_STATUS_COMPLETED))
                .add(Column::ProviderJobId.is_not_null())
                .add(Expr::cust(
                    "EXISTS (SELECT 1 FROM video_provider_execution WHERE video_id = generated_video.id)",
                )),
        )
        .limit(2)
        .all(db)
        .await?;
    Ok(videos
        .into_iter()
        .map(generated_video_record_from_model)
        .collect())
}

pub async fn completed_chapter_continuity_source<C: ConnectionTrait>(
    db: &C,
    project_id: i64,
    chapter_id: i64,
    source_video_id: i64,
) -> Result<GeneratedVideoRecord, VideoDbError> {
    let source = generated_video_by_id(db, source_video_id)
        .await?
        .ok_or_else(|| {
            VideoDbError::InvalidArgument(format!(
                "连续性来源视频 #{source_video_id} 已不存在，请重新选择"
            ))
        })?;
    if source.project_id != project_id
        || source.chapter_id != Some(chapter_id)
        || source.status != a4n_domain::video_workflow::VIDEO_STATUS_COMPLETED
    {
        return Err(VideoDbError::InvalidArgument(format!(
            "连续性来源视频 #{source_video_id} 不再是当前章节的已完成视频，请重新选择"
        )));
    }
    Ok(source)
}

pub async fn generated_videos_for_chapter<C: ConnectionTrait>(
    db: &C,
    project_id: i64,
    chapter_id: i64,
) -> Result<Vec<GeneratedVideoRecord>, DbErr> {
    super::generated_videos_for_chapter(db, project_id, chapter_id)
        .await
        .map(|videos| {
            videos
                .into_iter()
                .map(generated_video_record_from_model)
                .collect()
        })
}

pub async fn generated_videos_by_ids<C: ConnectionTrait>(
    db: &C,
    video_ids: &[i64],
) -> Result<Vec<GeneratedVideoRecord>, DbErr> {
    super::generated_videos_by_ids(db, video_ids)
        .await
        .map(|videos| {
            videos
                .into_iter()
                .map(generated_video_record_from_model)
                .collect()
        })
}

pub async fn generated_videos_by_provider_job_id<C: ConnectionTrait>(
    db: &C,
    project_id: Option<i64>,
    provider_job_id: &str,
) -> Result<Vec<GeneratedVideoRecord>, DbErr> {
    super::generated_videos_by_provider_job_id(db, project_id, provider_job_id)
        .await
        .map(|videos| {
            videos
                .into_iter()
                .map(generated_video_record_from_model)
                .collect()
        })
}

pub async fn create_generated_video_record<C>(
    db: &C,
    input: CreateGeneratedVideoRecordDraftInput,
) -> Result<GeneratedVideoRecord, VideoDbError>
where
    C: ConnectionTrait + TransactionTrait,
{
    super::create_generated_video_record(db, input)
        .await
        .map(generated_video_record_from_model)
}

pub async fn create_generated_video_record_with_generation_run<C>(
    db: &C,
    input: CreateGeneratedVideoRecordDraftInput,
    generation_run: RecordStartedGenerationRunInput,
) -> Result<GeneratedVideoRecord, VideoDbError>
where
    C: ConnectionTrait + TransactionTrait,
{
    super::create_generated_video_record_with_generation_run(db, input, generation_run)
        .await
        .map(generated_video_record_from_model)
}

pub async fn create_prompt_generated_video_record_with_generation_run<C>(
    db: &C,
    input: CreateGeneratedVideoRecordDraftInput,
    generation_run: RecordStartedGenerationRunInput,
    prompt_id: i64,
) -> Result<GeneratedVideoRecord, VideoDbError>
where
    C: ConnectionTrait + TransactionTrait,
{
    super::create_prompt_generated_video_record_with_generation_run(
        db,
        input,
        generation_run,
        prompt_id,
    )
    .await
    .map(generated_video_record_from_model)
}

pub async fn update_generated_video_record<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    video_id: i64,
    input: UpdateGeneratedVideoRecordInput,
) -> Result<GeneratedVideoRecord, VideoDbError> {
    super::update_generated_video_record(db, video_id, input)
        .await
        .map(generated_video_record_from_model)
}

pub async fn update_generated_video_waiting_status_and_prompt_record<C>(
    db: &C,
    video_id: i64,
    prompt_id: Option<i64>,
    status: &str,
) -> Result<GeneratedVideoRecord, VideoDbError>
where
    C: ConnectionTrait + TransactionTrait,
{
    super::update_generated_video_waiting_status_and_prompt_record(db, video_id, prompt_id, status)
        .await
        .map(generated_video_record_from_model)
}

pub async fn mark_generated_video_error_status_and_prompt_record<C>(
    db: &C,
    video_id: i64,
    prompt_id: Option<i64>,
    status: &str,
    message: &str,
) -> Result<GeneratedVideoRecord, VideoDbError>
where
    C: ConnectionTrait + TransactionTrait,
{
    super::mark_generated_video_error_status_and_prompt_record(
        db, video_id, prompt_id, status, message,
    )
    .await
    .map(generated_video_record_from_model)
}

pub async fn mark_generated_videos_error_status_and_prompt_records(
    db: &impl crate::DbExecutor,
    inputs: &[GeneratedVideoErrorStatusBatchInput],
    message: &str,
) -> Result<Vec<i64>, VideoDbError> {
    super::mark_generated_videos_error_status_and_prompt_records(db, inputs, message).await
}

pub async fn mark_generated_video_job_and_prompt_record<C>(
    db: &C,
    video_id: i64,
    provider_job_id: &str,
    metadata_json: Option<Value>,
    prompt_id: Option<i64>,
) -> Result<GeneratedVideoRecord, VideoDbError>
where
    C: ConnectionTrait + TransactionTrait,
{
    super::mark_generated_video_job_and_prompt_record(
        db,
        video_id,
        provider_job_id,
        metadata_json,
        prompt_id,
    )
    .await
    .map(generated_video_record_from_model)
}

pub async fn mark_generated_video_completed_and_link_prompt_record<C>(
    db: &C,
    video_id: i64,
    file_path: &str,
    thumbnail_path: Option<&str>,
    properties: &VideoFileProperties,
    metadata_json: Option<Value>,
    prompt_id: Option<i64>,
) -> Result<GeneratedVideoRecord, VideoDbError>
where
    C: ConnectionTrait + TransactionTrait,
{
    super::mark_generated_video_completed_and_link_prompt_record(
        db,
        video_id,
        file_path,
        thumbnail_path,
        properties,
        metadata_json,
        prompt_id,
    )
    .await
    .map(generated_video_record_from_model)
}

pub fn chapter_video_prompt_from_model(
    model: a4n_db_models::models::chapter::chapter_video_prompt::Model,
) -> ChapterVideoPromptRecord {
    chapter_video_prompt_record_from_model(model)
}

pub async fn chapter_video_prompt_by_id(
    db: &impl crate::DbExecutor,
    prompt_id: i64,
) -> Result<Option<ChapterVideoPromptRecord>, VideoDbError> {
    super::chapter_video_prompt_by_id(db, prompt_id)
        .await
        .map(|prompt| prompt.map(chapter_video_prompt_record_from_model))
}

pub async fn chapter_video_prompts_for_batch_generation(
    db: &impl crate::DbExecutor,
    prompt_ids: &[i64],
) -> Result<Vec<ChapterVideoPromptRecord>, VideoDbError> {
    super::chapter_video_prompts_for_batch_generation(db, prompt_ids)
        .await
        .map(|prompts| {
            prompts
                .into_iter()
                .map(chapter_video_prompt_record_from_model)
                .collect()
        })
}

pub async fn chapter_video_prompts_for_chapter<C: ConnectionTrait>(
    db: &C,
    project_id: i64,
    chapter_id: i64,
) -> Result<Vec<ChapterVideoPromptRecord>, DbErr> {
    super::chapter_video_prompts_for_chapter(db, project_id, chapter_id)
        .await
        .map(chapter_video_prompt_records)
}

pub async fn sync_chapter_video_prompts_in_transaction(
    txn: &DatabaseTransaction,
    project_id: i64,
    chapter_id: i64,
    drafts: Vec<ChapterVideoPromptSyncDraft>,
    policy: ChapterVideoPromptSyncPolicy,
) -> Result<Vec<ChapterVideoPromptRecord>, VideoDbError> {
    super::prompts::consistency::sync_chapter_video_prompts_in_transaction(
        txn, project_id, chapter_id, drafts, policy,
    )
    .await
    .map(chapter_video_prompt_records)
}

pub async fn chapter_video_prompt_records_for_types<C: ConnectionTrait>(
    db: &C,
    project_id: i64,
    chapter_id: i64,
    prompt_types: &[&str],
) -> Result<Vec<ChapterVideoPromptRecord>, DbErr> {
    super::chapter_video_prompt_records_for_types(db, project_id, chapter_id, prompt_types)
        .await
        .map(chapter_video_prompt_records)
}

pub async fn chapter_video_prompt_workflow_records<C: ConnectionTrait>(
    db: &C,
    project_id: i64,
    chapter_id: i64,
    prompt_type: &str,
    workflow_mode: &str,
    exclude_running: bool,
) -> Result<Vec<ChapterVideoPromptRecord>, DbErr> {
    super::chapter_video_prompt_workflow_records(
        db,
        project_id,
        chapter_id,
        prompt_type,
        workflow_mode,
        exclude_running,
    )
    .await
    .map(chapter_video_prompt_records)
}

pub async fn chapter_video_prompt_segment_plan_records<C: ConnectionTrait>(
    db: &C,
    project_id: i64,
    chapter_id: i64,
    workflow_mode: &str,
    prompt_type: &str,
    only_plan_row: bool,
) -> Result<Vec<ChapterVideoPromptRecord>, DbErr> {
    super::chapter_video_prompt_segment_plan_records(
        db,
        project_id,
        chapter_id,
        workflow_mode,
        prompt_type,
        only_plan_row,
    )
    .await
    .map(chapter_video_prompt_records)
}

pub async fn chapter_video_prompt_workflow_shot_records<C: ConnectionTrait>(
    db: &C,
    project_id: i64,
    chapter_id: i64,
    workflow_mode: &str,
    prompt_type: &str,
    shot_number: i32,
) -> Result<Vec<ChapterVideoPromptRecord>, DbErr> {
    super::chapter_video_prompt_workflow_shot_records(
        db,
        project_id,
        chapter_id,
        workflow_mode,
        prompt_type,
        shot_number,
    )
    .await
    .map(chapter_video_prompt_records)
}

pub async fn update_chapter_video_prompt_record<C: ConnectionTrait>(
    db: &C,
    prompt: ChapterVideoPromptRecord,
    input: UpdateChapterVideoPromptRecordInput,
) -> Result<ChapterVideoPromptRecord, VideoDbError> {
    super::update_chapter_video_prompt_record(
        db,
        chapter_video_prompt_model_from_record(prompt),
        input,
    )
    .await
    .map(chapter_video_prompt_record_from_model)
}

pub async fn with_video_plan_source_sync<C: ConnectionTrait>(
    db: &C,
    prompt: ChapterVideoPromptRecord,
) -> Result<ChapterVideoPromptRecord, VideoDbError> {
    super::with_video_plan_source_sync(db, chapter_video_prompt_model_from_record(prompt))
        .await
        .map(chapter_video_prompt_record_from_model)
}

pub async fn completed_shared_segment_plan_for_source_hash(
    db: &impl crate::DbExecutor,
    project_id: i64,
    chapter_id: i64,
    source_hash: &str,
) -> Result<Option<ChapterVideoPromptRecord>, VideoDbError> {
    let Some(id) = super::completed_shared_segment_plan_id_for_source_hash(
        db,
        project_id,
        chapter_id,
        source_hash,
    )
    .await?
    else {
        return Ok(None);
    };
    let prompt = chapter_video_prompt_by_id(db, id)
        .await?
        .ok_or_else(|| VideoDbError::NotFound(format!("视频提示词 #{id} 不存在")))?;
    with_video_plan_source_sync(db, prompt).await.map(Some)
}

pub async fn validate_current_shared_segment_plan(
    db: &impl crate::DbExecutor,
    prompt: &ChapterVideoPromptRecord,
    project_id: i64,
    chapter_id: i64,
    source_hash: &str,
) -> Result<(), VideoDbError> {
    use a4n_domain::video_prompt as rules;
    use a4n_video_contract::chapter_generation::video_prompt_source_content_hash;

    if prompt.project_id != project_id
        || prompt.chapter_id != chapter_id
        || prompt.prompt_type != rules::PROMPT_TYPE_FRAME_SEGMENT_PLAN
        || prompt.workflow_mode != rules::WORKFLOW_MODE_SHARED_SEGMENT_PLAN
        || prompt.status != rules::STATUS_COMPLETED
        || prompt
            .metadata_json
            .as_ref()
            .and_then(|metadata| metadata.get("video_execution_identity"))
            .is_none()
    {
        return Err(VideoDbError::InvalidArgument(
            "目标片段规划不是当前章节已完成的共享片段规划".into(),
        ));
    }
    if video_prompt_source_content_hash(prompt.metadata_json.as_ref()) != Some(source_hash) {
        return Err(VideoDbError::InvalidArgument(
            "目标片段规划对应的章节正文已变化，请重新生成片段规划".into(),
        ));
    }
    let current = super::completed_shared_segment_plan_id_for_source_hash(
        db,
        project_id,
        chapter_id,
        source_hash,
    )
    .await?;
    if current != Some(prompt.id) {
        return Err(VideoDbError::InvalidArgument(
            "目标片段规划不是当前规划，请刷新后重试".into(),
        ));
    }
    Ok(())
}

pub async fn update_chapter_video_prompt_with_policy_expected<C>(
    db: &C,
    prompt_id: i64,
    input: ChapterVideoPromptPatch,
    allow_downstream: bool,
    expected_updated_at: &str,
) -> Result<ChapterVideoPromptRecord, VideoDbError>
where
    C: ConnectionTrait + TransactionTrait,
{
    super::prompts::consistency::update_chapter_video_prompt_with_policy_expected(
        db,
        prompt_id,
        input,
        allow_downstream,
        expected_updated_at,
    )
    .await
    .map(chapter_video_prompt_record_from_model)
}

pub async fn update_chapter_video_segment_plan_in_transaction(
    tx: &impl crate::DbTransactionExecutor,
    expected: &ChapterVideoPromptRecord,
    metadata_json: Value,
) -> Result<ChapterVideoPromptRecord, VideoDbError> {
    let prompt = super::prompts::consistency::update_chapter_video_segment_plan_in_transaction(
        tx,
        expected,
        metadata_json,
    )
    .await?;
    super::with_video_plan_source_sync(tx, prompt)
        .await
        .map(chapter_video_prompt_record_from_model)
}

pub async fn update_chapter_video_prompt_with_generation_run_checkpoint_expected<C>(
    db: &C,
    prompt_id: i64,
    input: ChapterVideoPromptPatch,
    metadata_json: Option<Value>,
    allow_downstream: bool,
    expected_updated_at: Option<&str>,
    generation_run: RecordCompletedGenerationRunWithCheckpointInput,
) -> Result<ChapterVideoPromptRecord, VideoDbError>
where
    C: ConnectionTrait + TransactionTrait,
{
    super::prompts::consistency::update_chapter_video_prompt_with_generation_run_checkpoint_expected(
        db,
        prompt_id,
        input,
        metadata_json,
        allow_downstream,
        expected_updated_at,
        generation_run,
    )
    .await
    .map(chapter_video_prompt_record_from_model)
}
