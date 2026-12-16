mod attribute_lifecycle;
mod conflict;

mod discovery;

mod implicit_classification;
mod implicit_review;

mod json_field_rules;
mod profile_sync;

mod sync_projection;
mod sync_rules;
use a4n_error::AppError;
use a4n_prompt::rendering::PromptRenderer;

pub(crate) fn prompt_output_schema(name: &str) -> Result<Option<serde_json::Value>, AppError> {
    match name {
        "character_discovery" => discovery::character_discovery_output_schema().map(Some),
        "implicit_classification" => {
            implicit_classification::classification_schema(&serde_json::json!({})).map(Some)
        }
        "implicit_update" => Ok(Some(implicit_review::implicit_review_schema())),
        "character_conflict_check" => Ok(Some(a4n_domain::json_contract::typed_output_schema::<
            Vec<a4n_api_contract::character::CharacterConflictSummary>,
        >())),
        _ => profile_sync::stages::prompt_output_schema(name),
    }
}

pub(crate) use a4n_character_host_contract::{
    CHARACTER_PROFILE_SYNC_STEPS, CharacterDiscoveryApplicationPort, CharacterDiscoveryProgress,
    CharacterDiscoveryRequestPreview, CharacterImplicitReviewApplyApplicationPort,
    CharacterImplicitReviewCheckApplicationPort, CharacterImplicitReviewPreviewApplicationPort,
    CharacterProfileSyncApplicationPort, CharacterProfileSyncPreviewStep,
    CharacterProfileSyncProgress, CharacterProfileSyncStageTracePort,
};

pub(crate) use a4n_db::character::{
    AppliedCharacterImplicitDecisionAction, AppliedCharacterImplicitDecisionRecord,
    AppliedCharacterSyncPersistenceRecord, CharacterConflictContextRows,
    CharacterPortraitRecordError, CharacterProfileDeleteError,
    CharacterSyncAttributeEventRecordInput, CharacterSyncPersistenceInput,
    CharacterSyncWriteStepRecordInput, PortraitNamedPromptProfileRows, PortraitPromptProfileRows,
};
pub(crate) use a4n_domain::character::category_storage_key;
pub(crate) use attribute_lifecycle::CharacterAttributeLifecycleError;
pub(crate) fn character_db_error(error: a4n_db::character::CharacterDbError) -> AppError {
    match error {
        a4n_db::character::CharacterDbError::InvalidArgument(message) => {
            AppError::InvalidArgument(message)
        }
        a4n_db::character::CharacterDbError::NotFound(message) => AppError::NotFound(message),
        a4n_db::character::CharacterDbError::InvalidState { current, operation } => {
            AppError::InvalidState { current, operation }
        }
        a4n_db::character::CharacterDbError::Internal(message) => {
            AppError::Internal(anyhow::anyhow!(message))
        }
        a4n_db::character::CharacterDbError::Database(error) => AppError::database(error),
        a4n_db::character::CharacterDbError::Generation(error) => {
            crate::generation::generation_error(error)
        }
        a4n_db::character::CharacterDbError::Serialization(error) => AppError::Serialization(error),
    }
}

pub(crate) fn character_portrait_record_error(error: CharacterPortraitRecordError) -> AppError {
    match error {
        CharacterPortraitRecordError::NotFound(message) => AppError::NotFound(message),
        CharacterPortraitRecordError::InvalidArgument(message) => {
            AppError::InvalidArgument(message)
        }
        CharacterPortraitRecordError::Database(error) => AppError::database(error),
    }
}

pub(crate) fn character_profile_delete_error(error: CharacterProfileDeleteError) -> AppError {
    match error {
        CharacterProfileDeleteError::Referenced(profile_id) => AppError::InvalidState {
            current: format!("角色档案 {profile_id} 仍被来源快照或游戏剧本引用"),
            operation: "删除角色档案".to_string(),
        },
        CharacterProfileDeleteError::NotFound(message) => AppError::NotFound(message),
        CharacterProfileDeleteError::InvalidState { current, operation } => {
            AppError::InvalidState { current, operation }
        }
        CharacterProfileDeleteError::Database(error) => AppError::database(error),
        CharacterProfileDeleteError::Generation(error) => {
            crate::generation::generation_error(error)
        }
        CharacterProfileDeleteError::ImageCleanup(error) => crate::video::video_db_error(error),
    }
}

pub(crate) use attribute_lifecycle::implicit_review_attribute_event;

#[async_trait::async_trait]
impl CharacterDiscoveryApplicationPort for crate::OrchestratorContext {
    async fn preview_discovery(
        &self,
        user_id: i64,
        input: a4n_api_contract::character::DiscoverCharacterProfilesInput,
        prompt_renderer: &dyn PromptRenderer,
    ) -> Result<CharacterDiscoveryRequestPreview, AppError> {
        self.verify_project_permission(
            input.project_id,
            user_id,
            a4n_domain::collaboration::ProjectAccessRole::Editor,
        )
        .await?;
        self.prepare_character_discovery_request_preview_validated(input, prompt_renderer)
            .await
    }

    async fn discover(
        &self,
        user_id: i64,
        input: a4n_api_contract::character::DiscoverCharacterProfilesInput,
        prompt_renderer: &dyn PromptRenderer,
        progress: Option<CharacterDiscoveryProgress<'_>>,
    ) -> Result<a4n_api_contract::character::DiscoverCharacterProfilesResult, AppError> {
        self.verify_project_permission(
            input.project_id,
            user_id,
            a4n_domain::collaboration::ProjectAccessRole::Editor,
        )
        .await?;
        self.discover_character_profiles_validated(input, prompt_renderer, progress)
            .await
    }
}

#[async_trait::async_trait]
impl CharacterProfileSyncApplicationPort for crate::OrchestratorContext {
    async fn preview_profile_sync(
        &self,
        user_id: i64,
        input: a4n_api_contract::character::SyncCharacterProfileInput,
        prompt_renderer: &dyn PromptRenderer,
    ) -> Result<Option<CharacterProfileSyncPreviewStep>, AppError> {
        self.verify_project_permission(
            input.project_id,
            user_id,
            a4n_domain::collaboration::ProjectAccessRole::Editor,
        )
        .await?;
        self.prepare_character_profile_sync_preview_validated(
            CharacterProfileSyncApplicationInput::preview_by_name(
                input.project_id,
                input.name,
                input.chapter_number,
            ),
            prompt_renderer,
        )
        .await
    }

    async fn sync_profile(
        &self,
        user_id: i64,
        input: a4n_api_contract::character::SyncCharacterProfileInput,
        prompt_renderer: &dyn PromptRenderer,
        progress: Option<CharacterProfileSyncProgress<'_>>,
        trace_port: Option<&dyn CharacterProfileSyncStageTracePort>,
    ) -> Result<a4n_api_contract::character::SyncCharacterProfileResult, AppError> {
        self.verify_project_permission(
            input.project_id,
            user_id,
            a4n_domain::collaboration::ProjectAccessRole::Editor,
        )
        .await?;
        self.run_character_profile_sync_validated(
            CharacterProfileSyncApplicationInput::incremental_by_name(
                input.project_id,
                input.name,
                input.chapter_number,
            ),
            prompt_renderer,
            progress,
            trace_port,
        )
        .await
    }

    async fn preview_all_profiles_sync(
        &self,
        user_id: i64,
        input: a4n_api_contract::character::SyncAllCharacterProfilesInput,
        prompt_renderer: &dyn PromptRenderer,
    ) -> Result<Vec<CharacterProfileSyncPreviewStep>, AppError> {
        self.verify_project_permission(
            input.project_id,
            user_id,
            a4n_domain::collaboration::ProjectAccessRole::Editor,
        )
        .await?;
        self.prepare_all_character_profile_sync_preview_validated(
            input.project_id,
            input.chapter_number,
            prompt_renderer,
        )
        .await
    }

    async fn sync_all_profiles(
        &self,
        user_id: i64,
        input: a4n_api_contract::character::SyncAllCharacterProfilesInput,
        prompt_renderer: &dyn PromptRenderer,
        progress: CharacterProfileSyncProgress<'_>,
        trace_port: Option<&dyn CharacterProfileSyncStageTracePort>,
    ) -> Result<a4n_api_contract::character::SyncAllCharacterProfilesResult, AppError> {
        self.verify_project_permission(
            input.project_id,
            user_id,
            a4n_domain::collaboration::ProjectAccessRole::Editor,
        )
        .await?;
        self.run_all_character_profile_sync_validated(
            input.project_id,
            input.chapter_number,
            prompt_renderer,
            progress,
            trace_port,
        )
        .await
    }
}
pub(crate) use discovery::{CHARACTER_DISCOVERY_CALL_KEY, CHARACTER_DISCOVERY_KIND};
pub(crate) use discovery::{
    character_identity_key, character_llm_chapter_context, profile_character_keys,
};
pub(crate) use implicit_classification::CharacterImplicitClassificationInput;
pub(crate) use implicit_review::CharacterSyncImplicitReviewInput;
pub(crate) use implicit_review::IMPLICIT_UPDATE_WORKFLOW_KIND;
pub(crate) use profile_sync::stages::{
    CharacterProfileSyncChapterStateDraft, CharacterProfileSyncGenerationTrace,
    CharacterProfileSyncStageInput,
};
pub(crate) use profile_sync::{
    CharacterProfileSyncAnchorMode, CharacterProfileSyncApplicationInput,
    CharacterProfileSyncSubject,
};
pub(crate) use sync_projection::{
    CharacterSyncAttributeEventDraft, pending_character_sync_attribute_events,
    project_character_attribute_changes,
};
pub(crate) use sync_rules::{
    CharacterSyncRangeMode, character_profile_skipped_result, profile_first_seen_chapter,
    validate_character_sync_target_chapter, validate_contiguous_character_sync_range,
};
pub(crate) use sync_rules::{
    character_profile_sync_business_key, character_profile_sync_mode_label,
    character_profile_sync_stage_call_key, character_profile_sync_workflow_fingerprint,
    character_sync_range_with_first_seen,
};

pub(crate) use json_field_rules::{
    category_attributes, optional_string, optional_string_or_null, required_array,
    required_attribute_change_operation, required_category, required_i32, required_i32_at,
    required_string, required_string_array, required_usize, required_value,
};
