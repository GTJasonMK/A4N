use std::collections::{HashMap, HashSet};

use a4n_api_contract::prompt::{
    AbRenderResult, CategoryInfo, ProjectPromptOverrideSummary, PromptEntrySummary,
    PromptExecutionContext, PromptMutationApplicationPort, PromptReadApplicationPort,
    PromptVersionSummary, RemoveOverrideInput, RenderInput, SetOverrideInput, UpdatePromptInput,
    ValidateVarsInput, VersionDiffInput,
};
use a4n_error::AppError;
use a4n_prompt_contract::{
    CountOutput, PromptBatchUpdate, PromptCategory, PromptDescription, PromptDescriptionsOutput,
    PromptDescriptionsPayload, PromptEmptyPayload, PromptEntry, PromptListOutput,
    PromptNamePayload, PromptRenderOutput, PromptRenderResolvedPayload, PromptUpdateManyPayload,
    PromptUpdatePayload, PromptValidateOutput, PromptValidatePayload, PromptValidateSourcesPayload,
    PromptVersionDiffOutput, PromptVersionDiffPayload, PromptVersionHistoryOutput,
};
use a4n_service_client::sidecar_response_payload;
use a4n_service_protocol::{
    PROMPT_RENDER_CAPABILITY_VERSION, ServiceRequest, ServiceRequestContext, ServiceResponse,
    TraceContext,
};
use async_trait::async_trait;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::OrchestratorContext;
use a4n_db::prompt_override::normalize_project_override_identity;
use a4n_domain::collaboration::ProjectAccessRole;

const PROJECT_CONTEXT_ROOT: &str = "project_info";
mod content_documents;
mod output_definitions;
use output_definitions::output_definitions;
impl OrchestratorContext {
    pub(crate) async fn list_prompt_records_validated(
        &self,
        context: &PromptExecutionContext,
    ) -> Result<Vec<PromptEntrySummary>, AppError> {
        let entries = self.prompt_entries_for_execution(context).await?;
        let names = entries
            .iter()
            .map(|entry| entry.name.clone())
            .collect::<Vec<_>>();
        let descriptions = self
            .prompt_descriptions_for_execution(context, &names, false)
            .await?;
        entries
            .iter()
            .map(|entry| {
                prompt_entry_summary(entry, descriptions[&entry.name].default_definition.clone())
            })
            .collect()
    }

    pub(crate) async fn prompt_runtime_entry_validated(
        &self,
        context: &PromptExecutionContext,
        name: &str,
    ) -> Result<PromptEntry, AppError> {
        self.prompt_entry_for_execution(context, name).await
    }

    pub(crate) async fn prompt_runtime_entries_validated(
        &self,
        context: &PromptExecutionContext,
    ) -> Result<Vec<PromptEntry>, AppError> {
        self.prompt_entries_for_execution(context).await
    }

    pub(crate) fn prompt_default_assembly_call_key(&self, prompt_name: &str) -> String {
        format!("prompt:{prompt_name}")
    }

    async fn prompt_project_context_value(
        &self,
        project: &a4n_domain::project::ProjectRecord,
    ) -> Result<Value, AppError> {
        Ok(json!({
            "id": project.id,
            "title": project.title,
            "description": project.description,
            "project_type": project.project_type,
            "project_kind": project.project_kind,
            "source_sync_status": project.source_sync_status,
            "status": project.status,
            "current_chapter": project.current_chapter,
            "raw_blueprint": project.raw_blueprint,
            "import_analysis_progress": project.import_analysis_progress,
            "export_config": project.export_config,
            "structured_outputs": self.recent_custom_outputs(project.id).await?,
        }))
    }

    pub(crate) async fn render_prompt_for_call_validated(
        &self,
        context: &PromptExecutionContext,
        call_key: &str,
        template_name: &str,
        variables: &HashMap<String, Value>,
        project_id: Option<i64>,
    ) -> Result<String, AppError> {
        let definition = self
            .compile_prompt_definition(
                context,
                call_key,
                template_name,
                None,
                variables,
                project_id,
                false,
            )
            .await?;
        Ok(a4n_prompt::definition::template_source(&definition))
    }

    pub(crate) async fn render_request_definition_validated(
        &self,
        context: &PromptExecutionContext,
        call_key: &str,
        template_name: &str,
        variables: &HashMap<String, Value>,
        project_id: Option<i64>,
    ) -> Result<a4n_domain::prompt::PromptDefinition, AppError> {
        self.compile_prompt_definition(
            context,
            call_key,
            template_name,
            None,
            variables,
            project_id,
            false,
        )
        .await
    }

    async fn compile_prompt_definition(
        &self,
        context: &PromptExecutionContext,
        call_key: &str,
        name: &str,
        override_definition: Option<a4n_domain::prompt::PromptDefinition>,
        variables: &HashMap<String, Value>,
        project_id: Option<i64>,
        sample_bindings: bool,
    ) -> Result<a4n_domain::prompt::PromptDefinition, AppError> {
        if call_key != self.prompt_default_assembly_call_key(name) {
            let descriptions = self
                .prompt_descriptions_for_execution(context, &[name.to_string()], false)
                .await?;
            if !descriptions[name]
                .assembly_call_keys
                .iter()
                .any(|key| key == call_key)
            {
                return Err(AppError::InvalidArgument(format!(
                    "提示词 {name} 未注册调用归属 {call_key}"
                )));
            }
        }
        let tx = a4n_db::prompt_override::configuration_transaction(&self.database, false)
            .await
            .map_err(AppError::database)?;
        let sources = self
            .prompt_configuration_sources_in(context, project_id, &tx)
            .await?;
        let definition = a4n_prompt::definition::resolve_definition_sources(
            name,
            override_definition.as_ref(),
            &sources,
        )?;
        output_definitions::validate_output_configuration(name, &definition)?;
        let mut variables = variables.clone();
        let uses_project_context = project_id.is_some()
            && definition
                .regions
                .iter()
                .any(|region| region.enabled && region.content.contains(PROJECT_CONTEXT_ROOT));
        let mut bound_sources = Vec::new();
        for binding in &definition.bindings {
            if variables.contains_key(&binding.variable)
                || (uses_project_context && binding.variable == PROJECT_CONTEXT_ROOT)
            {
                if sample_bindings {
                    continue;
                }
                return Err(AppError::InvalidArgument(format!(
                    "变量 {} 与创作资料绑定重名",
                    binding.variable
                )));
            }
            let document = if let Some(project_id) = project_id {
                a4n_db::content::binding_document(&tx, project_id, binding)
                    .await
                    .map_err(AppError::database)?
            } else {
                None
            };
            let Some(record) = document else {
                if binding.required {
                    return Err(AppError::InvalidArgument(format!(
                        "资料绑定 {} 缺少同项目来源 {}",
                        binding.variable, binding.producer
                    )));
                }
                continue;
            };
            bound_sources.push(a4n_domain::prompt::PromptBoundSource {
                variable: binding.variable.clone(),
                project_id: record.project_id,
                document_id: record.id,
                producer: record.document.schema.producer.clone(),
                field_id: binding.field_id.clone(),
                document_revision: record.revision,
                schema_revision: record.document.schema.revision.clone(),
            });
            let value = match &binding.field_id {
                Some(id) => record
                    .document
                    .field(id)
                    .map_err(AppError::InvalidArgument)?,
                None => record.document.data,
            };
            variables.insert(binding.variable.clone(), value);
        }
        drop(tx);
        let project = match project_id {
            Some(id) => Some(
                self.project_by_id(id)
                    .await?
                    .ok_or_else(|| AppError::NotFound(format!("项目不存在: {id}")))?,
            ),
            None => None,
        };
        if uses_project_context && let Some(project) = &project {
            variables.insert(
                PROJECT_CONTEXT_ROOT.into(),
                self.prompt_project_context_value(project).await?,
            );
        }
        let response = self
            .prompt_client()
            .render_resolved(prompt_service_request(
                context,
                project_id,
                project.as_ref().map(|p| p.root_project_id.unwrap_or(p.id)),
                PromptRenderResolvedPayload {
                    definition,
                    variables,
                },
            )?)
            .await
            .map_err(prompt_sidecar_error)?;
        let mut rendered = prompt_definition_response::<PromptRenderOutput>(response)?.definition;
        rendered.bound_sources = bound_sources;
        rendered.compiled_from = Some(name.into());
        Ok(rendered)
    }

    async fn validate_prompt_source_templates(
        &self,
        context: &PromptExecutionContext,
        project_id: Option<i64>,
        sources: HashMap<String, String>,
    ) -> Result<(), AppError> {
        if sources.is_empty() {
            return Ok(());
        }
        let root_project_id = match project_id {
            Some(id) => {
                let project = self
                    .project_by_id(id)
                    .await?
                    .ok_or_else(|| AppError::NotFound(format!("项目不存在: {id}")))?;
                Some(project.root_project_id.unwrap_or(project.id))
            }
            None => None,
        };
        let count = sources.len();
        let response = self
            .prompt_client()
            .validate_sources(prompt_service_request(
                context,
                project_id,
                root_project_id,
                PromptValidateSourcesPayload { sources },
            )?)
            .await
            .map_err(prompt_sidecar_error)?;
        if prompt_definition_response::<CountOutput>(response)?.count != count {
            return Err(AppError::InvalidState {
                current: "prompt_source_validation".into(),
                operation: "提示词模板校验回执数量不一致".into(),
            });
        }
        Ok(())
    }

    async fn prompt_configuration_sources_in(
        &self,
        context: &PromptExecutionContext,
        project_id: Option<i64>,
        tx: &a4n_db::DbTransaction,
    ) -> Result<HashMap<String, String>, AppError> {
        let mut sources: HashMap<_, _> = self
            .prompt_entries_for_execution(context)
            .await?
            .into_iter()
            .map(|entry| (entry.name, entry.content))
            .collect();
        if let Some(project_id) = project_id {
            let active_names = sources.keys().cloned().collect();
            for item in
                a4n_db::prompt_override::project_override_summaries(tx, project_id, &active_names)
                    .await
                    .map_err(|error| AppError::InvalidArgument(error.to_string()))?
            {
                sources.insert(item.prompt_name, item.content);
            }
        }
        Ok(sources)
    }

    async fn validate_prompt_configuration_updates(
        &self,
        context: &PromptExecutionContext,
        updates: &[(String, String)],
        project_id: Option<i64>,
        tx: &a4n_db::DbTransaction,
    ) -> Result<HashMap<String, String>, AppError> {
        let mut sources = self
            .prompt_configuration_sources_in(context, project_id, tx)
            .await?;
        for (name, content) in updates {
            if !sources.contains_key(name) {
                return Err(AppError::NotFound(format!("提示词不存在：{name}")));
            }
            sources.insert(name.clone(), content.clone());
        }
        if project_id.is_some() {
            self.validate_prompt_source_templates(
                context,
                project_id,
                updates.iter().cloned().collect(),
            )
            .await?;
        }
        validate_configuration_sources(&sources)?;
        if project_id.is_none() {
            let mut projects: HashMap<i64, Vec<(String, String)>> = HashMap::new();
            for item in a4n_db::prompt_override::project_override_hydration_plan(tx)
                .await
                .map_err(|error| AppError::InvalidArgument(error.to_string()))?
            {
                projects
                    .entry(item.identity.project_id)
                    .or_default()
                    .push((item.identity.name, item.content));
            }
            for (project_id, overrides) in projects {
                let mut project = sources.clone();
                project.extend(overrides);
                validate_configuration_sources(&project).map_err(|error| {
                    AppError::InvalidArgument(format!(
                        "项目 {project_id} 的提示词依赖失效：{error}"
                    ))
                })?;
            }
        }
        Ok(sources)
    }

    async fn build_prompt_preview(
        &self,
        context: &PromptExecutionContext,
        input: a4n_api_contract::prompt::PreviewPromptInput,
    ) -> Result<
        (
            a4n_api_contract::prompt::PromptPreview,
            Option<a4n_llm_provider_contract::ChatRequest>,
        ),
        AppError,
    > {
        self.prompt_entry_for_execution(context, &input.name)
            .await?;
        let definition = self
            .compile_prompt_definition(
                context,
                &format!("prompt:{}", input.name),
                &input.name,
                Some(input.definition),
                &input.variables,
                input.project_id,
                true,
            )
            .await?;
        let output_definitions = output_definitions(&input.name)?;
        if definition.request_kind != a4n_domain::prompt::PromptRequestKind::Chat {
            let content = a4n_prompt::definition::template_source(&definition);
            let estimated_input_tokens =
                a4n_llm_provider_contract::estimate_context_tokens(&content);
            return Ok((
                a4n_api_contract::prompt::PromptPreview {
                    request: serde_json::json!({"kind": definition.request_kind, "content":content, "parameters":definition.parameters}),
                    definition,
                    estimated_input_tokens,
                    output_definitions,
                },
                None,
            ));
        }
        let history_only = definition.messages.iter().any(|message| {
            matches!(
                message.source,
                a4n_domain::prompt::PromptMessageSource::History
            )
        }) && !definition.messages.iter().any(|message| {
            matches!(
                message.source,
                a4n_domain::prompt::PromptMessageSource::Input
            )
        });
        let (task_input, history) = if history_only {
            (
                String::new(),
                vec![a4n_llm_provider_contract::ChatMessage::user(input.input)],
            )
        } else {
            (input.input, Vec::new())
        };
        let mut request = a4n_llm_provider_contract::ChatRequest::from_prompt_definition(
            definition.clone(),
            task_input,
            history,
            None,
            None,
        )?;
        let selected = if let Some(name) = input.output_name {
            output_definitions
                .iter()
                .find(|definition| definition.name() == name)
                .ok_or_else(|| AppError::InvalidArgument(format!("当前任务没有输出定义：{name}")))?
        } else if output_definitions.len() == 1 {
            &output_definitions[0]
        } else {
            return Err(AppError::InvalidArgument(
                "请选择当前任务使用的输出格式".into(),
            ));
        };
        match selected {
            a4n_api_contract::prompt::PromptOutputDefinition::Json { name, schema } => {
                if name == "agent_json_compat" {
                    a4n_agent_runtime_contract::configure_agent_request(
                        &mut request,
                        a4n_domain::agent::AGENT_PROTOCOL_JSON_COMPAT,
                        Vec::new(),
                    )?;
                } else {
                    request = if schema["type"] == "array" {
                        request.with_prompt_output_contract(name, schema.clone())?
                    } else {
                        request.with_json_schema_response_format(name, schema.clone(), false)?
                    };
                }
            }
            a4n_api_contract::prompt::PromptOutputDefinition::Text { .. } => {}
            a4n_api_contract::prompt::PromptOutputDefinition::ToolCalls { .. } => {
                return Err(AppError::InvalidArgument(
                    "原生工具请求需要当前 Agent 的工具与权限上下文，请在 Agent 任务中查看实际请求"
                        .into(),
                ));
            }
        }
        let wire = serde_json::to_value(&request)?;
        let estimated_input_tokens =
            a4n_llm_provider_contract::estimate_context_tokens(&serde_json::to_string(&wire)?);
        Ok((
            a4n_api_contract::prompt::PromptPreview {
                definition,
                request: wire,
                estimated_input_tokens,
                output_definitions,
            },
            Some(request),
        ))
    }

    pub(crate) async fn update_many_prompt_records_validated(
        &self,
        context: &PromptExecutionContext,
        updates: Vec<(String, String)>,
        author: &str,
        overwrite: bool,
    ) -> Result<Vec<PromptEntry>, AppError> {
        let tx = a4n_db::prompt_override::configuration_transaction(&self.database, true)
            .await
            .map_err(AppError::database)?;
        let entries = self.prompt_entries_for_execution(context).await?;
        let applicable: Vec<_> = updates
            .iter()
            .filter(|(name, _)| {
                overwrite
                    || entries
                        .iter()
                        .find(|entry| entry.name == *name)
                        .is_none_or(|entry| !entry.is_modified)
            })
            .cloned()
            .collect();
        self.validate_prompt_configuration_updates(context, &applicable, None, &tx)
            .await?;
        let payload = PromptUpdateManyPayload {
            updates: updates
                .into_iter()
                .map(|(name, content)| PromptBatchUpdate { name, content })
                .collect(),
            author: author.to_string(),
            overwrite,
        };
        let response = self
            .prompt_client()
            .update_many(prompt_service_request(context, None, None, payload)?)
            .await
            .map_err(prompt_sidecar_error)?;
        let entries = prompt_response_payload(response)?;
        tx.commit().await.map_err(AppError::database)?;
        Ok(entries)
    }

    pub(crate) async fn load_default_prompt_records_validated(
        &self,
        context: &PromptExecutionContext,
    ) -> Result<usize, AppError> {
        let (existing_names_result, preflight_result) = futures::join!(
            self.active_prompt_names(context),
            self.preflight_project_override_keys_for_retired_cleanup(),
        );
        let existing_names = existing_names_result?;
        preflight_result?;
        let response = self
            .prompt_client()
            .load_defaults(prompt_service_request(
                context,
                None,
                None,
                PromptEmptyPayload::default(),
            )?)
            .await
            .map_err(prompt_sidecar_error)?;
        let loaded = prompt_response_payload::<CountOutput>(response)?.count;
        let active_names = self.active_prompt_names(context).await?;
        let retired_names = existing_names
            .difference(&active_names)
            .cloned()
            .collect::<HashSet<_>>();
        if !retired_names.is_empty()
            && let Err(error) = self
                .delete_project_overrides_for_prompt_names(&retired_names)
                .await
        {
            return Err(AppError::InvalidState {
                current: "prompt_defaults_reloaded".to_string(),
                operation: format!("清理退役提示词项目覆盖失败：{error}"),
            });
        }
        Ok(loaded)
    }

    pub(crate) async fn update_prompt_record_validated(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: UpdatePromptInput,
    ) -> Result<PromptEntrySummary, AppError> {
        let UpdatePromptInput {
            name,
            definition,
            expected_version,
        } = input;
        let content = a4n_prompt::definition::serialize_definition(&definition)
            .map_err(AppError::InvalidArgument)?;
        let author = self.auth_user_by_id(user_id).await?.username;
        let tx = a4n_db::prompt_override::configuration_transaction(&self.database, true)
            .await
            .map_err(AppError::database)?;
        self.validate_prompt_configuration_updates(
            context,
            &[(name.clone(), content.clone())],
            None,
            &tx,
        )
        .await?;
        let response = self
            .prompt_client()
            .update(prompt_service_request(
                context,
                None,
                None,
                PromptUpdatePayload {
                    name,
                    content,
                    author,
                    expected_version: Some(expected_version),
                },
            )?)
            .await
            .map_err(prompt_sidecar_error)?;
        let entry = prompt_response_payload::<PromptEntry>(response)?;
        tx.commit().await.map_err(AppError::database)?;
        prompt_entry_summary(
            &entry,
            self.prompt_default_definition_for_execution(context, &entry.name, false)
                .await?,
        )
    }

    pub(crate) async fn reset_prompt_record_validated(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: a4n_api_contract::prompt::ResetPromptInput,
    ) -> Result<PromptEntrySummary, AppError> {
        let definition = self
            .prompt_default_definition_for_execution(context, &input.name, false)
            .await?;
        self.update_prompt_record_validated(
            context,
            user_id,
            UpdatePromptInput {
                name: input.name,
                definition,
                expected_version: input.expected_version,
            },
        )
        .await
    }

    pub(crate) async fn prompt_version_history_validated(
        &self,
        context: &PromptExecutionContext,
        name: &str,
    ) -> Result<Vec<PromptVersionSummary>, AppError> {
        let response = self
            .prompt_client()
            .version_history(prompt_service_request(
                context,
                None,
                None,
                PromptNamePayload {
                    name: name.to_string(),
                },
            )?)
            .await
            .map_err(prompt_sidecar_error)?;
        Ok(
            prompt_response_payload::<PromptVersionHistoryOutput>(response)?
                .versions
                .into_iter()
                .map(|version| PromptVersionSummary {
                    version: version.version,
                    timestamp: version.timestamp.and_utc().to_rfc3339(),
                    author: version.author,
                    message: version.message,
                })
                .collect(),
        )
    }

    pub(crate) async fn render_prompt_record_validated(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: RenderInput,
    ) -> Result<String, AppError> {
        let RenderInput {
            template_name,
            variables,
            project_id,
        } = input;
        if let Some(project_id) = project_id {
            self.verify_project_permission(project_id, user_id, ProjectAccessRole::Editor)
                .await?;
        }
        self.render_prompt_record_template_validated(context, &template_name, variables, project_id)
            .await
    }

    pub(crate) async fn render_prompt_record_template_validated(
        &self,
        context: &PromptExecutionContext,
        template_name: &str,
        variables: HashMap<String, Value>,
        project_id: Option<i64>,
    ) -> Result<String, AppError> {
        let call_key = self.prompt_default_assembly_call_key(template_name);
        self.render_prompt_for_call_validated(
            context,
            &call_key,
            template_name,
            &variables,
            project_id,
        )
        .await
    }

    pub(crate) async fn render_prompt_record_ab_validated(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: RenderInput,
    ) -> Result<AbRenderResult, AppError> {
        let RenderInput {
            template_name,
            variables,
            project_id,
        } = input;
        if let Some(project_id) = project_id {
            self.verify_project_permission(project_id, user_id, ProjectAccessRole::Editor)
                .await?;
        }
        let call_key = self.prompt_default_assembly_call_key(&template_name);
        let current = self
            .compile_prompt_definition(
                context,
                &call_key,
                &template_name,
                None,
                &variables,
                project_id,
                false,
            )
            .await?;
        let original = self
            .compile_prompt_definition(
                context,
                &call_key,
                &template_name,
                Some(
                    self.prompt_default_definition_for_execution(context, &template_name, true)
                        .await?,
                ),
                &variables,
                project_id,
                false,
            )
            .await?;
        Ok(AbRenderResult {
            current: a4n_prompt::definition::template_source(&current),
            original: a4n_prompt::definition::template_source(&original),
        })
    }

    pub(crate) async fn set_prompt_project_override_validated(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: SetOverrideInput,
    ) -> Result<(), AppError> {
        self.verify_project_permission(input.project_id, user_id, ProjectAccessRole::Editor)
            .await?;
        let identity = normalize_project_override_identity(input.project_id, &input.name)
            .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
        let content = a4n_prompt::definition::serialize_definition(&input.definition)
            .map_err(AppError::InvalidArgument)?;
        let tx = a4n_db::prompt_override::configuration_transaction(&self.database, true)
            .await
            .map_err(AppError::database)?;
        let mut sources = self
            .validate_prompt_configuration_updates(
                context,
                &[(identity.name.clone(), content.clone())],
                Some(identity.project_id),
                &tx,
            )
            .await?;
        let previous =
            a4n_db::prompt_override::load_project_override_persisted_content(&tx, &identity)
                .await
                .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
        let previous_content = if let Some(previous) = &previous {
            previous.clone()
        } else {
            self.prompt_entry_for_execution(context, &identity.name)
                .await?
                .content
        };
        let after_snapshot = a4n_prompt::definition::serialize_definition(
            &a4n_prompt::definition::resolve_definition_sources(&identity.name, None, &sources)?,
        )
        .map_err(AppError::InvalidArgument)?;
        sources.insert(identity.name.clone(), previous_content);
        let before_snapshot = a4n_prompt::definition::serialize_definition(
            &a4n_prompt::definition::resolve_definition_sources(&identity.name, None, &sources)?,
        )
        .map_err(AppError::InvalidArgument)?;
        a4n_db::prompt_override::compare_and_set_project_override(
            &tx,
            &identity,
            Some(&content),
            input.expected_version.as_deref(),
        )
        .await
        .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
        for (content, is_override) in [
            (before_snapshot.as_str(), previous.is_some()),
            (after_snapshot.as_str(), true),
        ] {
            a4n_db::prompt_override::save_project_revision(
                &tx,
                a4n_db::prompt_override::ProjectPromptRevisionInput {
                    identity: &identity,
                    author_user_id: user_id,
                    content,
                    is_override,
                },
            )
            .await
            .map_err(AppError::database)?;
        }
        tx.commit().await.map_err(AppError::database)
    }

    pub(crate) async fn remove_prompt_project_override_validated(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: RemoveOverrideInput,
    ) -> Result<(), AppError> {
        self.verify_project_permission(input.project_id, user_id, ProjectAccessRole::Editor)
            .await?;
        let identity = normalize_project_override_identity(input.project_id, &input.name)
            .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
        let tx = a4n_db::prompt_override::configuration_transaction(&self.database, true)
            .await
            .map_err(AppError::database)?;
        let global = self
            .prompt_entry_for_execution(context, &identity.name)
            .await?;
        let mut sources = self
            .validate_prompt_configuration_updates(
                context,
                &[(identity.name.clone(), global.content.clone())],
                Some(identity.project_id),
                &tx,
            )
            .await?;
        let previous =
            a4n_db::prompt_override::load_project_override_persisted_content(&tx, &identity)
                .await
                .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
        let after_snapshot = a4n_prompt::definition::serialize_definition(
            &a4n_prompt::definition::resolve_definition_sources(&identity.name, None, &sources)?,
        )
        .map_err(AppError::InvalidArgument)?;
        if let Some(previous) = &previous {
            sources.insert(identity.name.clone(), previous.clone());
        }
        let before_snapshot = a4n_prompt::definition::serialize_definition(
            &a4n_prompt::definition::resolve_definition_sources(&identity.name, None, &sources)?,
        )
        .map_err(AppError::InvalidArgument)?;
        a4n_db::prompt_override::compare_and_set_project_override(
            &tx,
            &identity,
            None,
            input.expected_version.as_deref(),
        )
        .await
        .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
        for (content, is_override) in [
            (before_snapshot.as_str(), previous.is_some()),
            (after_snapshot.as_str(), false),
        ] {
            a4n_db::prompt_override::save_project_revision(
                &tx,
                a4n_db::prompt_override::ProjectPromptRevisionInput {
                    identity: &identity,
                    author_user_id: user_id,
                    content,
                    is_override,
                },
            )
            .await
            .map_err(AppError::database)?;
        }
        tx.commit().await.map_err(AppError::database)
    }

    pub(crate) async fn list_prompt_project_overrides_validated(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        project_id: i64,
    ) -> Result<Vec<ProjectPromptOverrideSummary>, AppError> {
        self.verify_project_permission(project_id, user_id, ProjectAccessRole::Editor)
            .await?;
        let active_names = self.active_prompt_names(context).await?;
        Ok(self
            .project_override_summaries(project_id, &active_names)
            .await?
            .into_iter()
            .map(|item| {
                Ok(ProjectPromptOverrideSummary {
                    prompt_name: item.prompt_name,
                    updated_at: item.updated_at,
                    definition: a4n_prompt::definition::parse_definition(&item.content)
                        .map_err(AppError::InvalidArgument)?,
                    version: a4n_domain::source_text_hash(&item.content),
                })
            })
            .collect::<Result<Vec<_>, AppError>>()?)
    }

    pub(crate) async fn prompt_version_diff_validated(
        &self,
        context: &PromptExecutionContext,
        input: VersionDiffInput,
    ) -> Result<String, AppError> {
        let response = self
            .prompt_client()
            .diff(prompt_service_request(
                context,
                None,
                None,
                PromptVersionDiffPayload {
                    name: input.name,
                    version_a: input.version_a,
                    version_b: input.version_b,
                },
            )?)
            .await
            .map_err(prompt_sidecar_error)?;
        Ok(prompt_response_payload::<PromptVersionDiffOutput>(response)?.diff)
    }

    pub(crate) async fn validate_prompt_variables_validated(
        &self,
        context: &PromptExecutionContext,
        input: ValidateVarsInput,
    ) -> Result<Vec<String>, AppError> {
        let response = self
            .prompt_client()
            .validate(prompt_service_request(
                context,
                None,
                None,
                PromptValidatePayload {
                    template_name: input.template_name,
                    variables: input.variables,
                },
            )?)
            .await
            .map_err(prompt_sidecar_error)?;
        Ok(prompt_response_payload::<PromptValidateOutput>(response)?.missing)
    }

    pub(crate) async fn list_prompt_categories_validated(
        &self,
        context: &PromptExecutionContext,
    ) -> Result<Vec<CategoryInfo>, AppError> {
        let response = self
            .prompt_client()
            .categories(prompt_service_request(
                context,
                None,
                None,
                PromptEmptyPayload::default(),
            )?)
            .await
            .map_err(prompt_sidecar_error)?;
        let categories = prompt_response_payload::<Vec<PromptCategory>>(response)?;
        Ok(categories
            .into_iter()
            .map(|category| CategoryInfo {
                key: category.key,
                label: category.label,
                order: category.order,
                description: category.description,
            })
            .collect())
    }

    async fn prompt_descriptions_for_execution(
        &self,
        context: &PromptExecutionContext,
        names: &[String],
        resolve_imports: bool,
    ) -> Result<HashMap<String, PromptDescription>, AppError> {
        let response = self
            .prompt_client()
            .describe(prompt_service_request(
                context,
                None,
                None,
                PromptDescriptionsPayload {
                    names: names.to_vec(),
                    resolve_imports,
                },
            )?)
            .await
            .map_err(prompt_sidecar_error)?;
        let output = prompt_response_payload::<PromptDescriptionsOutput>(response)?;
        if output.prompts.len() != names.len()
            || names.iter().any(|name| !output.prompts.contains_key(name))
        {
            return Err(AppError::InvalidState {
                current: "prompt_description_contract".into(),
                operation: "提示词元数据回执与请求名称不一致".into(),
            });
        }
        Ok(output.prompts)
    }

    async fn prompt_default_definition_for_execution(
        &self,
        context: &PromptExecutionContext,
        name: &str,
        resolve_imports: bool,
    ) -> Result<a4n_domain::prompt::PromptDefinition, AppError> {
        let mut descriptions = self
            .prompt_descriptions_for_execution(context, &[name.to_string()], resolve_imports)
            .await?;
        Ok(descriptions
            .remove(name)
            .ok_or_else(|| AppError::InvalidArgument(format!("提示词元数据缺少 {name}")))?
            .default_definition)
    }

    async fn prompt_entries_for_execution(
        &self,
        context: &PromptExecutionContext,
    ) -> Result<Vec<PromptEntry>, AppError> {
        let response = self
            .prompt_client()
            .list(prompt_service_request(
                context,
                None,
                None,
                PromptEmptyPayload::default(),
            )?)
            .await
            .map_err(prompt_sidecar_error)?;
        Ok(prompt_response_payload::<PromptListOutput>(response)?.prompts)
    }

    async fn prompt_entry_for_execution(
        &self,
        context: &PromptExecutionContext,
        name: &str,
    ) -> Result<PromptEntry, AppError> {
        let response = self
            .prompt_client()
            .get(prompt_service_request(
                context,
                None,
                None,
                PromptNamePayload {
                    name: name.to_string(),
                },
            )?)
            .await
            .map_err(prompt_sidecar_error)?;
        prompt_response_payload(response)
    }

    async fn active_prompt_names(
        &self,
        context: &PromptExecutionContext,
    ) -> Result<HashSet<String>, AppError> {
        Ok(self
            .prompt_entries_for_execution(context)
            .await?
            .into_iter()
            .map(|entry| entry.name)
            .collect())
    }
}

#[async_trait]
impl PromptReadApplicationPort for OrchestratorContext {
    async fn project_history(
        &self,
        user_id: i64,
        input: a4n_api_contract::prompt::ProjectPromptHistoryInput,
    ) -> Result<Vec<a4n_api_contract::prompt::ProjectPromptRevisionSummary>, AppError> {
        self.verify_project_permission(input.project_id, user_id, ProjectAccessRole::Viewer)
            .await?;
        let identity = normalize_project_override_identity(input.project_id, &input.name)
            .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
        a4n_db::prompt_override::project_revision_history(self.database.executor(), &identity)
            .await
            .map_err(AppError::database)?
            .into_iter()
            .map(|row| {
                Ok(a4n_api_contract::prompt::ProjectPromptRevisionSummary {
                    id: row.id,
                    definition: a4n_prompt::definition::parse_definition(&row.source)
                        .map_err(AppError::InvalidArgument)?,
                    is_override: row.is_override,
                    author: row.author,
                    timestamp: row.timestamp,
                })
            })
            .collect()
    }
    async fn content_documents(
        &self,
        user_id: i64,
        input: a4n_api_contract::prompt::ListContentDocumentsInput,
    ) -> Result<Vec<a4n_domain::content::ContentDocumentSummary>, AppError> {
        self.list_content_documents_validated(user_id, input).await
    }

    async fn content_document(
        &self,
        user_id: i64,
        input: a4n_api_contract::prompt::ReadContentDocumentInput,
    ) -> Result<a4n_domain::content::ContentDocumentRecord, AppError> {
        self.read_content_document_validated(user_id, input).await
    }

    async fn trial_history(
        &self,
        user_id: i64,
        name: &str,
    ) -> Result<Vec<a4n_api_contract::prompt::PromptTrialResult>, AppError> {
        a4n_domain::prompt::validate_key(name, "提示词名称").map_err(AppError::InvalidArgument)?;
        a4n_db::prompt_trial::trial_history(self.database.executor(), user_id, name)
            .await
            .map_err(AppError::database)?
            .into_iter()
            .map(|value| serde_json::from_value(value).map_err(AppError::Serialization))
            .collect()
    }

    async fn preview_request(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: a4n_api_contract::prompt::PreviewPromptInput,
    ) -> Result<a4n_api_contract::prompt::PromptPreview, AppError> {
        if let Some(project_id) = input.project_id {
            self.verify_project_permission(project_id, user_id, ProjectAccessRole::Editor)
                .await?;
        }
        self.build_prompt_preview(context, input)
            .await
            .map(|(preview, _)| preview)
    }

    async fn render_request_definition(
        &self,
        context: &PromptExecutionContext,
        call_key: &str,
        template_name: &str,
        variables: HashMap<String, Value>,
        project_id: Option<i64>,
    ) -> Result<a4n_domain::prompt::PromptDefinition, AppError> {
        self.render_request_definition_validated(
            context,
            call_key,
            template_name,
            &variables,
            project_id,
        )
        .await
    }

    async fn list_records(
        &self,
        context: &PromptExecutionContext,
    ) -> Result<Vec<PromptEntrySummary>, AppError> {
        self.list_prompt_records_validated(context).await
    }

    async fn version_history(
        &self,
        context: &PromptExecutionContext,
        name: &str,
    ) -> Result<Vec<PromptVersionSummary>, AppError> {
        self.prompt_version_history_validated(context, name).await
    }

    async fn render_record(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: RenderInput,
    ) -> Result<String, AppError> {
        self.render_prompt_record_validated(context, user_id, input)
            .await
    }

    async fn render_template(
        &self,
        context: &PromptExecutionContext,
        template_name: &str,
        variables: HashMap<String, Value>,
        project_id: Option<i64>,
    ) -> Result<String, AppError> {
        let call_key = self.prompt_default_assembly_call_key(template_name);
        self.render_prompt_for_call_validated(
            context,
            &call_key,
            template_name,
            &variables,
            project_id,
        )
        .await
    }

    async fn render_template_for_call(
        &self,
        context: &PromptExecutionContext,
        call_key: &str,
        template_name: &str,
        variables: HashMap<String, Value>,
        project_id: Option<i64>,
    ) -> Result<String, AppError> {
        self.render_prompt_for_call_validated(
            context,
            call_key,
            template_name,
            &variables,
            project_id,
        )
        .await
    }

    async fn render_ab(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: RenderInput,
    ) -> Result<AbRenderResult, AppError> {
        self.render_prompt_record_ab_validated(context, user_id, input)
            .await
    }

    async fn list_project_overrides(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        project_id: i64,
    ) -> Result<Vec<ProjectPromptOverrideSummary>, AppError> {
        self.list_prompt_project_overrides_validated(context, user_id, project_id)
            .await
    }

    async fn version_diff(
        &self,
        context: &PromptExecutionContext,
        input: VersionDiffInput,
    ) -> Result<String, AppError> {
        self.prompt_version_diff_validated(context, input).await
    }

    async fn validate_variables(
        &self,
        context: &PromptExecutionContext,
        input: ValidateVarsInput,
    ) -> Result<Vec<String>, AppError> {
        self.validate_prompt_variables_validated(context, input)
            .await
    }

    async fn list_categories(
        &self,
        context: &PromptExecutionContext,
    ) -> Result<Vec<CategoryInfo>, AppError> {
        self.list_prompt_categories_validated(context).await
    }

    async fn runtime_entry(
        &self,
        context: &PromptExecutionContext,
        name: &str,
    ) -> Result<PromptEntry, AppError> {
        self.prompt_runtime_entry_validated(context, name).await
    }

    async fn runtime_entries(
        &self,
        context: &PromptExecutionContext,
    ) -> Result<Vec<PromptEntry>, AppError> {
        self.prompt_runtime_entries_validated(context).await
    }
}

#[async_trait]
impl PromptMutationApplicationPort for OrchestratorContext {
    async fn recover_interrupted_trials(&self) -> Result<(), AppError> {
        a4n_db::prompt_trial::recover_interrupted_trials(self.database.executor())
            .await
            .map_err(AppError::database)
    }
    async fn save_content_document(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: a4n_api_contract::prompt::SaveContentDocumentInput,
    ) -> Result<a4n_domain::content::ContentDocumentRecord, AppError> {
        self.save_content_document_validated(context, user_id, input)
            .await
    }

    async fn run_trial(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: a4n_api_contract::prompt::RunPromptTrialInput,
    ) -> Result<a4n_api_contract::prompt::PromptTrialResult, AppError> {
        use a4n_api_contract::prompt::PromptTrialResult;
        let project_id = input.preview.project_id;
        if let Some(project_id) = project_id {
            self.verify_project_permission(project_id, user_id, ProjectAccessRole::Editor)
                .await?;
        }
        let fingerprint =
            a4n_db::workflow::llm_call_checkpoint_fingerprint_sha256(&serde_json::json!({
                "preview":input.preview,"runtime":context.runtime_config_snapshot(),
            }))
            .map_err(|error| AppError::InvalidArgument(error.to_string()))?;
        match a4n_db::prompt_trial::admit_trial(
            self.database.executor(),
            user_id,
            &input.trial_id,
            &fingerprint,
            &input.preview.name,
            serde_json::to_value(&input.preview)?,
        )
        .await
        .map_err(AppError::database)?
        {
            a4n_db::prompt_trial::TrialAdmission::Existing {
                status,
                result: Some(value),
            } => {
                let result: PromptTrialResult = serde_json::from_value(value)?;
                if result.status != status {
                    return Err(AppError::InvalidArgument("试跑结果与保存状态不一致".into()));
                }
                return Ok(result);
            }
            a4n_db::prompt_trial::TrialAdmission::Existing {
                status,
                result: None,
            } => {
                return Ok(PromptTrialResult {
                    trial_id: input.trial_id,
                    status,
                    preview: None,
                    response: None,
                    usage: None,
                    validation_error: None,
                    error: None,
                });
            }
            a4n_db::prompt_trial::TrialAdmission::Start => {}
        }
        let mut result = PromptTrialResult {
            trial_id: input.trial_id.clone(),
            status: "failed".into(),
            preview: None,
            response: None,
            usage: None,
            validation_error: None,
            error: None,
        };
        let execution: Result<(), AppError> = async {
            let (preview, request) = self.build_prompt_preview(context, input.preview).await?;
            result.preview = Some(preview);
            let mut request = request.ok_or_else(|| {
                AppError::InvalidArgument(
                    "此处试跑仅接受文字聊天请求；共享组件和媒体内容可使用预览".into(),
                )
            })?;
            request = request.with_trace_context(a4n_llm_provider_contract::LlmTraceContext {
                project_id,
                root_project_id: None,
                workflow: "prompt_trial".into(),
                step_key: input.trial_id.clone(),
                call_key: Some(input.trial_id.clone()),
                generation_run_id: None,
                workflow_run_id: None,
                input_fingerprint_sha256: Some(fingerprint),
                context_plan_json: None,
                context_pack_refs_json: None,
            });
            let mut pending = result.clone();
            pending.status = "running".into();
            a4n_db::prompt_trial::record_request(
                self.database.executor(),
                user_id,
                &input.trial_id,
                request.snapshot_value()?,
                serde_json::to_value(pending)?,
            )
            .await
            .map_err(AppError::database)?;
            let response = self.stream_complete_llm(request.clone()).await?;
            result.response = Some(response.message.content.clone());
            result.usage = response
                .usage
                .as_ref()
                .map(serde_json::to_value)
                .transpose()?;
            result.validation_error = if response
                .message
                .tool_calls
                .as_ref()
                .is_some_and(|calls| !calls.is_empty())
            {
                Some("文字试跑返回了工具调用，尚未得到正文结果".into())
            } else if let Err(error) =
                a4n_llm_provider_contract::validate_finish_reason(response.finish_reason.as_deref())
            {
                Some(error.to_string())
            } else {
                request
                    .output_validator()
                    .and_then(|validator| {
                        if let Some(validator) = validator {
                            let value = a4n_domain::json_contract::parse_strict_json_value(
                                &response.message.content,
                            )?;
                            validator
                                .validate(&value)
                                .map_err(AppError::InvalidArgument)?;
                            request.project_output(&value)?;
                        }
                        Ok(())
                    })
                    .err()
                    .map(|error| error.to_string())
            };
            result.status = "completed".into();
            Ok(())
        }
        .await;
        if let Err(error) = execution {
            result.error = Some(error.to_string());
        }
        a4n_db::prompt_trial::finish_trial(
            self.database.executor(),
            user_id,
            &input.trial_id,
            &result.status,
            serde_json::to_value(&result)?,
        )
        .await
        .map_err(AppError::database)?;
        Ok(result)
    }

    async fn load_defaults(&self, context: &PromptExecutionContext) -> Result<usize, AppError> {
        self.load_default_prompt_records_validated(context).await
    }

    async fn update_record(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: UpdatePromptInput,
    ) -> Result<PromptEntrySummary, AppError> {
        self.update_prompt_record_validated(context, user_id, input)
            .await
    }

    async fn reset_record(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: a4n_api_contract::prompt::ResetPromptInput,
    ) -> Result<PromptEntrySummary, AppError> {
        self.reset_prompt_record_validated(context, user_id, input)
            .await
    }

    async fn set_project_override(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: SetOverrideInput,
    ) -> Result<(), AppError> {
        self.set_prompt_project_override_validated(context, user_id, input)
            .await
    }

    async fn remove_project_override(
        &self,
        context: &PromptExecutionContext,
        user_id: i64,
        input: RemoveOverrideInput,
    ) -> Result<(), AppError> {
        self.remove_prompt_project_override_validated(context, user_id, input)
            .await
    }

    async fn update_many_runtime(
        &self,
        context: &PromptExecutionContext,
        updates: Vec<(String, String)>,
        author: &str,
        overwrite: bool,
    ) -> Result<Vec<PromptEntry>, AppError> {
        self.update_many_prompt_records_validated(context, updates, author, overwrite)
            .await
    }

    async fn validate_runtime_sources(
        &self,
        context: &PromptExecutionContext,
        sources: HashMap<String, String>,
    ) -> Result<(), AppError> {
        self.validate_prompt_source_templates(context, None, sources)
            .await
    }
}

fn prompt_service_request<T>(
    context: &PromptExecutionContext,
    project_id: Option<i64>,
    root_project_id: Option<i64>,
    payload: T,
) -> Result<ServiceRequest<T>, AppError> {
    match (project_id, root_project_id) {
        (None, None) | (Some(_), Some(_)) => {}
        (Some(project_id), None) => {
            return Err(AppError::InvalidState {
                current: "prompt_sidecar_scope".to_string(),
                operation: format!("项目请求缺少 root_project_id：project_id={project_id}"),
            });
        }
        (None, Some(root_project_id)) => {
            return Err(AppError::InvalidState {
                current: "prompt_sidecar_scope".to_string(),
                operation: format!("全局请求不能单独携带 root_project_id={root_project_id}"),
            });
        }
    }
    let request_id = Uuid::new_v4().to_string();
    let mut request = ServiceRequestContext::deny_all(
        request_id.clone(),
        TraceContext {
            trace_id: request_id,
            parent_span_id: None,
        },
    );
    request.user_id = context.user_id();
    request.project_id = project_id;
    request.root_project_id = root_project_id;
    request.runtime_config_snapshot = context.runtime_config_snapshot().cloned();
    request
        .with_payload(PROMPT_RENDER_CAPABILITY_VERSION, payload)
        .map_err(prompt_sidecar_error)
}

fn prompt_response_payload<T>(response: ServiceResponse<T>) -> Result<T, AppError> {
    sidecar_response_payload(response, "prompt").map_err(prompt_sidecar_error)
}

fn prompt_definition_response<T>(response: ServiceResponse<T>) -> Result<T, AppError> {
    sidecar_response_payload(response, "prompt").map_err(|error| {
        if error.code == a4n_service_protocol::ServiceErrorCode::ConfigurationError {
            AppError::InvalidArgument(error.message)
        } else {
            prompt_sidecar_error(error)
        }
    })
}

fn prompt_sidecar_error(error: a4n_service_protocol::ServiceError) -> AppError {
    AppError::ConfigError(error.message)
}

fn prompt_entry_summary(
    entry: &PromptEntry,
    default_definition: a4n_domain::prompt::PromptDefinition,
) -> Result<PromptEntrySummary, AppError> {
    let definition = a4n_prompt::definition::parse_definition(&entry.content)
        .map_err(AppError::InvalidArgument)?;
    Ok(PromptEntrySummary {
        name: entry.name.clone(),
        title: entry.title.clone(),
        description: entry.description.clone(),
        tags: entry.tags.clone(),
        category: entry.category.clone(),
        dependencies: entry.dependencies.clone(),
        is_modified: entry.is_modified,
        version: entry.version.clone(),
        used_by: entry.used_by.clone(),
        path: entry.path.clone(),
        definition,
        default_definition,
        output_definitions: output_definitions(&entry.name)?,
    })
}

fn validate_configuration_sources(sources: &HashMap<String, String>) -> Result<(), AppError> {
    a4n_prompt::definition::validate_definition_sources(sources)?;
    let mut fields = HashMap::new();
    for name in sources.keys() {
        let definition = a4n_prompt::definition::resolve_definition_sources(name, None, sources)?;
        output_definitions::validate_output_configuration(name, &definition)?;
        for binding in definition
            .bindings
            .iter()
            .filter(|binding| binding.document_id.is_none())
        {
            let source = sources.get(&binding.producer).ok_or_else(|| {
                AppError::InvalidArgument(format!(
                    "提示词 {name} 的资料来源不存在：{}",
                    binding.producer
                ))
            })?;
            if let Some(id) = &binding.field_id {
                if !fields.contains_key(&binding.producer) {
                    let producer = a4n_prompt::definition::parse_definition(source)
                        .map_err(AppError::InvalidArgument)?;
                    let schema = if let Some(contract) = producer.output_contract {
                        contract.schema
                    } else {
                        output_definitions(&binding.producer)?
                            .into_iter()
                            .next()
                            .and_then(|output| output.schema().cloned())
                            .unwrap_or(json!({"type":"string"}))
                    };
                    fields.insert(
                        binding.producer.clone(),
                        a4n_domain::content::ContentSchemaDefinition::new(schema)
                            .map_err(AppError::InvalidArgument)?
                            .field_ids()
                            .map_err(AppError::InvalidArgument)?,
                    );
                }
                if !fields[&binding.producer].contains(id) {
                    return Err(AppError::InvalidArgument(format!(
                        "提示词 {name} 的资料绑定 {} 引用了来源 {} 中不存在的字段 {id}，请先调整消费者",
                        binding.variable, binding.producer
                    )));
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    mod compilation;

    use super::*;
    use a4n_service_protocol::{SecretForwardingPolicy, ServiceStatus};

    #[test]
    fn prompt_request_rejects_incomplete_project_scope() {
        let context = PromptExecutionContext::new(Some(7), None);
        assert!(
            prompt_service_request(&context, Some(42), None, PromptEmptyPayload::default())
                .unwrap_err()
                .to_string()
                .contains("缺少 root_project_id")
        );
        let request = prompt_service_request(
            &context,
            Some(42),
            Some(3),
            PromptNamePayload {
                name: "writing".to_string(),
            },
        )
        .unwrap();
        assert_eq!(request.project_id, Some(42));
        assert_eq!(request.root_project_id, Some(3));
        assert_eq!(request.secret_policy, SecretForwardingPolicy::deny_all());
    }

    #[test]
    fn prompt_response_rejects_inconsistent_status_payload_pairs() {
        let response = ServiceResponse {
            status: ServiceStatus::Ok,
            trace_id: Some("trace-1".to_string()),
            usage: None,
            artifact_refs: Vec::new(),
            payload: Some("payload".to_string()),
            error: Some(a4n_service_protocol::ServiceError::non_retryable(
                a4n_service_protocol::ServiceErrorCode::Internal,
                "unexpected",
            )),
        };
        assert!(
            prompt_response_payload(response)
                .unwrap_err()
                .to_string()
                .contains("同时携带 error")
        );
    }
}
