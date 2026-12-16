use a4n_db::source_sync;
use a4n_domain::{collaboration::ProjectAccessRole, media_authoring::AdaptationTarget};
use a4n_error::AppError;
use a4n_galgame_core::pipeline::{
    GalgameChapterAdaptation, GalgamePipelinePromptContext, GalgamePipelineSourceSpan,
    galgame_adaptation_projection,
    json::{GalgameAdaptationProjection, GalgameBranchDesign},
    prompt::{
        GalgamePipelinePromptChapter, GalgamePipelinePromptSourceSpan, galgame_source_markers,
        galgame_speaker_profiles_from_prompt_records,
    },
    source_sync::validate_galgame_scene_regeneration_plan_for_apply,
};
use a4n_galgame_host_contract::pipeline::{
    GalgameSceneRegenerationPlan, GalgameSceneRegenerationRequest,
};

use crate::{GalgameRecordWorker, pipeline_execution::PipelineWorkerHost};

mod stages;

impl GalgameRecordWorker {
    pub(super) async fn regenerate_scene(
        &self,
        user_id: i64,
        input: GalgameSceneRegenerationRequest,
        host: &mut dyn PipelineWorkerHost,
    ) -> Result<GalgameSceneRegenerationPlan, AppError> {
        let db = self.database.executor();
        self.verify_project_access(user_id, input.project_id, ProjectAccessRole::Editor)
            .await?;
        let run = source_sync::load_source_sync_apply_workflow(db, input.workflow_run_id).await?;
        if run.id != input.sync_run_id || run.derived_project_id != input.project_id {
            return Err(AppError::Forbidden(
                "Galgame 场景重生成与当前源同步范围不同".into(),
            ));
        }
        self.verify_project_access(user_id, run.root_project_id, ProjectAccessRole::Editor)
            .await?;
        let mut conflicts = source_sync::source_sync_conflict_records_for_decisions(
            db,
            run.id,
            &[input.conflict_id],
            "prepare_source_sync_decision",
        )
        .await?;
        let conflict =
            conflicts
                .remove(&input.conflict_id)
                .ok_or_else(|| AppError::InvalidState {
                    current: format!(
                        "missing_source_sync_conflict_for_decision_{}",
                        input.conflict_id
                    ),
                    operation: "prepare_source_sync_decision".into(),
                })?;
        let source = source_sync::galgame_scene_regeneration_source_record_from_records(
            db,
            &run,
            &conflict,
            input.scene_id,
        )
        .await?;
        let unit_id = source
            .scene
            .adaptation_unit_id
            .as_deref()
            .filter(|id| !id.trim().is_empty())
            .ok_or_else(|| {
                AppError::InvalidArgument(format!(
                    "Galgame 场 {} 缺少本地改编单元身份",
                    source.scene.id
                ))
            })?;
        let previous_plan_id = source.scene.adaptation_plan_id.ok_or_else(|| {
            AppError::InvalidArgument(format!("Galgame 场 {} 缺少本地改编计划", source.scene.id))
        })?;
        let snapshot_chapter = &source.new_snapshot_chapter;
        let mut sources = a4n_db::project::resolve_snapshot_sources(
            db,
            run.derived_project_id,
            run.root_project_id,
            run.to_snapshot_id,
            &[snapshot_chapter.source_chapter_id],
        )
        .await?;
        let target = sources
            .pop()
            .ok_or_else(|| AppError::InvalidArgument("目标章节来源不存在".into()))?;
        host.adapt_synced_chapter(target.source_chapter_id, previous_plan_id)
            .await?;
        let adaptation =
            a4n_db::media_authoring::current_adaptation(db, &target, AdaptationTarget::Galgame)
                .await?
                .filter(|prepared| {
                    prepared.record.status
                        == a4n_domain::media_authoring::AuthoringDocumentStatus::Adopted
                })
                .ok_or_else(|| AppError::NotFound("本次源同步的已采用改编计划不存在".into()))?;
        let chapter = GalgamePipelinePromptChapter {
            source_snapshot_chapter_id: snapshot_chapter.id,
            source_chapter_id: snapshot_chapter.source_chapter_id,
            chapter_number: snapshot_chapter.chapter_number,
            title: snapshot_chapter.title.clone(),
            summary: snapshot_chapter.summary.clone(),
            content_hash: snapshot_chapter.content_hash.clone(),
            content: snapshot_chapter.content.clone(),
            source_spans: source
                .anchors
                .iter()
                .map(|anchor| GalgamePipelinePromptSourceSpan {
                    id: format!("ch{}:ta{}", snapshot_chapter.chapter_number, anchor.id),
                    text_anchor_id: anchor.id,
                    source_snapshot_chapter_id: snapshot_chapter.id,
                    paragraph_index: anchor.paragraph_index,
                    start_offset: anchor.start_offset,
                    end_offset: anchor.end_offset,
                    text: anchor.quote.clone(),
                })
                .collect(),
        };
        let profiles =
            a4n_db::galgame::galgame_speaker_profile_records(db, run.root_project_id).await?;
        let context = GalgamePipelinePromptContext {
            project_id: run.derived_project_id,
            root_project_id: run.root_project_id,
            source_snapshot_id: run.to_snapshot_id,
            source_spans: chapter
                .source_spans
                .iter()
                .map(|span| GalgamePipelineSourceSpan {
                    id: span.id.clone(),
                    text_anchor_id: span.text_anchor_id,
                    source_snapshot_chapter_id: span.source_snapshot_chapter_id,
                    chapter_number: chapter.chapter_number,
                })
                .collect(),
            chapters: vec![chapter],
            speaker_profiles: galgame_speaker_profiles_from_prompt_records(&profiles),
            adaptations: vec![GalgameChapterAdaptation {
                source_chapter_id: target.source_chapter_id,
                source_snapshot_chapter_id: snapshot_chapter.id,
                chapter_number: target.chapter_number,
                adaptation_plan_id: adaptation.record.id,
                adaptation_plan_revision: adaptation.record.revision,
                plan: adaptation.plan,
            }],
        };
        let mut scene = galgame_adaptation_projection(&context)?
            .scenes
            .into_iter()
            .find(|scene| scene.unit_id == unit_id)
            .ok_or_else(|| AppError::InvalidState {
                current: format!("目标改编计划中不存在单元 {unit_id}"),
                operation: "更新 Galgame 场景；需要先处理原文删除或单元重排决策".into(),
            })?;
        scene.index = 1;
        let projection = GalgameAdaptationProjection {
            scenes: vec![scene],
        };
        let branch = GalgameBranchDesign {
            choices: Vec::new(),
        };
        let markers = galgame_source_markers(&context.chapters)?;
        let mut plan =
            stages::regenerate_scene_stages(host, &context, &projection, &branch, &markers).await?;
        plan.scene.scene_index = source.scene.scene_index;
        let anchors = source.anchors.iter().map(|anchor| anchor.id).collect();
        validate_galgame_scene_regeneration_plan_for_apply(
            &plan,
            source.scene.scene_index,
            snapshot_chapter.id,
            &anchors,
        )?;
        Ok(plan)
    }
}
