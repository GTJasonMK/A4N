//! Unified project bundle contract.
//!
//! The existing family and freeform packages remain the compatibility
//! implementations for their domain rows. This manifest composes them with
//! project-scoped conversations and durable generation history.

use std::collections::{BTreeMap, HashSet};

use a4n_db::project::bundle::ProjectBundleHistoryRows;
use a4n_domain::clear_canvas_transfer_runtime_identity;
use a4n_domain::generation::GenerationSpecRecord;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{MediaFileEntry, ProjectFamilyPackage, VideoStudioProjectPackage};

mod shooting_upgrade;
pub(in crate::project) use shooting_upgrade::upgrade_family_shooting_contract;

pub(crate) const PROJECT_BUNDLE_PACKAGE_VERSION: &str = "a4n_project_bundle_v2";
pub(crate) const MANIFEST_PATH: &str = "a4n-project-bundle.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ProjectBundlePackage {
    pub version: String,
    pub exported_at: String,
    pub bundle_id: String,
    pub mode: String,
    pub root_project_id: i64,
    pub family: Option<ProjectFamilyPackage>,
    pub canvas_projects: Vec<VideoStudioProjectPackage>,
    #[serde(default)]
    pub standalone_comics: Vec<a4n_db::project::bundle::StandaloneComicProjectBundle>,
    pub history: ProjectBundleHistoryRows,
    pub provider_slots: Vec<ProjectBundleProviderSlot>,
    pub media_files: Vec<MediaFileEntry>,
    #[serde(default)]
    pub media_sha256: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct ProjectBundleProviderSlot {
    pub slot_key: String,
    #[serde(default)]
    pub source_config_id: Option<i64>,
    pub capability: String,
    pub provider: Option<String>,
    pub service_id: Option<String>,
    pub backend: Option<String>,
    pub model: Option<String>,
    pub base_url: Option<String>,
    pub parameters: Value,
    pub configuration_fingerprint_sha256: String,
    pub requires_credentials: bool,
}

impl ProjectBundleProviderSlot {
    pub(crate) fn matches_model(&self, model: &a4n_domain::config::StoredProviderModel) -> bool {
        let Some(source_id) = self.source_config_id else {
            return false;
        };
        let access = model.record.access();
        (source_id == -1) == (model.record.id() == -1)
            && self.capability == model.service.adapter.modality().as_str()
            && self.provider.as_deref() == Some(access.provider_id.as_str())
            && self.service_id.as_deref() == Some(access.service_id.as_str())
            && self.backend.as_deref() == Some(model.service.adapter.backend_id())
            && self.model.as_deref() == Some(model.record.model())
            && self.base_url == model.base_url
            && model.provider_enabled
            && model.service.enabled
            && model.record.access().connection_id.is_some()
            && model.base_url.is_some()
            && (!model.service.api_key_required || model.has_api_key)
    }
}

impl ProjectBundlePackage {
    pub(crate) fn from_manifest(
        mut value: Value,
        media_bytes: &mut std::collections::HashMap<String, Vec<u8>>,
    ) -> Result<Self, String> {
        let reserved_id = super::family_package::maximum_manifest_id(&value);
        let family = value
            .get_mut("family")
            .map(Value::take)
            .filter(|value| !value.is_null());
        let mut package: Self = serde_json::from_value(value).map_err(|error| error.to_string())?;
        if let Some(family) = family {
            let legacy = family["version"].as_str()
                != Some(super::family_package::PROJECT_FAMILY_PACKAGE_VERSION);
            let family = super::family_package::family_package_from_manifest(
                family,
                &mut package.history,
                media_bytes,
                reserved_id,
            )?;
            for copied in family
                .authoring_receipts
                .iter()
                .filter(|receipt| legacy && receipt.kind == "manga_image_copy")
            {
                let entry = family
                    .media_files
                    .iter()
                    .find(|entry| {
                        entry.owner_kind == "generated_image" && entry.owner_id == copied.new_id
                    })
                    .ok_or("迁移后的漫画图片缺少媒体清单")?;
                if package.media_files.iter().any(|existing| existing == entry) {
                    continue;
                }
                if package.media_files.iter().any(|existing| {
                    existing.package_path == entry.package_path
                        || (existing.owner_kind == entry.owner_kind
                            && existing.owner_id == entry.owner_id
                            && existing.field == entry.field)
                }) {
                    return Err("旧包媒体迁移身份冲突".into());
                }
                let bytes = media_bytes
                    .get(&entry.package_path)
                    .ok_or("迁移后的漫画图片字节缺失")?;
                package
                    .media_sha256
                    .insert(entry.package_path.clone(), super::sha256_bytes(bytes));
                package.media_files.push(entry.clone());
            }
            package.family = Some(family);
        }
        Ok(package)
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.version != PROJECT_BUNDLE_PACKAGE_VERSION {
            return Err(format!(
                "项目包版本不受支持: expected={}, actual={}",
                PROJECT_BUNDLE_PACKAGE_VERSION, self.version
            ));
        }
        if self.bundle_id.trim().is_empty() || self.bundle_id.contains(':') {
            return Err("项目包 bundle_id 无效".to_string());
        }
        if self.root_project_id <= 0 {
            return Err("项目包 root_project_id 必须大于 0".to_string());
        }
        if self.family.is_none()
            && self.canvas_projects.is_empty()
            && self.standalone_comics.is_empty()
        {
            return Err("项目包至少需要一个项目族、画布项目或独立漫画项目".to_string());
        }
        if let Some(family) = &self.family
            && family.root_project_id != self.root_project_id
        {
            return Err("项目包根项目与项目族根项目不一致".to_string());
        }
        if self.family.is_some() && !self.canvas_projects.is_empty() {
            return Err("项目族包不能包含 Canvas 项目；请使用独立 Canvas 项目包".to_string());
        }
        if self
            .canvas_projects
            .iter()
            .any(|canvas| !canvas.provider_slots.is_empty())
        {
            return Err("统一项目包中的 Canvas Provider 槽位必须存放在项目包根部".to_string());
        }
        if !self.canvas_projects.is_empty()
            && (self.canvas_projects.len() != 1
                || self.canvas_projects[0].project.id != self.root_project_id
                || self.canvas_projects[0].project.project_kind != "canvas"
                || self.canvas_projects[0].project.root_project_id.is_some()
                || self.canvas_projects[0].project.source_snapshot_id.is_some())
        {
            return Err("统一项目包中的 Canvas 必须是唯一的独立根项目".to_string());
        }
        if !self.standalone_comics.is_empty()
            && (self.standalone_comics.len() != 1
                || self.family.is_some()
                || !self.canvas_projects.is_empty()
                || self.standalone_comics[0].project.id != self.root_project_id)
        {
            return Err("独立漫画项目包不能与其他项目族或画布项目混装".to_string());
        }
        let mut family_project_ids = HashSet::new();
        if let Some(family) = &self.family {
            for project in &family.projects {
                if !family_project_ids.insert(project.id) {
                    return Err(format!("项目包项目重复: {}", project.id));
                }
            }
        }
        let mut canvas_project_ids = HashSet::new();
        for canvas in &self.canvas_projects {
            if canvas.project.id <= 0 {
                return Err("画布项目 ID 必须大于 0".to_string());
            }
            if !canvas_project_ids.insert(canvas.project.id) {
                return Err(format!("画布项目重复: {}", canvas.project.id));
            }
        }
        for comic in &self.standalone_comics {
            if !canvas_project_ids.insert(comic.project.id) {
                return Err(format!("项目包项目重复: {}", comic.project.id));
            }
            a4n_db::project::bundle::validate_standalone_comic_project_bundle(comic)?;
        }
        validate_canvas_ids(
            self.canvas_projects
                .iter()
                .flat_map(|canvas| canvas.canvas_graphs.iter().map(|row| row.id)),
            "canvas_graph",
        )?;
        validate_canvas_ids(
            self.canvas_projects
                .iter()
                .flat_map(|canvas| canvas.canvas_nodes.iter().map(|row| row.id)),
            "canvas_node",
        )?;
        validate_canvas_ids(
            self.canvas_projects
                .iter()
                .flat_map(|canvas| canvas.canvas_edges.iter().map(|row| row.id)),
            "canvas_edge",
        )?;
        validate_canvas_ids(
            self.canvas_projects
                .iter()
                .flat_map(|canvas| canvas.canvas_text_assets.iter().map(|row| row.id)),
            "canvas_text_asset",
        )?;
        validate_media_entries(&self.media_files)?;
        validate_provider_slots(&self.provider_slots)
    }
}

fn validate_canvas_ids(ids: impl Iterator<Item = i64>, table: &str) -> Result<(), String> {
    let mut seen = HashSet::new();
    for id in ids {
        if id <= 0 || !seen.insert(id) {
            return Err(format!("项目包 {table} ID 非法或跨画布重复: {id}"));
        }
    }
    Ok(())
}

pub(crate) fn assemble_project_bundle(
    root_project_id: i64,
    mode: &str,
    family: Option<ProjectFamilyPackage>,
    canvas_projects: Vec<VideoStudioProjectPackage>,
    standalone_comics: Vec<a4n_db::project::bundle::StandaloneComicProjectBundle>,
    history: ProjectBundleHistoryRows,
    media_files: Vec<MediaFileEntry>,
) -> Result<ProjectBundlePackage, String> {
    let provider_slots = collect_provider_slots(&family, &canvas_projects, &history)?;
    let package = ProjectBundlePackage {
        version: PROJECT_BUNDLE_PACKAGE_VERSION.to_string(),
        exported_at: Utc::now().naive_utc().to_string(),
        bundle_id: uuid::Uuid::new_v4().simple().to_string(),
        mode: mode.to_string(),
        root_project_id,
        family,
        canvas_projects,
        standalone_comics,
        history,
        provider_slots,
        media_files,
        media_sha256: BTreeMap::new(),
    };
    package.validate()?;
    Ok(package)
}

pub(crate) fn add_canvas_provider_slot(
    provider_slots: &mut Vec<ProjectBundleProviderSlot>,
    config: &a4n_domain::config::StoredProviderModel,
) -> Result<(), String> {
    let source_config_id = config.record.id();
    if source_config_id != -1 && source_config_id <= 0 {
        return Err("画布 Provider 配置 ID 无效".to_string());
    }
    let capability = config.service.adapter.modality().as_str();
    if provider_slots.iter().any(|slot| {
        slot.source_config_id == Some(source_config_id) && slot.capability == capability
    }) {
        return Ok(());
    }
    let provider = Some(config.record.access().provider_id.clone());
    let service_id = Some(config.record.access().service_id.clone());
    let backend = Some(config.service.adapter.backend_id().to_string());
    let model = Some(config.record.model().to_string());
    let base_url = config.base_url.clone();
    let slot_key = format!("canvas_config:{capability}:{source_config_id}");
    let fingerprint_input = json!({
        "capability": capability,
        "provider": provider,
        "service_id": service_id,
        "backend": backend,
        "model": model,
        "base_url": base_url,
        "parameters": {},
    });
    let fingerprint_bytes =
        serde_json::to_vec(&fingerprint_input).map_err(|error| error.to_string())?;
    provider_slots.push(ProjectBundleProviderSlot {
        slot_key,
        source_config_id: Some(source_config_id),
        capability: capability.to_string(),
        provider,
        service_id,
        backend,
        model,
        base_url,
        parameters: json!({}),
        configuration_fingerprint_sha256: hex_sha256(&fingerprint_bytes),
        requires_credentials: config.service.api_key_required,
    });
    Ok(())
}

fn collect_provider_slots(
    family: &Option<ProjectFamilyPackage>,
    canvas_projects: &[VideoStudioProjectPackage],
    history: &ProjectBundleHistoryRows,
) -> Result<Vec<ProjectBundleProviderSlot>, String> {
    let mut slots = BTreeMap::<String, ProjectBundleProviderSlot>::new();
    for run in &history.generation_runs {
        insert_provider_slot(
            &mut slots,
            "llm",
            run.provider.clone(),
            run.model.clone(),
            None,
            json!({}),
        )?;
    }
    let mut insert_package = |package: &VideoStudioProjectPackage| -> Result<(), String> {
        for spec in &package.generation_specs {
            insert_spec_provider_slot(&mut slots, spec)?;
        }
        for image in &package.generated_images {
            insert_provider_slot(
                &mut slots,
                "image",
                None,
                Some(image.model.clone()),
                None,
                json!({}),
            )?;
        }
        for video in &package.generated_videos {
            insert_provider_slot(
                &mut slots,
                "video",
                None,
                Some(video.model.clone()),
                None,
                json!({}),
            )?;
        }
        Ok(())
    };
    for package in canvas_projects {
        insert_package(package)?;
    }
    if let Some(family) = family {
        for spec in &family.generation_specs {
            let spec = a4n_domain::generation::GenerationSpecRecord::from(spec);
            insert_spec_provider_slot(&mut slots, &spec)?;
        }
        for image in &family.generated_images {
            insert_provider_slot(
                &mut slots,
                "image",
                None,
                Some(image.model.clone()),
                None,
                json!({}),
            )?;
        }
        for video in &family.generated_videos {
            insert_provider_slot(
                &mut slots,
                "video",
                None,
                Some(video.model.clone()),
                None,
                json!({}),
            )?;
        }
    }
    Ok(slots.into_values().collect())
}

fn insert_spec_provider_slot(
    slots: &mut BTreeMap<String, ProjectBundleProviderSlot>,
    spec: &GenerationSpecRecord,
) -> Result<(), String> {
    let mut material = spec.params_json.clone();
    clear_canvas_transfer_runtime_identity(&mut material);
    let provider = material
        .get("provider")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let model = material
        .get("model")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let capability = match spec.target_kind.as_str() {
        value if value.contains("image") => "image",
        value if value.contains("video") => "video",
        _ => "llm",
    };
    insert_provider_slot(
        slots,
        capability,
        provider,
        model,
        material
            .get("base_url")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        material,
    )
}

fn insert_provider_slot(
    slots: &mut BTreeMap<String, ProjectBundleProviderSlot>,
    capability: &str,
    provider: Option<String>,
    model: Option<String>,
    base_url: Option<String>,
    parameters: Value,
) -> Result<(), String> {
    if provider.is_none() && model.is_none() {
        return Ok(());
    }
    let slot_key = format!(
        "{}:{}:{}",
        capability,
        provider.as_deref().unwrap_or("unknown"),
        model.as_deref().unwrap_or("unknown")
    );
    let fingerprint_input = json!({
        "capability": capability,
        "provider": provider,
        "model": model,
        "base_url": base_url,
        "parameters": parameters,
    });
    let fingerprint_bytes =
        serde_json::to_vec(&fingerprint_input).map_err(|error| error.to_string())?;
    let fingerprint = hex_sha256(&fingerprint_bytes);
    slots
        .entry(slot_key.clone())
        .or_insert(ProjectBundleProviderSlot {
            slot_key,
            source_config_id: None,
            capability: capability.to_string(),
            provider,
            service_id: None,
            backend: None,
            model,
            base_url,
            parameters: fingerprint_input["parameters"].clone(),
            configuration_fingerprint_sha256: fingerprint,
            requires_credentials: true,
        });
    Ok(())
}

fn validate_media_entries(entries: &[MediaFileEntry]) -> Result<(), String> {
    let mut paths = HashSet::with_capacity(entries.len());
    for entry in entries {
        if entry.package_path.is_empty()
            || entry.package_path.starts_with('/')
            || entry.package_path.split('/').any(|part| part == "..")
        {
            return Err(format!("媒体包路径不安全: {}", entry.package_path));
        }
        if !paths.insert(entry.package_path.clone()) {
            return Err(format!("媒体包路径重复: {}", entry.package_path));
        }
    }
    Ok(())
}

pub(crate) fn validate_provider_slots(slots: &[ProjectBundleProviderSlot]) -> Result<(), String> {
    let mut keys = HashSet::with_capacity(slots.len());
    let mut sources = HashSet::new();
    for slot in slots {
        if slot.slot_key.is_empty()
            || slot.configuration_fingerprint_sha256.len() != 64
            || !slot
                .configuration_fingerprint_sha256
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
            || slot.source_config_id.is_some_and(|id| id != -1 && id <= 0)
        {
            return Err("项目包 Provider 槽位缺少稳定指纹".to_string());
        }
        if slot.source_config_id.is_some()
            && (!matches!(slot.capability.as_str(), "llm" | "image" | "video")
                || [&slot.provider, &slot.service_id, &slot.backend, &slot.model]
                    .iter()
                    .any(|value| value.as_ref().is_none_or(|value| value.trim().is_empty())))
        {
            return Err("画布 Provider 槽位缺少厂家、服务或模型身份".to_string());
        }
        if !keys.insert(slot.slot_key.clone()) {
            return Err(format!("Provider 槽位重复: {}", slot.slot_key));
        }
        if let Some(id) = slot.source_config_id
            && !sources.insert((slot.capability.as_str(), id))
        {
            return Err("画布 Provider 配置身份重复".to_string());
        }
    }
    Ok(())
}

fn hex_sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use a4n_db::project::bundle::ProjectBundleHistoryRows;

    use super::{
        PROJECT_BUNDLE_PACKAGE_VERSION, ProjectBundlePackage, add_canvas_provider_slot,
        validate_media_entries, validate_provider_slots,
    };

    #[test]
    fn media_paths_reject_traversal() {
        assert!(
            validate_media_entries(&[a4n_api_contract::project_transfer::MediaFileEntry {
                owner_kind: "asset".to_string(),
                owner_id: 1,
                field: "file_path".to_string(),
                original_path: "data/a.png".to_string(),
                package_path: "../escape".to_string(),
            }])
            .is_err()
        );
    }

    #[test]
    fn bundle_version_is_explicit() {
        assert_eq!(PROJECT_BUNDLE_PACKAGE_VERSION, "a4n_project_bundle_v2");
        let _ = std::mem::size_of::<ProjectBundlePackage>();
    }

    #[test]
    fn canvas_provider_slots_keep_source_config_identity_without_duplicates() {
        let mut package = ProjectBundlePackage {
            version: PROJECT_BUNDLE_PACKAGE_VERSION.to_string(),
            exported_at: String::new(),
            bundle_id: "bundle".to_string(),
            mode: "project_bundle".to_string(),
            root_project_id: 1,
            family: None,
            canvas_projects: Vec::new(),
            standalone_comics: Vec::new(),
            history: ProjectBundleHistoryRows::default(),
            provider_slots: Vec::new(),
            media_files: Vec::new(),
            media_sha256: BTreeMap::new(),
        };
        let model = image_model(7);
        add_canvas_provider_slot(&mut package.provider_slots, &model)
            .expect("Provider 槽位应可写入");
        add_canvas_provider_slot(&mut package.provider_slots, &model)
            .expect("重复 Provider 槽位应幂等");
        assert_eq!(package.provider_slots.len(), 1);
        assert_eq!(package.provider_slots[0].source_config_id, Some(7));
        validate_provider_slots(&package.provider_slots).expect("Provider 槽位应通过包校验");
    }

    fn image_model(id: i64) -> a4n_domain::config::StoredProviderModel {
        use a4n_domain::config::{ImageConfigReadRecord, ModelConfigRecord, StoredProviderModel};
        use a4n_domain::provider_access::{ModelRecordAccess, builtin_providers};
        let provider = builtin_providers()
            .into_iter()
            .find(|provider| provider.id == "openai")
            .unwrap();
        let service = provider.service("image").unwrap().clone();
        let base_url = Some("https://models.example.test/v1".to_string());
        StoredProviderModel {
            record: ModelConfigRecord::Image(ImageConfigReadRecord {
                access: ModelRecordAccess {
                    owner_user_id: Some(2),
                    provider_id: provider.id,
                    service_id: service.id.clone(),
                    connection_id: Some(9),
                    revision: 1,
                },
                id,
                name: "image".into(),
                backend: service.adapter.backend_id().into(),
                model: "image-model".into(),
                base_url: base_url.clone(),
                api_key_encrypted: None,
                max_concurrent: 1,
                supported_sizes_json: serde_json::json!([]),
                pricing_json: serde_json::json!({}),
                is_default: false,
            }),
            service,
            base_url,
            provider_enabled: true,
            provider_revision: 1,
            connection_version: Some(3),
            has_api_key: true,
        }
    }

    #[test]
    fn canvas_slots_require_the_exact_available_service_and_template_kind() {
        let model = image_model(-1);
        let mut slots = Vec::new();
        add_canvas_provider_slot(&mut slots, &model).unwrap();
        validate_provider_slots(&slots).unwrap();
        let slot = &slots[0];
        assert!(slot.matches_model(&model));
        assert!(!slot.matches_model(&image_model(7)));
        let mut changed = model.clone();
        changed.has_api_key = false;
        assert!(!slot.matches_model(&changed));
        changed = model.clone();
        changed.provider_enabled = false;
        assert!(!slot.matches_model(&changed));
        let mut changed_slot = slot.clone();
        changed_slot.service_id = Some("other-image-service".into());
        assert!(!changed_slot.matches_model(&model));
        changed_slot = slot.clone();
        changed_slot.source_config_id = None;
        assert!(!changed_slot.matches_model(&model));
        changed_slot = slot.clone();
        changed_slot.source_config_id = Some(0);
        assert!(validate_provider_slots(&[changed_slot]).is_err());
        let mut duplicate = slot.clone();
        duplicate.slot_key = "duplicate".into();
        assert!(validate_provider_slots(&[slot.clone(), duplicate]).is_err());
    }
}
