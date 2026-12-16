use a4n_api_contract::{
    image_generation::MangaReferenceImageOptions, manga::MANGA_REFERENCE_IMAGE_TYPE,
};
use a4n_db::{DbExecutor, manga, workflow};
use a4n_domain::{
    collaboration::ProjectAccessRole,
    manga::{
        MangaBoundReferenceAsset, MangaPagePromptRecord, MangaPageReferenceDiscoveryV1,
        MangaPageReferenceImageV1, MangaPageReferenceNeedV1, MangaPageReferenceTargetKind,
        MangaPipelineArtifactStage, MangaReferenceAssetKind, MangaReferenceBindingSummary,
        manga_pipeline_business_key,
    },
    source_text_hash,
    workflow::WORKFLOW_STATUS_RUNNING,
};
use a4n_error::AppError;
use a4n_manga_record_worker_contract::{
    MANGA_REFERENCE_PREPARE_OPERATION, MANGA_REFERENCE_PUBLISH_OPERATION, MangaReferenceImageInput,
    MangaReferenceImagePlan, PublishMangaReferenceImageInput, SaveMangaPipelineArtifactInput,
    WorkerEnvelope,
};
use a4n_worker_db_adapter::{
    map_app_error, map_database_error, map_workflow_read_error_as_invalid_request,
};
use serde_json::json;

use crate::{
    WorkerState,
    access::{verify_manga_access, writable_manga_source},
    artifact_writes::save_artifact,
    protocol::{WorkerFailure, manga_error, validate_request},
    records::required_prompt,
};

struct MangaReferenceMaterial {
    discovery: MangaPageReferenceDiscoveryV1,
    requirement: MangaPageReferenceNeedV1,
    character_references: Vec<MangaReferenceBindingSummary>,
}

impl WorkerState {
    pub(super) async fn prepare_reference_image(
        &self,
        request: WorkerEnvelope<MangaReferenceImageInput>,
    ) -> Result<MangaReferenceImagePlan, WorkerFailure> {
        validate_request(&request, MANGA_REFERENCE_PREPARE_OPERATION)?;
        let user_id = request.principal.require_user_id()?;
        let project_id = request.require_project_scope(request.payload.project_id)?;
        let options = request.payload.options;
        let db = self.database.executor();
        verify_manga_access(db, project_id, user_id, ProjectAccessRole::Editor).await?;
        let page = required_prompt(db, options.prompt_id, None).await?;
        if page.project_id != project_id {
            return Err(WorkerFailure::invalid_request("漫画页面不属于当前项目"));
        }
        if page.updated_at.to_string() != options.expected_updated_at {
            return Err(WorkerFailure::invalid_request(
                "漫画页面已被其他操作修改，请刷新后重试",
            ));
        }
        if workflow::latest_workflow_run_by_business_key(
            db,
            &manga_pipeline_business_key(project_id, page.chapter_id),
        )
        .await
        .map_err(map_workflow_read_error_as_invalid_request)?
        .is_some_and(|run| run.status == WORKFLOW_STATUS_RUNNING)
        {
            return Err(WorkerFailure::conflict(
                "manga_pipeline_running: 生成漫画参考图：漫画流水线正在运行",
            ));
        }
        let source =
            writable_manga_source(db, project_id, page.chapter_id, "生成漫画参考图").await?;
        let material = reference_material(db, &page, &source.content, &options).await?;
        let need = material.requirement;
        let prompt = format!(
            "漫画视觉参考图。只生成一张用于后续漫画绘制的参考图片，不绘制分格、对白气泡、文字或水印。\n目标：{:?} · {}\n视觉要求：{}\n连续性用途：{}\n严格保留要求中的人物身份、道具外观、空间关系与状态，不新增剧情。",
            need.target_kind, need.target_name, need.description, need.usage,
        );
        Ok(MangaReferenceImagePlan {
            chapter_id: page.chapter_id,
            prompt,
            metadata: json!({
                "source": "manga_reference_generation",
                "prompt_id": options.prompt_id,
                "page_number": page.page_number,
                "expected_page_updated_at": options.expected_updated_at,
                "requirement": need,
            }),
            character_references: material.character_references,
        })
    }

    pub(super) async fn publish_reference_image(
        &self,
        request: WorkerEnvelope<PublishMangaReferenceImageInput>,
    ) -> Result<(), WorkerFailure> {
        validate_request(&request, MANGA_REFERENCE_PUBLISH_OPERATION)?;
        let user_id = request.principal.require_user_id()?;
        let project_id = request.require_project_scope(request.payload.request.project_id)?;
        let PublishMangaReferenceImageInput { request, image_id } = request.payload;
        let options = request.options;
        WorkerFailure::require_positive_id(image_id, "image_id")?;
        let (tx, page, source) = self
            .begin_page_artifact_edit(
                user_id,
                Some(project_id),
                options.prompt_id,
                &options.expected_updated_at,
                "绑定生成的漫画参考图",
            )
            .await?;
        let material = reference_material(&tx, &page, &source.content, &options).await?;
        let image = a4n_db::video::generated_image_by_id(&tx, image_id)
            .await
            .map_err(map_database_error)?
            .filter(|image| {
                image.project_id == project_id
                    && image.chapter_id == Some(page.chapter_id)
                    && image.image_type == MANGA_REFERENCE_IMAGE_TYPE
            })
            .ok_or_else(|| WorkerFailure::not_found("当前章节没有该生成参考图"))?;
        let mut discovery = material.discovery;
        let need = material.requirement;
        discovery.references.push(MangaPageReferenceImageV1 {
            target_kind: need.target_kind,
            target_name: need.target_name,
            description: need.description,
            usage: need.usage,
            asset: MangaBoundReferenceAsset {
                asset_kind: MangaReferenceAssetKind::GeneratedImage,
                asset_id: image.id,
                image_path: image.file_path,
            },
        });
        save_artifact(
            &tx,
            SaveMangaPipelineArtifactInput {
                project_id,
                chapter_id: page.chapter_id,
                stage: MangaPipelineArtifactStage::ReferenceDiscovery,
                page_number: Some(page.page_number as u32),
                payload: serde_json::to_value(discovery)
                    .map_err(crate::protocol::serialization_error)?,
                expected_prompt_updated_at: Some(options.expected_updated_at),
            },
            &source,
        )
        .await
        .map_err(map_app_error)?;
        tx.commit().await.map_err(map_database_error)
    }
}

async fn reference_material(
    db: &impl DbExecutor,
    page: &MangaPagePromptRecord,
    source: &str,
    options: &MangaReferenceImageOptions,
) -> Result<MangaReferenceMaterial, WorkerFailure> {
    let layout =
        a4n_manga_core::manga_page_pipeline_layout(page.id, page.page_number, page.layout.as_ref())
            .map_err(WorkerFailure::invalid_request)?;
    if layout.source.content_sha256 != source_text_hash(source) {
        return Err(WorkerFailure::invalid_request(
            "漫画页面原文已变化，请先更新上游产物",
        ));
    }
    manga::validate_page_artifact_chain_to_storyboard(
        db,
        page.project_id,
        page.chapter_id,
        page.page_number as u32,
    )
    .await
    .map_err(map_app_error)?;
    let artifact = manga::manga_pipeline_artifact(
        db,
        page.project_id,
        page.chapter_id,
        MangaPipelineArtifactStage::ReferenceDiscovery,
        Some(page.page_number as u32),
    )
    .await
    .map_err(manga_error)?
    .ok_or_else(|| WorkerFailure::invalid_request("请先完成参考图发现"))?;
    if artifact.stale {
        return Err(WorkerFailure::invalid_request(
            "参考图发现已过期，请先更新上游产物",
        ));
    }
    let discovery = layout
        .pipeline
        .reference_discovery
        .ok_or_else(|| WorkerFailure::invalid_request("请先完成参考图发现"))?;
    if artifact.payload
        != serde_json::to_value(&discovery).map_err(crate::protocol::serialization_error)?
    {
        return Err(WorkerFailure::invalid_request(
            "参考图发现与页面版本不一致，请刷新后重试",
        ));
    }
    let requirement = reference_requirement(&discovery, options)
        .map_err(map_app_error)?
        .clone();
    let character_references = layout
        .reference_bindings
        .into_iter()
        .filter(|binding| {
            options.target_kind == MangaPageReferenceTargetKind::Character
                && binding.character_name == options.target_name
        })
        .collect();
    Ok(MangaReferenceMaterial {
        discovery,
        requirement,
        character_references,
    })
}

fn reference_requirement<'a>(
    discovery: &'a MangaPageReferenceDiscoveryV1,
    options: &MangaReferenceImageOptions,
) -> Result<&'a MangaPageReferenceNeedV1, AppError> {
    discovery
        .validate_for_write()
        .map_err(AppError::InvalidArgument)?;
    let requirement = discovery
        .requirements
        .iter()
        .find(|need| {
            need.target_kind == options.target_kind && need.target_name == options.target_name
        })
        .ok_or_else(|| AppError::InvalidArgument("未找到该参考图需求，请刷新后重试".into()))?;
    discovery
        .ensure_reference_capacity(options.target_kind, &options.target_name)
        .map_err(AppError::InvalidArgument)?;
    Ok(requirement)
}

#[cfg(test)]
mod manga_reference_tests {
    use super::*;
    use a4n_domain::manga::MANGA_PAGE_REFERENCE_DISCOVERY_V1;

    #[test]
    fn discovered_generation_requires_a_real_requirement_and_available_capacity() {
        let options = MangaReferenceImageOptions {
            prompt_id: 1,
            target_kind: MangaPageReferenceTargetKind::Object,
            target_name: "断裂树根".into(),
            expected_updated_at: "2026-11-10 00:00:00".into(),
            width: 1024,
            height: 1024,
        };
        let need = MangaPageReferenceNeedV1 {
            target_kind: options.target_kind,
            target_name: options.target_name.clone(),
            description: "近景树根遮挡身体".into(),
            usage: "保持人物藏在树根后的空间关系".into(),
        };
        let mut discovery = MangaPageReferenceDiscoveryV1 {
            schema_version: MANGA_PAGE_REFERENCE_DISCOVERY_V1.into(),
            requirements: vec![need.clone()],
            references: vec![],
        };
        assert_eq!(reference_requirement(&discovery, &options).unwrap(), &need);
        discovery.requirements.push(need.clone());
        assert!(
            reference_requirement(&discovery, &options)
                .unwrap_err()
                .to_string()
                .contains("不唯一")
        );
        discovery.requirements.pop();
        let mut wrong = options.clone();
        wrong.target_kind = MangaPageReferenceTargetKind::Scene;
        assert!(reference_requirement(&discovery, &wrong).is_err());
        wrong = options.clone();
        wrong.target_name = "其他树根".into();
        assert!(reference_requirement(&discovery, &wrong).is_err());
        for id in 1..=2 {
            discovery.references.push(MangaPageReferenceImageV1 {
                asset: MangaBoundReferenceAsset {
                    asset_kind: MangaReferenceAssetKind::GeneratedImage,
                    asset_id: id,
                    image_path: format!("reference-{id}.png"),
                },
                target_kind: need.target_kind,
                target_name: need.target_name.clone(),
                description: need.description.clone(),
                usage: need.usage.clone(),
            });
            assert_eq!(reference_requirement(&discovery, &options).is_ok(), id < 2);
        }
        discovery.requirements.clear();
        assert!(
            reference_requirement(&discovery, &options)
                .unwrap_err()
                .to_string()
                .contains("未找到")
        );
        discovery.requirements.push(need);
        for id in 3..=12 {
            let mut reference = discovery.references[0].clone();
            reference.target_name = format!("道具{id}");
            reference.asset.asset_id = id;
            discovery.references.push(reference);
        }
        let mut other_need = discovery.requirements[0].clone();
        other_need.target_name = "新道具".into();
        discovery.requirements.push(other_need);
        let mut other = options;
        other.target_name = "新道具".into();
        assert!(
            reference_requirement(&discovery, &other)
                .unwrap_err()
                .to_string()
                .contains("12")
        );
    }
}
