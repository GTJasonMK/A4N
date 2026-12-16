use std::collections::{HashMap, HashSet};

use a4n_domain::rag::RagDataType;
use a4n_embedding_provider_contract::EmbeddingModelIdentity;
use a4n_error::AppError;
use a4n_rag_contract::{RagIngestPort, RagIngestPreparation, RagProjectRevision};
use a4n_rag_core::{
    ChapterRagChunkingMode, PreparedRagRecordSync, RagEmbeddedInput, RagRecord, RagSyncError,
    vector_store::DeleteFilter,
};
use serde_json::Value;

use super::super::OrchestratorContext;

fn add_record(
    records: &mut Vec<RagRecord>,
    ids: &mut HashSet<String>,
    record: RagRecord,
) -> Result<(), AppError> {
    if !ids.insert(record.chunk_id.clone()) {
        return Err(AppError::InvalidState {
            current: format!("RAG 预期记录 chunk_id 重复: {}", record.chunk_id),
            operation: "构造 RAG 预期记录".into(),
        });
    }
    records.push(record);
    Ok(())
}

async fn append_chapter_records(
    context: &OrchestratorContext,
    project_id: i64,
    chapter_mode: ChapterRagChunkingMode,
    records: &mut Vec<RagRecord>,
    ids: &mut HashSet<String>,
) -> Result<(), AppError> {
    let chapters = context.chapters_for_rag_ingest(project_id).await?;
    for chapter in chapters {
        if !chapter.has_available_content() {
            continue;
        }
        for record in context
            .chapter_rag_records(&chapter, chapter_mode)
            .await
            .map_err(|error| AppError::InvalidArgument(format!("构造章节 RAG 记录失败: {error}")))?
        {
            add_record(records, ids, record)?;
        }
    }
    Ok(())
}

async fn append_outline_records(
    context: &OrchestratorContext,
    project_id: i64,
    records: &mut Vec<RagRecord>,
    ids: &mut HashSet<String>,
) -> Result<(), AppError> {
    for outline in context.chapter_outlines_for_rag_ingest(project_id).await? {
        add_record(
            records,
            ids,
            crate::rag::outline_rag_record_from_row(project_id, &outline)
                .map_err(AppError::InvalidArgument)?,
        )?;
    }
    for part in context.part_outlines_for_rag_ingest(project_id).await? {
        add_record(
            records,
            ids,
            crate::rag::part_outline_rag_record(project_id, &part)
                .map_err(AppError::InvalidArgument)?,
        )?;
    }
    Ok(())
}

async fn append_blueprint_records(
    context: &OrchestratorContext,
    project_id: i64,
    records: &mut Vec<RagRecord>,
    ids: &mut HashSet<String>,
) -> Result<(), AppError> {
    for blueprint in context.novel_blueprints_for_rag_ingest(project_id).await? {
        add_record(
            records,
            ids,
            crate::rag::blueprint_rag_record(project_id, &blueprint)
                .map_err(AppError::InvalidArgument)?,
        )?;
        add_record(
            records,
            ids,
            crate::rag::blueprint_metadata_rag_record(project_id, &blueprint)
                .map_err(AppError::InvalidArgument)?,
        )?;
        for record in crate::rag::blueprint_world_setting_rag_records(project_id, &blueprint)
            .map_err(AppError::InvalidArgument)?
        {
            add_record(records, ids, record)?;
        }
    }
    Ok(())
}

async fn append_blueprint_character_records(
    context: &OrchestratorContext,
    project_id: i64,
    records: &mut Vec<RagRecord>,
    ids: &mut HashSet<String>,
) -> Result<(), AppError> {
    for character in context
        .blueprint_characters_for_rag_ingest(project_id)
        .await?
    {
        for record in crate::rag::blueprint_character_rag_records(project_id, &character)
            .map_err(AppError::InvalidArgument)?
        {
            add_record(records, ids, record)?;
        }
    }
    Ok(())
}

async fn append_protagonist_records(
    context: &OrchestratorContext,
    project_id: i64,
    records: &mut Vec<RagRecord>,
    ids: &mut HashSet<String>,
) -> Result<(), AppError> {
    for profile in context
        .protagonist_profiles_for_rag_ingest(project_id)
        .await?
    {
        for record in crate::rag::protagonist_rag_records(project_id, &profile)
            .map_err(AppError::InvalidArgument)?
        {
            add_record(records, ids, record)?;
        }
    }
    Ok(())
}

async fn append_character_records(
    context: &OrchestratorContext,
    project_id: i64,
    records: &mut Vec<RagRecord>,
    ids: &mut HashSet<String>,
) -> Result<(), AppError> {
    append_blueprint_character_records(context, project_id, records, ids).await?;
    let profiles = context
        .protagonist_profiles_for_rag_ingest(project_id)
        .await?;
    let profile_names = profiles
        .iter()
        .map(|profile| (profile.id, profile.name.as_str()))
        .collect::<HashMap<_, _>>();
    for profile in &profiles {
        for record in crate::rag::protagonist_rag_records(project_id, profile)
            .map_err(AppError::InvalidArgument)?
        {
            add_record(records, ids, record)?;
        }
    }
    let profile_ids = profiles
        .iter()
        .map(|profile| profile.id)
        .collect::<Vec<_>>();
    if !profile_ids.is_empty() {
        for state in context
            .character_states_for_rag_ingest(&profile_ids)
            .await?
        {
            let name = profile_names
                .get(&state.profile_id)
                .copied()
                .ok_or_else(|| AppError::InvalidState {
                    current: format!("角色状态 {} 缺少 profile {}", state.id, state.profile_id),
                    operation: "构造角色状态 RAG 记录".into(),
                })?;
            add_record(
                records,
                ids,
                crate::rag::character_state_rag_record_from_row(project_id, &state, name)
                    .map_err(AppError::InvalidArgument)?,
            )?;
        }
        for event in context
            .attribute_events_for_rag_ingest(&profile_ids)
            .await?
        {
            let name = profile_names
                .get(&event.profile_id)
                .copied()
                .ok_or_else(|| AppError::InvalidState {
                    current: format!(
                        "角色属性事件 {} 缺少 profile {}",
                        event.id, event.profile_id
                    ),
                    operation: "构造角色属性 RAG 记录".into(),
                })?;
            add_record(
                records,
                ids,
                crate::rag::character_attribute_event_rag_record_from_row(project_id, &event, name)
                    .map_err(AppError::InvalidArgument)?,
            )?;
        }
    }
    for item in context
        .foreshadowing_items_for_rag_ingest(project_id)
        .await?
    {
        add_record(
            records,
            ids,
            crate::rag::foreshadowing_rag_record_from_row(project_id, &item)
                .map_err(AppError::InvalidArgument)?,
        )?;
    }
    for relationship in context
        .blueprint_relationships_for_rag_ingest(project_id)
        .await?
    {
        add_record(
            records,
            ids,
            crate::rag::relationship_rag_record(project_id, &relationship)
                .map_err(AppError::InvalidArgument)?,
        )?;
    }
    Ok(())
}

async fn append_scene_records(
    context: &OrchestratorContext,
    project_id: i64,
    records: &mut Vec<RagRecord>,
    ids: &mut HashSet<String>,
) -> Result<(), AppError> {
    let profiles = context.scene_profiles_for_rag_ingest(project_id).await?;
    let scene_names = profiles
        .iter()
        .map(|profile| (profile.id, profile.name.as_str()))
        .collect::<HashMap<_, _>>();
    for profile in &profiles {
        add_record(
            records,
            ids,
            crate::rag::scene_profile_rag_record(project_id, profile)
                .map_err(AppError::InvalidArgument)?,
        )?;
    }
    for occurrence in context.scene_occurrences_for_rag_ingest(project_id).await? {
        let name = scene_names
            .get(&occurrence.scene_profile_id)
            .copied()
            .ok_or_else(|| AppError::InvalidState {
                current: format!(
                    "场景出场 {} 缺少 scene profile {}",
                    occurrence.id, occurrence.scene_profile_id
                ),
                operation: "构造场景出场 RAG 记录".into(),
            })?;
        add_record(
            records,
            ids,
            crate::rag::scene_occurrence_rag_record(project_id, &occurrence, name)
                .map_err(AppError::InvalidArgument)?,
        )?;
    }
    for transition in context.scene_transitions_for_rag_ingest(project_id).await? {
        let to_name = scene_names
            .get(&transition.to_scene_profile_id)
            .copied()
            .ok_or_else(|| AppError::InvalidState {
                current: format!(
                    "场景位移 {} 缺少目标 scene profile {}",
                    transition.id, transition.to_scene_profile_id
                ),
                operation: "构造场景位移 RAG 记录".into(),
            })?;
        let from_name = transition
            .from_scene_profile_id
            .map(|id| {
                scene_names
                    .get(&id)
                    .copied()
                    .ok_or_else(|| AppError::InvalidState {
                        current: format!(
                            "场景位移 {} 缺少来源 scene profile {}",
                            transition.id, id
                        ),
                        operation: "构造场景位移 RAG 记录".into(),
                    })
            })
            .transpose()?;
        add_record(
            records,
            ids,
            crate::rag::scene_transition_rag_record(project_id, &transition, from_name, to_name)
                .map_err(AppError::InvalidArgument)?,
        )?;
    }
    Ok(())
}

pub(crate) fn map_sync_error(error: RagSyncError) -> AppError {
    match error {
        RagSyncError::InvalidRecord { message }
        | RagSyncError::EmbeddingIdentityMismatch { message } => AppError::InvalidArgument(message),
        RagSyncError::ReadStoredMetadata { message }
        | RagSyncError::ReadEmbeddingIdentity { message }
        | RagSyncError::Store { message }
        | RagSyncError::Delete { message }
        | RagSyncError::DeleteStale { message } => AppError::VectorStoreError(message),
        RagSyncError::DeletedCountOverflow { deleted } => AppError::InvalidState {
            current: format!("清理过期 RAG 记录数量超出 u32: {deleted}"),
            operation: "清理过期 RAG 记录".into(),
        },
    }
}

#[async_trait::async_trait]
impl RagIngestPort for OrchestratorContext {
    async fn project_revision(&self, project_id: i64) -> Result<RagProjectRevision, AppError> {
        self.rag_project_revision(project_id).await
    }

    async fn project_index_requires_rebuild(&self, project_id: i64) -> Result<bool, AppError> {
        self.project_rag_index_requires_rebuild(project_id).await
    }

    async fn begin_project_index_sync(
        &self,
        project_id: i64,
    ) -> Result<Box<dyn a4n_rag_contract::ProjectRagIndexSync>, AppError> {
        self.begin_project_rag_index_sync(project_id).await
    }

    async fn delete_character_timeline_rag_records(
        &self,
        project_id: i64,
        state_index_ids: Vec<i64>,
        attribute_event_ids: Vec<i64>,
    ) -> Result<(usize, usize), AppError> {
        let deleted_state_rag = self
            .delete_character_state_rag_by_ids(project_id, &state_index_ids)
            .await
            .map_err(map_sync_error)?;
        let deleted_attribute_event_rag = self
            .delete_character_attribute_event_rag_by_ids(project_id, &attribute_event_ids)
            .await
            .map_err(map_sync_error)?;
        Ok((deleted_state_rag, deleted_attribute_event_rag))
    }

    async fn sync_character_attribute_event(
        &self,
        project_id: i64,
        event_id: i64,
    ) -> Result<(), AppError> {
        let revision = self.rag_project_revision(project_id).await?;
        let event = self
            .attribute_events_by_ids(&[event_id])
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| AppError::NotFound(format!("属性事件不存在: {event_id}")))?;
        let profile = self
            .profile_record_by_id(event.profile_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("角色档案不存在: {}", event.profile_id)))?;
        if profile.project_id != project_id {
            return Err(AppError::NotFound(format!(
                "项目 {project_id} 不存在属性事件 {event_id}"
            )));
        }
        self.sync_character_attribute_event_rag(revision, &event, &profile.name)
            .await
            .map_err(AppError::VectorStoreError)
    }

    async fn sync_foreshadowing_record(
        &self,
        project_id: i64,
        foreshadowing_id: i64,
    ) -> Result<(), AppError> {
        let revision = self.rag_project_revision(project_id).await?;
        let record = self
            .foreshadowing_items_by_ids(project_id, &[foreshadowing_id])
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| {
                AppError::NotFound(format!("项目 {project_id} 不存在伏笔 {foreshadowing_id}"))
            })?;
        self.sync_foreshadowing_rag(revision, &record)
            .await
            .map_err(AppError::VectorStoreError)
    }

    async fn delete_foreshadowing_rag_record(
        &self,
        project_id: i64,
        foreshadowing_id: i64,
    ) -> Result<(), AppError> {
        self.delete_foreshadowing_rag_by_ids(project_id, &[foreshadowing_id])
            .await
            .map(|_| ())
            .map_err(map_sync_error)
    }

    async fn sync_chapter_records(
        &self,
        project_id: i64,
        chapter_id: i64,
        chapter_mode: ChapterRagChunkingMode,
    ) -> Result<u32, AppError> {
        let revision = self.rag_project_revision(project_id).await?;
        let chapter = self
            .chapter_for_rag_ingest(project_id, chapter_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("章节不存在: chapter_id={chapter_id}")))?;
        if chapter.project_id != project_id {
            return Err(AppError::NotFound(format!(
                "项目 {project_id} 不存在章节 {chapter_id}"
            )));
        }
        self.sync_chapter_rag_records(revision, &chapter, chapter_mode)
            .await
            .map_err(AppError::VectorStoreError)
            .and_then(|count| {
                u32::try_from(count).map_err(|_| AppError::InvalidState {
                    current: format!("章节 RAG 记录数量超出 u32: {count}"),
                    operation: "同步章节 RAG 记录".to_string(),
                })
            })
    }

    async fn expected_records(
        &self,
        project_id: i64,
        set: a4n_rag_contract::RagRecordSet,
        chapter_mode: ChapterRagChunkingMode,
    ) -> Result<Vec<RagRecord>, AppError> {
        let mut records = Vec::new();
        let mut ids = HashSet::new();
        match set {
            a4n_rag_contract::RagRecordSet::All => {
                append_chapter_records(self, project_id, chapter_mode, &mut records, &mut ids)
                    .await?;
                append_outline_records(self, project_id, &mut records, &mut ids).await?;
                append_blueprint_records(self, project_id, &mut records, &mut ids).await?;
                append_character_records(self, project_id, &mut records, &mut ids).await?;
                append_scene_records(self, project_id, &mut records, &mut ids).await?;
            }
            a4n_rag_contract::RagRecordSet::Outline => {
                append_outline_records(self, project_id, &mut records, &mut ids).await?;
            }
            a4n_rag_contract::RagRecordSet::BlueprintMaterial => {
                append_blueprint_records(self, project_id, &mut records, &mut ids).await?;
                append_blueprint_character_records(self, project_id, &mut records, &mut ids)
                    .await?;
                append_protagonist_records(self, project_id, &mut records, &mut ids).await?;
                for relationship in self
                    .blueprint_relationships_for_rag_ingest(project_id)
                    .await?
                {
                    add_record(
                        &mut records,
                        &mut ids,
                        crate::rag::relationship_rag_record(project_id, &relationship)
                            .map_err(AppError::InvalidArgument)?,
                    )?;
                }
            }
            a4n_rag_contract::RagRecordSet::Protagonist => {
                append_protagonist_records(self, project_id, &mut records, &mut ids).await?;
            }
            a4n_rag_contract::RagRecordSet::CharacterContinuity => {
                append_character_records(self, project_id, &mut records, &mut ids).await?;
            }
            a4n_rag_contract::RagRecordSet::Scene => {
                append_scene_records(self, project_id, &mut records, &mut ids).await?;
            }
        }
        Ok(records)
    }

    async fn prepare_rag_sync(
        &self,
        revision: RagProjectRevision,
        data_types: Option<Vec<RagDataType>>,
    ) -> Result<RagIngestPreparation, AppError> {
        let sync = match data_types {
            Some(data_types) => {
                crate::rag::RagSyncContext::for_data_types(self, revision, &data_types).await
            }
            None => crate::rag::RagSyncContext::for_project(self, revision).await,
        }
        .map_err(map_sync_error)?;
        let (embedding_identity, stored_metadata, stale_ids) = sync.into_port_snapshot();
        Ok(RagIngestPreparation {
            embedding_identity,
            stored_metadata,
            stale_ids,
        })
    }

    async fn project_rag_metadata(
        &self,
        project_id: i64,
    ) -> Result<HashMap<String, Value>, AppError> {
        OrchestratorContext::project_rag_metadata(self, project_id)
            .await
            .map_err(map_sync_error)
    }

    async fn commit_embedded_rag_records(
        &self,
        revision: RagProjectRevision,
        rebuild: bool,
        inputs: Vec<RagEmbeddedInput>,
        embedding_identity: EmbeddingModelIdentity,
        stale_ids: Vec<String>,
    ) -> Result<u32, AppError> {
        self.with_rag_project_write(revision, async {
            if rebuild {
                self.rag_drop_project_collection(revision.project_id)
                    .await?;
            }
            crate::rag::store_embedded_rag_records_in_store(
                self.rag_store.as_ref(),
                revision.project_id,
                inputs,
                embedding_identity,
            )
            .await?;
            if stale_ids.is_empty() {
                return Ok(0);
            }
            let deleted = self
                .rag_delete_project_records(
                    revision.project_id,
                    DeleteFilter {
                        ids: stale_ids,
                        id_prefixes: Vec::new(),
                    },
                )
                .await?;
            count_deleted_rag_records(deleted)
        })
        .await
    }

    async fn clear_deleted_project_rag(&self, project_id: i64) -> Result<(), AppError> {
        OrchestratorContext::clear_project_rag(self, project_id)
            .await
            .map_err(map_sync_error)
    }

    async fn clear_project_rag_for_rebuild(
        &self,
        revision: RagProjectRevision,
    ) -> Result<(), AppError> {
        self.with_rag_project_write(
            revision,
            self.rag_drop_project_collection(revision.project_id),
        )
        .await
    }

    async fn store_prepared_rag_records(
        &self,
        revision: RagProjectRevision,
        records: Vec<PreparedRagRecordSync>,
    ) -> Result<(), AppError> {
        OrchestratorContext::store_prepared_rag_records(self, revision, records)
            .await
            .map_err(map_sync_error)
    }

    async fn cleanup_stale_rag_records(
        &self,
        revision: RagProjectRevision,
        stale_ids: Vec<String>,
    ) -> Result<u32, AppError> {
        if stale_ids.is_empty() {
            return Ok(0);
        }
        let deleted = self
            .rag_delete_project_records_at_revision(
                revision,
                DeleteFilter {
                    ids: stale_ids,
                    id_prefixes: Vec::new(),
                },
            )
            .await?;
        count_deleted_rag_records(deleted)
    }

    fn embedding_batch_size(&self) -> usize {
        OrchestratorContext::embedding_batch_size(self)
    }
}

fn count_deleted_rag_records(deleted: usize) -> Result<u32, AppError> {
    u32::try_from(deleted).map_err(|_| AppError::InvalidState {
        current: format!("清理过期 RAG 记录数量超出 u32: {deleted}"),
        operation: "清理过期 RAG 记录".into(),
    })
}
