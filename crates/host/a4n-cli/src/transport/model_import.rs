use super::*;
use crate::config::{ModelImportState, StoredRuntimeConfig};
use a4n_api_contract::{
    config::{
        LegacyModelImportInput, LegacyModelImportReceipt, LegacyModelInput, LegacyModelSelection,
        LegacySystemKey,
    },
    provider_catalog::ModelModality,
};

impl ApiClient {
    pub(crate) async fn migrate_legacy_model_settings(&mut self) -> Result<()> {
        let Some(StoredRuntimeConfig::Legacy(legacy)) = &self.stored.runtime_config_snapshot else {
            return Ok(());
        };
        let legacy = legacy.clone();
        let user = self.current_user().await?;
        let import = {
            let _lock = lock_config(&self.config_path)?;
            let mut stored = StoredConfig::load_unlocked(&self.config_path)?;
            self.ensure_stored_server_matches(&stored)?;
            let state = stored
                .model_import
                .get_or_insert_with(|| ModelImportState {
                    source_id: uuid::Uuid::new_v4().to_string(),
                    owner_user_id: user.id,
                    server: self.api_base.clone(),
                    receipt: None,
                    embedding_device_paths: Default::default(),
                })
                .clone();
            if state.owner_user_id != user.id || state.server != self.api_base {
                bail!("CLI 旧模型配置已归属其他账号或服务器，请使用原账号完成迁移");
            }
            stored.save_unlocked(&self.config_path)?;
            self.stored = stored;
            state
        };
        let input = legacy_import_input(&legacy, &import.source_id)?;
        let secrets: Vec<String> = input
            .models
            .iter()
            .filter_map(|model| model.api_key.clone())
            .chain(input.system_keys.iter().map(|key| key.api_key.clone()))
            .collect();
        let result = self
            .send_json(routing::command_request(
                "import_legacy_models",
                json!({ "input": input }),
            )?)
            .await
            .map_err(|error| redact_error_values(error, &secrets))?;
        let receipt: LegacyModelImportReceipt =
            serde_json::from_value(result).context("模型迁移回执无效")?;
        if receipt.source_id != import.source_id
            || receipt.models.len() != input.models.len()
            || input.models.iter().any(|model| {
                !receipt.models.iter().any(|saved| {
                    saved.modality == model.modality && saved.local_id == model.local_id
                })
            })
        {
            bail!("模型迁移回执与原配置不一致，原配置已保留");
        }
        let mut current = serde_json::Map::new();
        current.insert("schema_version".into(), json!(3));
        for key in ["web_search", "web_fetch", "client_context"] {
            if let Some(value) = legacy.get(key) {
                current.insert(key.into(), value.clone());
            }
        }
        let current = serde_json::from_value(Value::Object(current))
            .context("旧设备配置转换失败，模型已入库，原配置仍保留")?;
        let _lock = lock_config(&self.config_path)?;
        let mut stored = StoredConfig::load_unlocked(&self.config_path)?;
        self.ensure_stored_server_matches(&stored)?;
        if stored.session_id != self.stored.session_id
            || !matches!(&stored.runtime_config_snapshot, Some(StoredRuntimeConfig::Legacy(value)) if value == &legacy)
        {
            bail!("迁移期间 CLI 登录或配置已变化，迁移成果已保存，原配置仍保留");
        }
        stored.runtime_config_snapshot = Some(StoredRuntimeConfig::Current(current));
        let mut embedding_device_paths = import.embedding_device_paths.clone();
        if let Some(model) = legacy.get("embedding") {
            if let (Some(local_id), Some(path)) = (
                model.get("id").and_then(Value::as_i64),
                model.get("local_model_path").and_then(Value::as_str),
            ) {
                let imported = receipt
                    .models
                    .iter()
                    .find(|model| {
                        model.modality == ModelModality::Embedding && model.local_id == local_id
                    })
                    .context("Embedding 设备路径缺少迁移 ID 映射")?;
                embedding_device_paths.insert(imported.config_id, path.into());
            }
        }
        stored.model_import = Some(ModelImportState {
            receipt: Some(receipt),
            embedding_device_paths,
            ..import
        });
        stored.save_unlocked(&self.config_path)?;
        self.stored = stored;
        Ok(())
    }
}

fn legacy_import_input(value: &Value, source_id: &str) -> Result<LegacyModelImportInput> {
    let object = value.as_object().context("旧运行时配置必须是对象")?;
    let allowed = [
        "schema_version",
        "llm",
        "llm_configs",
        "image",
        "image_configs",
        "video",
        "video_configs",
        "embedding",
        "web_search",
        "web_fetch",
        "client_context",
        "llm_default_source",
        "image_default_source",
        "video_default_source",
        "system_llm_api_key_encrypted",
        "system_image_api_key_encrypted",
        "system_video_api_key_encrypted",
    ];
    if object.keys().any(|key| !allowed.contains(&key.as_str())) {
        bail!("旧运行时配置包含未知字段，请检查原配置");
    }
    let mut input = LegacyModelImportInput {
        source_id: source_id.into(),
        models: Vec::new(),
        defaults: Vec::new(),
        system_keys: Vec::new(),
    };
    for (kind, key) in [
        (ModelModality::Llm, "llm"),
        (ModelModality::Image, "image"),
        (ModelModality::Video, "video"),
        (ModelModality::Embedding, "embedding"),
    ] {
        let mut models: std::collections::BTreeMap<i64, Value> = std::collections::BTreeMap::new();
        if let Some(list) = object.get(&format!("{key}_configs")) {
            for model in list.as_array().context("旧模型列表必须是数组")? {
                let id = model
                    .get("id")
                    .and_then(Value::as_i64)
                    .filter(|id| *id > 0)
                    .context("旧模型 ID 无效")?;
                if models.insert(id, model.clone()).is_some() {
                    bail!("旧模型列表包含重复 ID");
                }
            }
        }
        let active = object.get(key).filter(|value| !value.is_null());
        let source = object
            .get(&format!("{key}_default_source"))
            .and_then(Value::as_str);
        if source.is_some_and(|source| !matches!(source, "local" | "system")) {
            bail!("旧默认模型来源无效");
        }
        if let Some(active) = active {
            let id = active
                .get("id")
                .and_then(Value::as_i64)
                .context("旧默认模型缺少 ID")?;
            if id > 0 {
                if let Some(previous) = models.insert(id, active.clone()) {
                    let mut previous = previous;
                    let mut current = active.clone();
                    for value in [&mut previous, &mut current] {
                        let object = value.as_object_mut().context("旧模型配置必须是对象")?;
                        object.remove("is_default");
                        object.remove("has_api_key");
                    }
                    if previous != current {
                        bail!("旧默认模型与模型列表内容不一致");
                    }
                }
                if source != Some("system") {
                    input.defaults.push(LegacyModelSelection {
                        modality: kind,
                        local_id: id,
                    });
                }
            } else if id != -1 || kind == ModelModality::Embedding {
                bail!("旧默认模型 ID 无效");
            }
        }
        if active.is_none() && source != Some("system") {
            let defaults: Vec<_> = models
                .iter()
                .filter(|(_, model)| model.get("is_default").and_then(Value::as_bool) == Some(true))
                .map(|(id, _)| *id)
                .collect();
            if defaults.len() > 1 {
                bail!("旧模型列表含多个默认项");
            }
            if let Some(id) = defaults.first() {
                input.defaults.push(LegacyModelSelection {
                    modality: kind,
                    local_id: *id,
                });
            }
        }
        let system_key = object
            .get(&format!("system_{key}_api_key_encrypted"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|key| !key.is_empty());
        if let Some(api_key) = system_key {
            input.system_keys.push(LegacySystemKey {
                modality: kind,
                api_key: api_key.into(),
            });
            if source == Some("system") || active.is_some_and(|model| model["id"] == -1) {
                input.defaults.push(LegacyModelSelection {
                    modality: kind,
                    local_id: -1,
                });
            }
        }
        for (id, model) in models {
            let mut parameters = model.as_object().cloned().context("旧模型配置必须是对象")?;
            let backend = parameters
                .remove(if kind == ModelModality::Llm {
                    "provider"
                } else {
                    "backend"
                })
                .and_then(|value| value.as_str().map(str::to_string))
                .context("旧模型缺少接入类型")?;
            let base_url = parameters
                .remove("base_url")
                .filter(|value| !value.is_null())
                .map(|value| value.as_str().map(str::to_string).context("旧连接地址无效"))
                .transpose()?;
            let api_key = parameters
                .remove("api_key_encrypted")
                .filter(|value| !value.is_null())
                .map(|value| value.as_str().map(str::to_string).context("旧密钥字段无效"))
                .transpose()?;
            parameters.remove("local_model_path");
            for key in ["id", "is_default", "has_api_key"] {
                parameters.remove(key);
            }
            input.models.push(LegacyModelInput {
                local_id: id,
                modality: kind,
                backend,
                base_url,
                api_key,
                parameters: Value::Object(parameters),
            });
        }
    }
    Ok(input)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_snapshot_is_migration_input_and_never_a_new_runtime_contract() {
        let value = json!({"schema_version":2,"llm":{"id":7,"name":"text","provider":"deepseek","base_url":"https://example.test/v1","api_key_encrypted":"synthetic-key","model":"text","is_default":true},"llm_default_source":"local"});
        let input = legacy_import_input(&value, "source").unwrap();
        assert_eq!(input.models[0].local_id, 7);
        assert_eq!(input.models[0].api_key.as_deref(), Some("synthetic-key"));
        assert!(
            input.models[0]
                .parameters
                .get("api_key_encrypted")
                .is_none()
        );
        assert_eq!(input.defaults[0].local_id, 7);
        assert!(serde_json::from_value::<RuntimeConfigSnapshot>(value).is_err());
    }

    #[test]
    fn active_selection_may_differ_from_list_default_flags_but_not_credentials() {
        let model = json!({"id": 7, "name": "text", "provider": "openai", "base_url": "https://example.test/v1", "api_key_encrypted": "synthetic-key", "model": "text", "is_default": false});
        let mut value = json!({"schema_version": 2, "llm_configs": [model.clone()], "llm": model, "llm_default_source": "local"});
        value["llm"]["is_default"] = json!(true);
        let input = legacy_import_input(&value, "source").unwrap();
        assert_eq!(input.models.len(), 1);
        assert_eq!(input.defaults[0].local_id, 7);
        value["llm"]["api_key_encrypted"] = json!("different-key");
        assert!(legacy_import_input(&value, "source").is_err());
    }
}
