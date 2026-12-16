use a4n_api_contract::galgame::GalgameSpeakerProfile;
use a4n_db::{
    DbExecutor, galgame::GalgamePipelinePromptContextRecord, project::ProjectFamilyContext,
};
use a4n_domain::media_authoring::AdaptationPlanV1;
use a4n_error::AppError;
use serde::Serialize;

use super::prompt::{
    GalgamePipelinePromptChapter, galgame_pipeline_source_spans_from_prompt_chapters,
    galgame_prompt_chapter_from_snapshot, galgame_speaker_profiles_from_prompt_records,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GalgamePipelineSourceSpan {
    pub id: String,
    pub text_anchor_id: i64,
    pub source_snapshot_chapter_id: i64,
    pub chapter_number: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct GalgamePipelinePromptContext {
    pub project_id: i64,
    pub root_project_id: i64,
    pub source_snapshot_id: i64,
    pub chapters: Vec<GalgamePipelinePromptChapter>,
    pub source_spans: Vec<GalgamePipelineSourceSpan>,
    pub speaker_profiles: Vec<GalgameSpeakerProfile>,
    pub adaptations: Vec<GalgameChapterAdaptation>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GalgameChapterAdaptation {
    pub source_chapter_id: i64,
    pub source_snapshot_chapter_id: i64,
    pub chapter_number: i32,
    pub adaptation_plan_id: i64,
    pub adaptation_plan_revision: i32,
    pub plan: AdaptationPlanV1,
}

pub async fn load_galgame_prompt_context(
    db: &impl DbExecutor,
    context: &ProjectFamilyContext,
) -> Result<GalgamePipelinePromptContext, AppError> {
    let root_project_id = context.root_project.id;
    let source_snapshot_id = context.source_snapshot.id;
    let record = a4n_db::galgame::galgame_pipeline_prompt_context_record(
        db,
        root_project_id,
        source_snapshot_id,
    )
    .await?;
    galgame_pipeline_prompt_context_from_record(
        context.project.id,
        root_project_id,
        source_snapshot_id,
        record,
    )
}

/// 将 DB 层管线提示词上下文 read model 装配为 service 侧 DTO。
pub fn galgame_pipeline_prompt_context_from_record(
    project_id: i64,
    root_project_id: i64,
    source_snapshot_id: i64,
    record: GalgamePipelinePromptContextRecord,
) -> Result<GalgamePipelinePromptContext, AppError> {
    if record.chapters.is_empty() {
        return Err(AppError::InvalidState {
            current: "source_snapshot_has_no_chapters".to_string(),
            operation: "load_galgame_pipeline_prompt_context".to_string(),
        });
    }
    let mut prompt_chapters = Vec::with_capacity(record.chapters.len());
    for chapter in record.chapters {
        prompt_chapters.push(galgame_prompt_chapter_from_snapshot(
            &chapter.chapter,
            &chapter.text_anchors,
        )?);
    }
    let source_spans = galgame_pipeline_source_spans_from_prompt_chapters(&prompt_chapters);
    Ok(GalgamePipelinePromptContext {
        project_id,
        root_project_id,
        source_snapshot_id,
        speaker_profiles: galgame_speaker_profiles_from_prompt_records(&record.speaker_profiles),
        chapters: prompt_chapters,
        source_spans,
        adaptations: Vec::new(),
    })
}
