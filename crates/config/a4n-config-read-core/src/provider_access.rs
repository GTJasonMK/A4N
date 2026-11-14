use a4n_config::provider_credentials::CredentialCipher;
use a4n_db::config::provider_access as records;
use a4n_db::{ConnectionTrait, DbExecutor};
use a4n_domain::auth::{UserRole, parse_user_role};
use a4n_domain::config::{ModelConfigRecord, StoredProviderModel};
use a4n_domain::provider_access::{
    ConfigScope, ModelAdapter, ModelAdapterDescriptor, ModelConfigBinding, ModelModality,
    ModelProvider, ModelRecordAccess, ProviderExecutionIdentity, ProviderService, ServiceLimits,
};
use a4n_error::AppError;
use a4n_provider_contract::{
    EmbeddingProviderConfig, ImageProviderConfig, LlmProviderConfig, VideoProviderConfig,
};

#[derive(Clone, Copy)]
pub enum ConfigurationCaller {
    User(i64),
    System,
}

pub fn adapter_descriptors() -> Vec<ModelAdapterDescriptor> {
    ModelAdapter::ALL
        .iter()
        .copied()
        .map(|adapter| {
            let mut limits = ServiceLimits::default();
            let mut min_duration_secs = None;
            match adapter.modality() {
                ModelModality::Llm => {
                    limits.tools = Some(true);
                    limits.vision = Some(true);
                }
                ModelModality::Image => {
                    let caps = a4n_domain::image::image_provider_capabilities(adapter.backend_id())
                        .expect("declared image adapter");
                    limits.max_reference_images = if caps.supports_reference_images {
                        caps.max_reference_images.map(|max| max as u32)
                    } else {
                        Some(0)
                    };
                }
                ModelModality::Video => {
                    let caps = a4n_video::video_provider_capabilities(adapter.backend_id())
                        .expect("declared video adapter");
                    limits.max_reference_images = caps.max_reference_images.map(|max| max as u32);
                    limits.max_duration_secs = Some(caps.max_duration_secs as u32);
                    limits.last_frame = Some(caps.last_frame);
                    min_duration_secs = Some(caps.min_duration_secs as u32);
                }
                ModelModality::Embedding => {}
            }
            ModelAdapterDescriptor {
                id: adapter,
                display_name: adapter.display_name().into(),
                modality: adapter.modality(),
                requires_connection: adapter.requires_connection(),
                requires_api_key: adapter.requires_api_key(),
                supports_model_discovery: adapter.supports_model_discovery(),
                limits,
                min_duration_secs,
            }
        })
        .collect()
}

/// Resolves ownership from the model catalog; endpoint URLs never determine manufacturers.
pub async fn manufacturer_binding_for_import(
    db: &impl ConnectionTrait,
    binding: &ModelConfigBinding,
    model: &str,
) -> Result<ModelConfigBinding, AppError> {
    use a4n_domain::provider_access::{is_model_manufacturer, manufacturer_for_model};
    if is_model_manufacturer(&binding.provider_id) {
        return Ok(binding.clone());
    }
    let source = records::provider_by_id(db, &binding.provider_id).await?;
    let adapter = source
        .service(&binding.service_id)
        .map_err(AppError::ConfigError)?
        .adapter;
    if adapter == ModelAdapter::LocalHash {
        return Ok(binding.clone());
    }
    let providers = records::list_providers(db).await?;
    let named = manufacturer_for_model(adapter.modality(), model);
    let candidates = providers
        .iter()
        .filter(|provider| is_model_manufacturer(&provider.id))
        .filter(|provider| match named {
            Some(id) => provider.id == id,
            None => provider.services.iter().any(|service| {
                service.adapter.modality() == adapter.modality()
                    && service
                        .model_presets
                        .iter()
                        .any(|preset| preset.model == model)
            }),
        })
        .collect::<Vec<_>>();
    let provider = match candidates.as_slice() {
        [] => {
            return Err(AppError::ConfigError(format!(
                "模型 {model} 尚未登记所属厂家，请先补充厂家与型号目录；原配置已保留"
            )));
        }
        [provider] => *provider,
        _ => {
            return Err(AppError::ConfigError(format!(
                "模型 {model} 的厂家目录有歧义，请明确选择厂家"
            )));
        }
    };
    let service = provider
        .services
        .iter()
        .find(|service| service.adapter == adapter)
        .ok_or_else(|| {
            AppError::ConfigError(format!(
                "厂家 {} 尚未配置原调用协议 {}，原配置已保留",
                provider.name,
                adapter.display_name()
            ))
        })?;
    Ok(ModelConfigBinding {
        provider_id: provider.id.clone(),
        service_id: service.id.clone(),
        connection_id: binding.connection_id,
        scope: binding.scope,
    })
}

pub fn validate_provider_capabilities(provider: &ModelProvider) -> Result<(), AppError> {
    provider.validate().map_err(AppError::InvalidArgument)?;
    let adapters = adapter_descriptors();
    for service in &provider.services {
        let adapter = adapters
            .iter()
            .find(|descriptor| descriptor.id == service.adapter)
            .expect("declared adapter");
        let limits = &service.limits;
        if limits.last_frame == Some(true) && adapter.limits.last_frame == Some(false)
            || limits
                .max_duration_secs
                .zip(adapter.limits.max_duration_secs)
                .is_some_and(|(limit, max)| limit > max)
            || limits
                .max_duration_secs
                .zip(adapter.min_duration_secs)
                .is_some_and(|(limit, min)| limit < min)
            || limits
                .max_reference_images
                .zip(adapter.limits.max_reference_images)
                .is_some_and(|(limit, max)| limit > max)
        {
            return Err(AppError::InvalidArgument(
                "接入服务声明超出了适配器已实现的能力".into(),
            ));
        }
    }
    Ok(())
}

pub fn effective_service_limits(service: &ProviderService) -> ServiceLimits {
    let mut limits = adapter_descriptors()
        .into_iter()
        .find(|adapter| adapter.id == service.adapter)
        .expect("declared adapter")
        .limits;
    let upper = |left: Option<u32>, right: Option<u32>| match (left, right) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (left, right) => left.or(right),
    };
    let enabled = |left: Option<bool>, right: Option<bool>| match (left, right) {
        (Some(left), Some(right)) => Some(left && right),
        (left, right) => left.or(right),
    };
    limits.max_reference_images = upper(
        limits.max_reference_images,
        service.limits.max_reference_images,
    );
    limits.max_duration_secs = upper(limits.max_duration_secs, service.limits.max_duration_secs);
    limits.tools = enabled(limits.tools, service.limits.tools);
    limits.vision = enabled(limits.vision, service.limits.vision);
    limits.last_frame = enabled(limits.last_frame, service.limits.last_frame);
    limits
}

pub async fn active_user_role(db: &impl DbExecutor, user_id: i64) -> Result<UserRole, AppError> {
    if user_id <= 0 {
        return Err(AppError::Unauthorized("账号身份无效".into()));
    }
    let user = a4n_db::auth::user_summary_by_id(db, user_id).await?;
    if !user.is_active {
        return Err(AppError::Forbidden("用户已停用".into()));
    }
    parse_user_role(&user.role).map_err(AppError::from)
}

pub async fn authorize_scope(
    db: &impl DbExecutor,
    user_id: i64,
    scope: ConfigScope,
) -> Result<Option<i64>, AppError> {
    let role = active_user_role(db, user_id).await?;
    match scope {
        ConfigScope::Personal => Ok(Some(user_id)),
        ConfigScope::System if role == UserRole::Admin => Ok(None),
        ConfigScope::System => Err(AppError::Forbidden("需要管理员配置权限".into())),
    }
}

pub async fn visible_models(
    db: &impl DbExecutor,
    user_id: i64,
    scope: ConfigScope,
    kind: ModelModality,
) -> Result<Vec<StoredProviderModel>, AppError> {
    let owner = authorize_scope(db, user_id, scope).await?;
    let mut models = records::model_records(db, owner, kind, None).await?;
    if owner.is_none() || kind == ModelModality::Embedding {
        return Ok(models);
    }
    let Some(mut template) = records::model_records(db, None, kind, None)
        .await?
        .into_iter()
        .find(|model| model.record.is_default())
    else {
        return Ok(models);
    };
    let connection_id = records::account_template_connection_id(db, user_id, kind).await?;
    let connection = match connection_id {
        Some(id) => Some(
            records::connection_version(db, owner, id, None)
                .await?
                .summary,
        ),
        None => None,
    };
    if connection
        .as_ref()
        .is_some_and(|connection| connection.provider_id != template.record.access().provider_id)
    {
        return Err(AppError::ConfigError(
            "系统模板与个人连接厂家不一致，请重新绑定".into(),
        ));
    }
    let is_default = records::account_default_selection(db, user_id, kind)
        .await?
        .is_some_and(|(_, system)| system);
    template.has_api_key = connection
        .as_ref()
        .is_some_and(|connection| connection.has_api_key);
    template.base_url = connection
        .as_ref()
        .map(|connection| connection.base_url.clone());
    template.connection_version = connection.as_ref().map(|connection| connection.revision);
    macro_rules! template_record {
        ($record:expr, $url:expr) => {{
            $record.id = -1;
            $record.is_default = is_default;
            $record.access.owner_user_id = owner;
            $record.access.connection_id = connection_id;
            $record.base_url = $url;
        }};
    }
    // 未绑定模板的摘要地址为空字符串，可用性仍由连接元数据判断。
    let display_url = template.base_url.clone().unwrap_or_default();
    match &mut template.record {
        ModelConfigRecord::Llm(record) => {
            template_record!(record, display_url);
        }
        ModelConfigRecord::Image(record) => template_record!(record, Some(display_url)),
        ModelConfigRecord::Video(record) => template_record!(record, Some(display_url)),
        ModelConfigRecord::Embedding(_) => unreachable!("embedding templates excluded"),
    }
    models.insert(0, template);
    Ok(models)
}

pub struct ResolvedModelBinding {
    pub access: ModelRecordAccess,
    pub identity: ProviderExecutionIdentity,
    pub service: ProviderService,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
}

impl ResolvedModelBinding {
    pub fn required_base_url(&self) -> Result<&str, AppError> {
        self.base_url
            .as_deref()
            .ok_or_else(|| AppError::ConfigError("该模型需要 API 连接".into()))
    }
}

pub async fn resolve_model_binding(
    db: &impl ConnectionTrait,
    owner: Option<i64>,
    binding: &ModelConfigBinding,
    kind: ModelModality,
    revision: i64,
    require_enabled: bool,
) -> Result<ResolvedModelBinding, AppError> {
    if (owner.is_some()) != (binding.scope == ConfigScope::Personal) {
        return Err(AppError::Forbidden("连接配置作用域与账号不一致".into()));
    }
    records::lock_provider_reference(db, &binding.provider_id).await?;
    let provider = records::provider_by_id(db, &binding.provider_id).await?;
    let service = provider
        .service(&binding.service_id)
        .map_err(AppError::ConfigError)?
        .clone();
    if service.adapter.modality() != kind {
        return Err(AppError::InvalidArgument("模型与接入服务模态不一致".into()));
    }
    if require_enabled && (!provider.enabled || !service.enabled) {
        return Err(AppError::ConfigError("厂家或接入服务已停用".into()));
    }
    let connection = match binding.connection_id {
        Some(id) => {
            if !service.adapter.requires_connection() {
                return Err(AppError::InvalidArgument("本地算法不接受 API 连接".into()));
            }
            let connection = records::connection_version(db, owner, id, None).await?;
            if connection.summary.provider_id != provider.id {
                return Err(AppError::InvalidArgument(
                    "连接与接入服务不属于同一厂家".into(),
                ));
            }
            Some(connection)
        }
        None if service.adapter.requires_connection() => {
            return Err(AppError::ConfigError("请选择 API 连接".into()));
        }
        None => None,
    };
    let api_key = connection
        .as_ref()
        .and_then(|record| {
            record
                .credential_ciphertext
                .as_deref()
                .map(|ciphertext| (record, ciphertext))
        })
        .map(|(record, ciphertext)| {
            CredentialCipher::from_env()?.decrypt(
                owner,
                record.summary.id,
                record.summary.revision,
                ciphertext,
            )
        })
        .transpose()?;
    let identity = ProviderExecutionIdentity {
        owner_user_id: owner,
        provider_id: provider.id.clone(),
        service_id: service.id.clone(),
        provider_revision: provider.revision,
        adapter: service.adapter,
        api_key_required: service.api_key_required,
        connection_id: binding.connection_id,
        connection_version: connection.as_ref().map(|record| record.summary.revision),
        limits: effective_service_limits(&service),
        text_options: service.text_options.clone(),
        trusted_internal_origin: if service.trusted_internal_origin {
            service.default_base_url.clone()
        } else {
            None
        },
    };
    Ok(ResolvedModelBinding {
        access: ModelRecordAccess {
            owner_user_id: owner,
            provider_id: provider.id,
            service_id: service.id.clone(),
            connection_id: binding.connection_id,
            revision,
        },
        identity,
        service,
        base_url: connection.map(|record| record.summary.base_url),
        api_key,
    })
}

async fn selected_model(
    db: &impl ConnectionTrait,
    caller: ConfigurationCaller,
    kind: ModelModality,
    config_id: Option<i64>,
) -> Result<Option<(StoredProviderModel, Option<i64>)>, AppError> {
    match caller {
        ConfigurationCaller::System => {
            let id = match config_id {
                None | Some(-1) => records::system_default_model_id(db, kind).await?,
                Some(id) if id > 0 => id,
                _ => return Err(AppError::InvalidArgument("模型配置 ID 无效".into())),
            };
            Ok(Some((
                records::model_record(db, None, kind, id).await?,
                None,
            )))
        }
        ConfigurationCaller::User(user_id) => {
            match config_id {
                Some(-1) => {}
                Some(id) if id > 0 => {
                    return Ok(Some((
                        records::model_record(db, Some(user_id), kind, id).await?,
                        None,
                    )));
                }
                Some(_) => return Err(AppError::InvalidArgument("模型配置 ID 无效".into())),
                None => match records::account_default_selection(db, user_id, kind).await? {
                    None => return Ok(None),
                    Some((Some(id), false)) => {
                        return Ok(Some((
                            records::model_record(db, Some(user_id), kind, id).await?,
                            None,
                        )));
                    }
                    Some((None, true)) => {}
                    _ => return Err(AppError::ConfigError("账号默认模型记录无效".into())),
                },
            };
            if kind == ModelModality::Embedding {
                return Err(AppError::InvalidArgument("Embedding 不使用系统模板".into()));
            }
            let connection = records::account_template_connection_id(db, user_id, kind)
                .await?
                .ok_or_else(|| AppError::ConfigError("请先为系统默认模板绑定个人连接".into()))?;
            let id = records::system_default_model_id(db, kind).await?;
            Ok(Some((
                records::model_record(db, None, kind, id).await?,
                Some(connection),
            )))
        }
    }
}

enum ResolvedConfiguration {
    Llm(LlmProviderConfig),
    Image(ImageProviderConfig),
    Video(VideoProviderConfig),
    Embedding(EmbeddingProviderConfig),
}

async fn resolve_configuration(
    db: &impl DbExecutor,
    caller: ConfigurationCaller,
    kind: ModelModality,
    config_id: Option<i64>,
) -> Result<Option<ResolvedConfiguration>, AppError> {
    let owner = match caller {
        ConfigurationCaller::User(user_id) => {
            active_user_role(db, user_id).await?;
            Some(user_id)
        }
        ConfigurationCaller::System => None,
    };
    let transaction = db.begin_db_transaction().await?;
    let Some((stored, template_connection)) =
        selected_model(&transaction, caller, kind, config_id).await?
    else {
        return Ok(None);
    };
    let mut binding = stored.record.access().binding();
    if let Some(connection) = template_connection {
        binding.scope = ConfigScope::Personal;
        binding.connection_id = Some(connection);
    }
    let bound = resolve_model_binding(
        &transaction,
        owner,
        &binding,
        kind,
        stored.record.access().revision,
        true,
    )
    .await?;
    let result = match stored.record {
        ModelConfigRecord::Llm(mut record) => {
            record.base_url = bound.required_base_url()?.into();
            record.api_key_encrypted = bound.api_key;
            ResolvedConfiguration::Llm(super::llm_provider_config(record, bound.identity)?)
        }
        ModelConfigRecord::Image(mut record) => {
            record.base_url = bound.base_url;
            record.api_key_encrypted = bound.api_key;
            ResolvedConfiguration::Image(super::image_provider_config(record, bound.identity)?)
        }
        ModelConfigRecord::Video(mut record) => {
            record.base_url = bound.base_url;
            record.api_key_encrypted = bound.api_key;
            ResolvedConfiguration::Video(super::video_provider_config(record, bound.identity)?)
        }
        ModelConfigRecord::Embedding(mut record) => {
            record.base_url = bound.base_url;
            record.api_key_encrypted = bound.api_key;
            ResolvedConfiguration::Embedding(super::embedding_provider_config(
                record,
                bound.identity,
            )?)
        }
    };
    transaction.commit().await?;
    Ok(Some(result))
}

pub async fn resolve_llm_config(
    db: &impl DbExecutor,
    caller: ConfigurationCaller,
    id: Option<i64>,
) -> Result<LlmProviderConfig, AppError> {
    match resolve_configuration(db, caller, ModelModality::Llm, id).await? {
        Some(ResolvedConfiguration::Llm(config)) => Ok(config),
        _ => Err(AppError::ConfigError("请先设置默认文本模型".into())),
    }
}
pub async fn resolve_image_config(
    db: &impl DbExecutor,
    caller: ConfigurationCaller,
    id: Option<i64>,
) -> Result<ImageProviderConfig, AppError> {
    match resolve_configuration(db, caller, ModelModality::Image, id).await? {
        Some(ResolvedConfiguration::Image(config)) => Ok(config),
        _ => Err(AppError::ConfigError("请先设置默认图片模型".into())),
    }
}
pub async fn resolve_video_config(
    db: &impl DbExecutor,
    caller: ConfigurationCaller,
    id: Option<i64>,
) -> Result<VideoProviderConfig, AppError> {
    match resolve_configuration(db, caller, ModelModality::Video, id).await? {
        Some(ResolvedConfiguration::Video(config)) => Ok(config),
        _ => Err(AppError::ConfigError("请先设置默认视频模型".into())),
    }
}
pub async fn default_embedding_config_optional(
    db: &impl DbExecutor,
    caller: ConfigurationCaller,
) -> Result<Option<EmbeddingProviderConfig>, AppError> {
    match resolve_configuration(db, caller, ModelModality::Embedding, None).await? {
        Some(ResolvedConfiguration::Embedding(config)) => Ok(Some(config)),
        None => Ok(None),
        _ => Err(AppError::ConfigError("Embedding 配置模态不一致".into())),
    }
}
pub async fn resolve_embedding_config(
    db: &impl DbExecutor,
    caller: ConfigurationCaller,
    id: Option<i64>,
) -> Result<EmbeddingProviderConfig, AppError> {
    match resolve_configuration(db, caller, ModelModality::Embedding, id).await? {
        Some(ResolvedConfiguration::Embedding(config)) => Ok(config),
        _ => Err(AppError::ConfigError("请先设置默认 Embedding 模型".into())),
    }
}

pub async fn save_video_execution(
    db: &impl ConnectionTrait,
    video_id: i64,
    config: &VideoProviderConfig,
) -> Result<(), AppError> {
    let mut saved = config.clone();
    saved.base_url = None;
    saved.api_key = None;
    records::save_video_execution(db, video_id, &config.identity, serde_json::to_value(saved)?)
        .await
}

pub async fn admit_video_execution(
    db: &impl DbExecutor,
    video_id: i64,
    config: &VideoProviderConfig,
) -> Result<(), AppError> {
    if config.max_concurrent <= 0 {
        return Err(AppError::ConfigError("视频并发上限必须大于零".into()));
    }
    let connection_id = config
        .identity
        .connection_id
        .ok_or_else(|| AppError::ConfigError("视频执行缺少连接身份".into()))?;
    let transaction = db.begin_db_transaction().await?;
    records::lock_video_connection(&transaction, config.identity.owner_user_id, connection_id)
        .await?;
    if !records::has_video_execution(&transaction, video_id).await? {
        let active = records::active_video_execution_ids(
            &transaction,
            config.id,
            config.identity.owner_user_id,
            connection_id,
        )
        .await?;
        if active.len() >= config.max_concurrent as usize {
            return Err(AppError::InvalidArgument(format!(
                "当前视频连接已有 {} 个进行中任务，已达到并发上限 {}",
                active.len(),
                config.max_concurrent
            )));
        }
    }
    save_video_execution(&transaction, video_id, config).await?;
    transaction.commit().await?;
    Ok(())
}

pub async fn restore_video_execution(
    db: &impl ConnectionTrait,
    video_id: i64,
) -> Result<VideoProviderConfig, AppError> {
    let mut config: VideoProviderConfig =
        serde_json::from_value(records::saved_video_execution(db, video_id).await?)?;
    let identity = &config.identity;
    identity
        .validate_for(ModelModality::Video)
        .map_err(AppError::ConfigError)?;
    let connection = records::connection_version(
        db,
        identity.owner_user_id,
        identity
            .connection_id
            .ok_or_else(|| AppError::ConfigError("视频执行配置缺少连接".into()))?,
        identity.connection_version,
    )
    .await?;
    if connection.summary.provider_id != identity.provider_id {
        return Err(AppError::ConfigError("视频执行连接与厂家身份不一致".into()));
    }
    config.api_key = connection
        .credential_ciphertext
        .as_deref()
        .map(|ciphertext| {
            CredentialCipher::from_env()?.decrypt(
                identity.owner_user_id,
                connection.summary.id,
                connection.summary.revision,
                ciphertext,
            )
        })
        .transpose()?;
    config.base_url = Some(connection.summary.base_url);
    Ok(config)
}
