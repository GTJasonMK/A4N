use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use a4n_domain::ImageSize;
pub use a4n_domain::chapter_visual_plan::*;

pub const VISUAL_PLAN_OUTLINE_PAGE_MAX: u32 = 100;
pub const VISUAL_PLAN_SCENES_PAGE_MAX: u32 = 100;
pub const VISUAL_PLAN_SOURCE_PAGE_MAX: u32 = 2_000;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ChapterVisualPlanSourceInput {
    #[schemars(range(min = 1))]
    pub project_id: i64,
    #[schemars(range(min = 1))]
    pub source_chapter_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SaveChapterVisualPlanDraftInput {
    #[serde(default)]
    pub operation_id: Option<String>,
    #[schemars(range(min = 1))]
    pub project_id: i64,
    #[schemars(range(min = 1))]
    pub source_chapter_id: i64,
    pub authoring_mode: ChapterVisualPlanAuthoringMode,
    /// For a new plan, both record_id and expected_revision must be null.
    /// For an existing draft, use its observed record ID and revision.
    #[schemars(range(min = 1))]
    pub record_id: Option<i64>,
    #[schemars(range(min = 1))]
    pub expected_revision: Option<i32>,
    /// Supply the source hash used for a source-dependent rewrite.
    #[serde(default)]
    pub expected_source_hash: Option<String>,
    /// Required for an Agent write bound to an editor view; obtained by inspect_editor_target.
    #[serde(default)]
    pub editor_revision: Option<String>,
    /// Complete timeline structure, initially available as get_chapter_visual_plan.starter_plan.
    pub plan: ChapterVisualPlanV3,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ChapterVisualPlanRecordInput {
    #[schemars(range(min = 1))]
    pub project_id: i64,
    #[schemars(range(min = 1))]
    pub source_chapter_id: i64,
    #[schemars(range(min = 1))]
    pub record_id: i64,
    #[schemars(range(min = 1))]
    pub expected_revision: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct ChapterVisualPlanRecordSummary {
    pub id: i64,
    pub plan_version: i32,
    pub revision: i32,
    pub status: ChapterVisualPlanStatus,
    pub authoring_mode: ChapterVisualPlanAuthoringMode,
    pub source_content_sha256: String,
    pub plan_sha256: String,
    pub confirmed_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct ChapterVisualPlanView {
    #[serde(default)]
    pub edit_receipt: Option<VisualPlanEditReceipt>,
    pub record: ChapterVisualPlanRecordSummary,
    pub plan: ChapterVisualPlanV3,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct ChapterVisualPlanSetView {
    #[serde(default)]
    pub edit_cursor: i64,
    pub source: ChapterVisualPlanSourceView,
    pub scene_choices: Vec<ChapterVisualPlanSceneChoice>,
    pub starter_plan: ChapterVisualPlanV3,
    pub draft: Option<ChapterVisualPlanView>,
    pub confirmed: Option<ChapterVisualPlanView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct ChapterVisualPlanSceneChoice {
    pub id: i64,
    pub project_id: i64,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct ChapterVisualPlanSourceView {
    pub chapter_number: i32,
    pub title: Option<String>,
    pub content: String,
    pub content_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct ConfirmedChapterVisualPlanView {
    pub visual_plan: ChapterVisualPlanView,
    pub invalidated_project_ids: Vec<i64>,
    /// 拍摄剧本已随方案逐镜头变基；只有其中列出的镜头需要更新。没有拍摄剧本时为空。
    pub shooting_script_sync: Option<a4n_domain::shooting_script::ShootingScriptPlanSyncV1>,
}

/// Read only the requested saved-plan projection. Pin record/revision when
/// continuing a paged read; source offsets count Unicode characters.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ReadChapterVisualPlanInput {
    pub project_id: i64,
    pub source_chapter_id: i64,
    #[serde(default)]
    pub record_id: Option<i64>,
    #[serde(default)]
    pub expected_revision: Option<i32>,
    pub view: VisualPlanReadView,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum VisualPlanReadView {
    Edits {
        after_sequence: i64,
    },
    Scenes {
        #[serde(default)]
        offset: u32,
        #[serde(default)]
        #[schemars(range(min = 1, max = VISUAL_PLAN_SCENES_PAGE_MAX))]
        limit: Option<u32>,
    },
    Outline {
        #[serde(default)]
        offset: u32,
        #[serde(default)]
        #[schemars(range(min = 1, max = VISUAL_PLAN_OUTLINE_PAGE_MAX))]
        limit: Option<u32>,
    },
    Point {
        point_id: String,
    },
    Segment {
        segment_id: String,
    },
    Source {
        #[serde(default)]
        offset: u32,
        #[serde(default)]
        #[schemars(range(min = 1, max = VISUAL_PLAN_SOURCE_PAGE_MAX))]
        limit: Option<u32>,
        #[serde(default)]
        expected_hash: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct VisualPlanOutlineItem {
    pub segment_id: String,
    pub title: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub point_count: usize,
    pub scene_binding: Option<SceneBindingV3>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VisualPlanProjection {
    Edits {
        items: Vec<ChapterVisualPlanView>,
        next_sequence: i64,
    },
    Scenes {
        items: Vec<ChapterVisualPlanSceneChoice>,
        total: usize,
        next_offset: Option<u32>,
    },
    Outline {
        items: Vec<VisualPlanOutlineItem>,
        total: usize,
        next_offset: Option<u32>,
    },
    Point {
        point: VisualPointV3,
    },
    Segment {
        segment: VisualSegmentV3,
        points: Vec<VisualPointV3>,
    },
    Source {
        text: String,
        offset: u32,
        total_chars: usize,
        next_offset: Option<u32>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VisualPlanProjectionError {
    #[error("{0}")]
    InvalidRequest(String),
    #[error("{0}")]
    NotFound(String),
}

/// Projects a persisted or in-memory visual plan for editor reads.
///
/// Source-text paging is owned by the chapter source owner; all plan-based
/// projections share this function so Worker and local editor paths cannot
/// drift apart.
pub fn project_visual_plan(
    plan: &ChapterVisualPlanV3,
    view: &VisualPlanReadView,
) -> Result<VisualPlanProjection, VisualPlanProjectionError> {
    plan.validate_draft()
        .map_err(|error| VisualPlanProjectionError::InvalidRequest(error.to_string()))?;
    match view {
        VisualPlanReadView::Outline { offset, limit } => {
            let total = plan.segments.len();
            let (start, end) =
                projection_page_range(*offset, *limit, total, 20, VISUAL_PLAN_OUTLINE_PAGE_MAX)?;
            let items = plan.segments[start..end]
                .iter()
                .map(|segment| {
                    let start_ms = plan
                        .point(&segment.start_point_id)
                        .ok_or_else(|| {
                            VisualPlanProjectionError::InvalidRequest(format!(
                                "镜头段起点不存在: {}",
                                segment.start_point_id
                            ))
                        })?
                        .at_ms;
                    let end_ms = plan
                        .point(&segment.end_point_id)
                        .ok_or_else(|| {
                            VisualPlanProjectionError::InvalidRequest(format!(
                                "镜头段终点不存在: {}",
                                segment.end_point_id
                            ))
                        })?
                        .at_ms;
                    Ok(VisualPlanOutlineItem {
                        segment_id: segment.id.clone(),
                        title: segment.title.clone(),
                        start_ms,
                        end_ms,
                        scene_binding: segment.scene_binding.clone(),
                        point_count: plan
                            .points
                            .iter()
                            .filter(|point| point.at_ms >= start_ms && point.at_ms < end_ms)
                            .count(),
                    })
                })
                .collect::<Result<Vec<_>, VisualPlanProjectionError>>()?;
            Ok(VisualPlanProjection::Outline {
                items,
                total,
                next_offset: projection_next_offset(end, total)?,
            })
        }
        VisualPlanReadView::Point { point_id } => {
            let point = plan.point(point_id).ok_or_else(|| {
                VisualPlanProjectionError::NotFound(format!("图片点不存在: {point_id}"))
            })?;
            Ok(VisualPlanProjection::Point {
                point: point.clone(),
            })
        }
        VisualPlanReadView::Segment { segment_id } => {
            let segment = plan
                .segments
                .iter()
                .find(|segment| segment.id == *segment_id)
                .ok_or_else(|| {
                    VisualPlanProjectionError::NotFound(format!("镜头段不存在: {segment_id}"))
                })?;
            let start = plan
                .point(&segment.start_point_id)
                .ok_or_else(|| {
                    VisualPlanProjectionError::InvalidRequest(format!(
                        "镜头段起点不存在: {}",
                        segment.start_point_id
                    ))
                })?
                .at_ms;
            let end = plan
                .point(&segment.end_point_id)
                .ok_or_else(|| {
                    VisualPlanProjectionError::InvalidRequest(format!(
                        "镜头段终点不存在: {}",
                        segment.end_point_id
                    ))
                })?
                .at_ms;
            let points = plan
                .points
                .iter()
                .filter(|point| point.at_ms >= start && point.at_ms <= end)
                .cloned()
                .collect();
            Ok(VisualPlanProjection::Segment {
                segment: segment.clone(),
                points,
            })
        }
        VisualPlanReadView::Source { .. }
        | VisualPlanReadView::Scenes { .. }
        | VisualPlanReadView::Edits { .. } => Err(VisualPlanProjectionError::InvalidRequest(
            "原文、可绑定场景和持久编辑回执请通过 read_chapter_visual_plan 读取".into(),
        )),
    }
}

fn projection_page_range(
    offset: u32,
    limit: Option<u32>,
    total: usize,
    default: u32,
    max: u32,
) -> Result<(usize, usize), VisualPlanProjectionError> {
    let limit = limit.unwrap_or(default);
    if limit == 0 || limit > max || offset as usize > total {
        return Err(VisualPlanProjectionError::InvalidRequest(format!(
            "分页范围无效：offset={offset}，limit 须为 1..={max}，total={total}"
        )));
    }
    let start = offset as usize;
    Ok((start, start.saturating_add(limit as usize).min(total)))
}

fn projection_next_offset(
    end: usize,
    total: usize,
) -> Result<Option<u32>, VisualPlanProjectionError> {
    (end < total)
        .then(|| u32::try_from(end))
        .transpose()
        .map_err(|_| VisualPlanProjectionError::InvalidRequest("分页长度超出 u32".into()))
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct ChapterVisualPlanReadResult {
    pub chapter_id: i64,
    pub chapter_number: i32,
    pub resource: Option<crate::agent::AgentResourceRef>,
    pub source_hash: String,
    pub projection: VisualPlanProjection,
}

pub use a4n_domain::chapter_visual_plan::VisualPlanEditOperationV3 as VisualPlanEditOperation;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct EditChapterVisualPlanDraftInput {
    #[serde(default)]
    pub operation_id: Option<String>,
    pub project_id: i64,
    pub source_chapter_id: i64,
    pub record_id: i64,
    pub expected_revision: i32,
    #[serde(default)]
    pub expected_source_hash: Option<String>,
    /// Required for editor-bound Agent calls; obtained with inspect_editor_target.
    #[serde(default)]
    pub editor_revision: Option<String>,
    pub operation: VisualPlanEditOperation,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct VisualPlanFieldChange {
    pub collection: String,
    pub object_id: String,
    pub field: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VisualPlanValidationMode {
    Draft,
    Confirmed,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ValidateChapterVisualPlanInput {
    pub project_id: i64,
    pub source_chapter_id: i64,
    pub record_id: i64,
    pub expected_revision: i32,
    pub mode: VisualPlanValidationMode,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct VisualPlanDiagnostic {
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct VisualPlanValidationResult {
    pub mode: VisualPlanValidationMode,
    pub valid: bool,
    /// The existing domain validator returns the first failure, not all errors.
    pub diagnostics: Vec<VisualPlanDiagnostic>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct ChapterVisualPlanEditResult {
    pub visual_plan: ChapterVisualPlanView,
    pub resource: crate::agent::AgentResourceRef,
    pub changed: bool,
    pub changes: Vec<VisualPlanFieldChange>,
    pub validation: VisualPlanValidationResult,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct ChapterVisualPlanValidationResult {
    pub resource: crate::agent::AgentResourceRef,
    pub validation: VisualPlanValidationResult,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct VisualPlanPointGenerationOptions {
    #[schemars(range(min = 1))]
    pub source_chapter_id: i64,
    /// An existing saved visual-plan record, not a new-plan placeholder.
    #[schemars(range(min = 1))]
    pub record_id: i64,
    #[schemars(range(min = 1))]
    pub expected_revision: i32,
    /// ID of an image point already present in the saved plan.
    pub point_id: String,
    pub user_description: String,
    pub config_id: Option<i64>,
    /// Image pixel dimensions {width, height}; omit to use the plan frame. Not a shot count.
    #[serde(default)]
    pub size: Option<ImageSize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PreviewVisualPlanPointInput {
    #[schemars(range(min = 1))]
    pub project_id: i64,
    pub options: VisualPlanPointGenerationOptions,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct VisualPlanPointGenerationPreview {
    pub prompt: String,
    pub reference_image_ids: Vec<i64>,
    pub aspect_ratio: String,
    pub plan_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StartVisualPlanPromptGenerationInput {
    pub meta: crate::generation_tasks::GenerationStartRequestMeta,
    pub project_id: i64,
    pub source_chapter_id: i64,
    pub record_id: i64,
    pub expected_revision: i32,
    pub segment_id: String,
    pub user_description: String,
}

impl StartVisualPlanPromptGenerationInput {
    pub fn input_fingerprint_json(&self) -> serde_json::Value {
        serde_json::json!({"project_id": self.project_id, "source_chapter_id": self.source_chapter_id, "record_id": self.record_id,
                          "expected_revision": self.expected_revision, "segment_id": self.segment_id, "user_description": self.user_description})
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct VisualPlanPromptCandidate {
    pub record_id: i64,
    pub source_chapter_id: i64,
    pub plan_revision: i32,
    pub plan_sha256: String,
    pub segment_id: String,
    pub prompt: String,
    pub user_description: String,
    pub model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ReadVisualPlanPromptCandidateInput {
    pub project_id: i64,
    pub generation_run_id: i64,
}

/// Host-facing read boundary for chapter visual plans.
///
/// Authorization, persistence reads and API projection stay with the visual
/// plan owner; Runtime only routes complete results.
#[async_trait::async_trait]
pub trait ChapterVisualPlanReadApplicationPort: Send + Sync {
    async fn preview_point_generation(
        &self,
        user_id: i64,
        input: PreviewVisualPlanPointInput,
    ) -> Result<VisualPlanPointGenerationPreview, a4n_error::AppError>;

    async fn prompt_candidate(
        &self,
        user_id: i64,
        input: ReadVisualPlanPromptCandidateInput,
    ) -> Result<VisualPlanPromptCandidate, a4n_error::AppError>;
    fn project_editor(
        &self,
        plan: &ChapterVisualPlanV3,
        view: &VisualPlanReadView,
    ) -> Result<VisualPlanProjection, a4n_error::AppError>;
}

/// Host-facing read boundary for persisted visual-plan records.
#[async_trait::async_trait]
pub trait ChapterVisualPlanRecordReadApplicationPort: Send + Sync {
    async fn get(
        &self,
        user_id: i64,
        input: ChapterVisualPlanSourceInput,
    ) -> Result<ChapterVisualPlanSetView, a4n_error::AppError>;

    async fn read(
        &self,
        user_id: i64,
        input: ReadChapterVisualPlanInput,
    ) -> Result<ChapterVisualPlanReadResult, a4n_error::AppError>;

    async fn validate(
        &self,
        user_id: i64,
        input: ValidateChapterVisualPlanInput,
    ) -> Result<ChapterVisualPlanValidationResult, a4n_error::AppError>;
}

/// Host-facing mutation boundary for chapter visual plans.
///
/// Validation, revision checks, persistence and invalidation stay with the
/// visual plan owner; Runtime only routes mutation results.
#[async_trait::async_trait]
pub trait ChapterVisualPlanMutationApplicationPort: Send + Sync {
    async fn start_prompt_generation(
        &self,
        user_id: i64,
        input: &StartVisualPlanPromptGenerationInput,
        initiator_package_id: Option<crate::package::PackageId>,
    ) -> Result<
        crate::generation_tasks::GenerationTaskStart,
        crate::generation_tasks::GenerationTaskStartError,
    >;

    async fn run_prompt_generation(
        &self,
        user_id: i64,
        input: StartVisualPlanPromptGenerationInput,
        handle: crate::generation_tasks::GenerationTaskHandle,
    ) -> Result<(), String>;
    async fn save_draft(
        &self,
        user_id: i64,
        input: SaveChapterVisualPlanDraftInput,
    ) -> Result<ChapterVisualPlanView, a4n_error::AppError>;

    async fn edit_draft(
        &self,
        user_id: i64,
        input: EditChapterVisualPlanDraftInput,
    ) -> Result<ChapterVisualPlanEditResult, a4n_error::AppError>;

    async fn confirm(
        &self,
        user_id: i64,
        input: ChapterVisualPlanRecordInput,
    ) -> Result<ConfirmedChapterVisualPlanView, a4n_error::AppError>;

    async fn discard(
        &self,
        user_id: i64,
        input: ChapterVisualPlanRecordInput,
    ) -> Result<(), a4n_error::AppError>;
}

/// Host-facing persistence boundary for ordinary visual-plan records.
///
/// Collaborative local editing remains on the richer mutation port until its
/// projection and validation contracts are extracted without duplication.
#[async_trait::async_trait]
pub trait ChapterVisualPlanRecordPersistenceApplicationPort: Send + Sync {
    async fn save_draft(
        &self,
        user_id: i64,
        input: SaveChapterVisualPlanDraftInput,
    ) -> Result<ChapterVisualPlanView, a4n_error::AppError>;

    async fn confirm(
        &self,
        user_id: i64,
        input: ChapterVisualPlanRecordInput,
    ) -> Result<ConfirmedChapterVisualPlanView, a4n_error::AppError>;

    async fn discard(
        &self,
        user_id: i64,
        input: ChapterVisualPlanRecordInput,
    ) -> Result<(), a4n_error::AppError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_projection_keeps_read_bounds_and_missing_object_errors() {
        let plan = ChapterVisualPlanV3::starter();
        assert!(matches!(
            project_visual_plan(
                &plan,
                &VisualPlanReadView::Scenes {
                    offset: 0,
                    limit: None,
                },
            ),
            Err(VisualPlanProjectionError::InvalidRequest(_))
        ));
        assert!(
            project_visual_plan(
                &plan,
                &VisualPlanReadView::Outline {
                    offset: 0,
                    limit: Some(101),
                },
            )
            .is_err()
        );
        assert!(matches!(
            project_visual_plan(
                &plan,
                &VisualPlanReadView::Point {
                    point_id: "missing".into(),
                },
            ),
            Err(VisualPlanProjectionError::NotFound(_))
        ));
        let VisualPlanProjection::Segment { points, .. } = project_visual_plan(
            &plan,
            &VisualPlanReadView::Segment {
                segment_id: "shot-1".into(),
            },
        )
        .expect("starter segment projection") else {
            panic!("segment projection expected")
        };
        assert_eq!(points.len(), 2);
        assert!(
            serde_json::from_str::<VisualPlanEditOperation>(
                r#"{"kind":"move_point","point_id":"start","at_ms":1,"unknown":true}"#
            )
            .is_err()
        );
    }
}
