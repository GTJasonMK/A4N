use a4n_domain::shooting_script::ChapterShootingScriptV2;
use a4n_error::AppError;
use a4n_video_contract::VideoShootingScriptIdentityV1;
use a4n_video_host_contract::preparation::{
    PrepareVideoSegmentPlanSourceInput, PreparedVideoSegmentPlanSource,
};

use crate::VideoRecordApplication;

impl VideoRecordApplication {
    pub(crate) async fn prepare_video_segment_plan_source(
        &self,
        user_id: i64,
        input: PrepareVideoSegmentPlanSourceInput,
    ) -> Result<PreparedVideoSegmentPlanSource, AppError> {
        self.verify_editor(input.project_id, user_id).await?;
        let source = a4n_db::project::resolve_video_chapter_source(
            self.database.executor(),
            input.project_id,
            input.chapter_id,
        )
        .await
        .map_err(AppError::from)?;
        if source.content_sha256 != input.source_content_sha256 {
            return Err(AppError::InvalidArgument(
                "章节正文已变化，请重新加载视频片段规划".into(),
            ));
        }

        let db = self.database.executor();
        let existing =
            a4n_db::shooting_script::chapter_shooting_script_for_source(db, &source).await?;
        let confirmed =
            a4n_db::chapter_visual_plan::confirmed_chapter_visual_plan_for_source(db, &source)
                .await?
                .ok_or_else(|| {
                    AppError::NotFound(format!(
                        "视频项目 {} 的第 {} 章（章节 ID {}）未找到与当前来源版本匹配的拍摄剧本；请在本项目的“拍摄剧本”阶段生成场景",
                        source.requested_project_id,
                        source.chapter_number,
                        source.source_chapter_id,
                    ))
                })?;
        let director = a4n_domain::shooting_script::project_visual_plan_for_shooting_script(
            &confirmed.plan,
            &[],
        )
        .map_err(|error| AppError::InvalidArgument(error.to_string()))?;

        let (script, identity, source_complete) = match existing
            .filter(|script| script.matches_visual_plan(&confirmed))
        {
            Some(script) => {
                let record = &script.record;
                let shot_fingerprints = script
                    .script
                    .shot_content_fingerprints(&director)
                    .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
                let script_value = script.script;
                (
                    script_value,
                    VideoShootingScriptIdentityV1 {
                        record_id: record.id,
                        revision: record.revision,
                        source_revision_key: record.source_revision_key.clone(),
                        source_content_sha256: record.source_content_sha256.clone(),
                        script_sha256: record.script_sha256.clone(),
                        shot_fingerprints,
                    },
                    true,
                )
            }
            None => {
                let Some(target_narrative_unit_index) = input.target_narrative_unit_index else {
                    return Err(AppError::NotFound(format!(
                        "视频项目 {} 的第 {} 章（章节 ID {}）未找到与当前来源版本匹配的拍摄剧本；请在本项目的“拍摄剧本”阶段生成场景",
                        source.requested_project_id,
                        source.chapter_number,
                        source.source_chapter_id,
                    )));
                };
                let progress =
                    a4n_db::shooting_script::chapter_shooting_script_progress_for_source(
                        db, &source,
                    )
                    .await?
                    .ok_or_else(|| {
                        AppError::NotFound(format!(
                            "拍摄场景 {target_narrative_unit_index} 尚未完成，不能生成片段规划"
                        ))
                    })?;
                let script_json = serde_json::to_string(&progress.script)?;
                let shot_fingerprints = progress
                    .script
                    .shot_content_fingerprints(&director)
                    .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
                let script_value = progress.script;
                (
                    script_value,
                    VideoShootingScriptIdentityV1 {
                        record_id: progress.workflow_run_id,
                        revision: i32::try_from(progress.completed_unit_count).map_err(|_| {
                            AppError::InvalidArgument("已完成拍摄场景数量超出 i32 范围".into())
                        })?,
                        source_revision_key: format!(
                            "workflow:{}:unit:{}",
                            progress.workflow_run_id, target_narrative_unit_index
                        ),
                        source_content_sha256: source.content_sha256.clone(),
                        script_sha256: a4n_domain::source_text_hash(&script_json),
                        shot_fingerprints,
                    },
                    false,
                )
            }
        };

        let sync = script.plan_sync(&director);
        let scoped_shot_ids = director
            .narrative_units
            .iter()
            .enumerate()
            .filter(|(offset, _)| {
                input
                    .target_narrative_unit_index
                    .is_none_or(|index| *offset + 1 == index as usize)
            })
            .flat_map(|(_, unit)| unit.shots.iter().map(|shot| &shot.segment_id))
            .collect::<std::collections::HashSet<_>>();
        let stale = sync
            .stale_shot_ids
            .iter()
            .chain(&sync.missing_shot_ids)
            .filter(|id| scoped_shot_ids.contains(id))
            .collect::<Vec<_>>();
        if !stale.is_empty() {
            return Err(AppError::InvalidArgument(format!(
                "请先更新这些镜头的拍摄剧本: {stale:?}"
            )));
        }

        let source_shot_order = director
            .narrative_units
            .iter()
            .flat_map(|unit| unit.shots.iter().map(|shot| shot.segment_id.clone()))
            .collect();
        Ok(PreparedVideoSegmentPlanSource {
            shooting_script_identity: identity,
            shooting_script: scope_shooting_script(script, input.target_narrative_unit_index)?,
            source_shot_order,
            source_complete,
        })
    }
}

fn scope_shooting_script(
    mut script: ChapterShootingScriptV2,
    target_narrative_unit_index: Option<u32>,
) -> Result<ChapterShootingScriptV2, AppError> {
    if let Some(index) = target_narrative_unit_index {
        script
            .scenes
            .retain(|scene| scene.narrative_unit_index == index);
        if script.scenes.is_empty() {
            return Err(AppError::InvalidArgument(format!(
                "拍摄场景 {index} 尚未完成，不能生成片段规划"
            )));
        }
    }
    Ok(script)
}
