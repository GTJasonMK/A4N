use a4n_api_contract::prompt::PromptOutputDefinition;
use a4n_domain::{json_contract::typed_output_schema, project::*};
use a4n_error::AppError;
use serde_json::Value;

pub(super) fn validate_output_configuration(
    name: &str,
    definition: &a4n_domain::prompt::PromptDefinition,
) -> Result<(), AppError> {
    if definition.output_contract.is_some()
        && !output_definitions(name)?
            .iter()
            .all(|output| matches!(output, PromptOutputDefinition::Json { .. }))
    {
        return Err(AppError::InvalidArgument(
            "纯文本输出与 Agent 工具协议不能配置 JSON 字段映射".into(),
        ));
    }
    Ok(())
}

// Reuse the execution owners' schemas; this is presentation routing, not another contract.
pub(super) fn output_definitions(name: &str) -> Result<Vec<PromptOutputDefinition>, AppError> {
    let definition = |name: &str, schema: Value| PromptOutputDefinition::Json {
        name: name.into(),
        schema,
    };
    if let Some(schema) = crate::character::prompt_output_schema(name)? {
        return Ok(vec![definition(name, schema)]);
    }
    if let Some(schema) = crate::scene_profile::prompt_output_schema(name)?
        .or_else(|| crate::optimize::prompt_output_schema(name))
    {
        return Ok(vec![definition(name, schema)]);
    }
    if let Some((_, shape)) = [
        ("blueprint_story_core", BLUEPRINT_STORY_CORE_SHAPE),
        ("blueprint_world", BLUEPRINT_WORLD_SHAPE),
        ("blueprint_characters", BLUEPRINT_CHARACTERS_SHAPE),
        ("blueprint_relationships", BLUEPRINT_RELATIONSHIPS_SHAPE),
    ]
    .into_iter()
    .find(|(stage_name, _)| *stage_name == name)
    {
        return Ok(vec![definition(
            name,
            a4n_domain::json_contract::json_schema_from_output_shape(&serde_json::from_str(shape)?)
                .map_err(AppError::ConfigError)?,
        )]);
    }
    let schema = match name {
        "agent_method" => {
            return Ok(vec![
                definition(
                    "agent_json_compat",
                    a4n_agent_runtime_contract::agent_json_compat_output_schema(),
                ),
                PromptOutputDefinition::ToolCalls {
                    name: "native_tools".into(),
                },
            ]);
        }
        "writing"
        | "chapter_scene_generation"
        | "character_analysis"
        | "character_portrait_generation"
        | "director_segment_prompt"
        | "canvas_text_transform"
        | "canvas_text_asset_draft"
        | "image_analysis" => {
            return Ok(vec![PromptOutputDefinition::Text { name: name.into() }]);
        }
        "inspiration" => a4n_domain::inspiration::inspiration_output_schema(),
        "object_discovery" => crate::object_discovery::object_discovery_output_schema()?,
        "manga_prompt_optimization" => crate::manga::manga_prompt_optimization_output_schema(),
        "chapter_video_prompt_optimization" => {
            a4n_video_host_contract::prompt_optimization::video_prompt_optimization_output_schema()
        }
        "agent_context_summary" => a4n_agent_runtime_contract::AgentContextSummary::output_schema(),
        "part_outline_single" => a4n_domain::chapter::part_outline_output_schema(),
        "outline" => a4n_domain::chapter::chapter_outline_output_schema(None),
        "blueprint_optimization" => blueprint_refinement_output_schema(),
        "chapter_fact_extraction"
        | "chapter_summary_synthesis"
        | "chapter_character_state"
        | "chapter_foreshadowing_events" => {
            a4n_chapter_analysis::chapter_analysis_output_schema(name)
                .map_err(AppError::ConfigError)?
        }
        "project_fact_consolidation" => {
            typed_output_schema::<a4n_domain::fact_feedback::FactConsolidationOutput>()
        }
        "chapter_media_adaptation_plan" => {
            typed_output_schema::<a4n_domain::media_authoring::AdaptationPlanV1>()
        }
        "chapter_video_segment_plan"
        | "chapter_video_frame_prompts"
        | "chapter_video_first_frame_prompts"
        | "chapter_video_storyboard_prompts"
        | "chapter_video_chat_prompt"
        | "chapter_video_inserted_segment"
        | "chapter_video_prompt"
        | "chapter_video_first_frame_video_prompt"
        | "chapter_video_storyboard_video_prompt" => crate::video::prompt_output_schema(name)?,
        "chapter_screenplay_layout_unit"
        | "chapter_screenplay_unit_adaptation"
        | "chapter_shooting_design_unit" => crate::shooting_script::prompt_output_schema(name)?,
        "galgame_script_adaptation"
        | "galgame_character_staging"
        | "galgame_visual_planning"
        | "galgame_branch_design" => crate::galgame::galgame_output_schema(name)?,
        "manga_preprocessing_facts"
        | "manga_preprocessing_speech"
        | "manga_preprocessing_visuals"
        | "manga_preprocessing_synthesis"
        | "manga_page_outline"
        | "manga_page_content"
        | "manga_page_adaptation_plan"
        | "manga_page_storyboard"
        | "manga_page_reference_discovery"
        | "manga_page_drawing_prompt" => crate::manga::prompt_output_schema(name)?,
        "reverse_blueprint" => crate::import_reverse::prompt_output_schema(
            a4n_api_contract::import_reverse::ReverseEngineeringTarget::Blueprint,
        ),
        "reverse_outline" => crate::import_reverse::prompt_output_schema(
            a4n_api_contract::import_reverse::ReverseEngineeringTarget::Outline,
        ),
        "reverse_part_outline" => crate::import_reverse::prompt_output_schema(
            a4n_api_contract::import_reverse::ReverseEngineeringTarget::PartOutline,
        ),
        "inspiration_project_context_guard"
        | "blueprint"
        | "blueprint_stage_system"
        | "blueprint_optimization_user"
        | "blueprint_stage_user"
        | "chapter_analysis_session"
        | "scene_profile_sync_session"
        | "manga_prompt_optimization_user"
        | "character_sync_session"
        | "character_portrait_generation_user"
        | "video_prompt_session"
        | "chapter_video_user_request"
        | "chapter_video_prompt_optimization_user"
        | "chapter_video_builder_rules"
        | "galgame_pipeline_session"
        | "video_generation_request"
        | "director_point_image"
        | "chapter_video_provider_prompt"
        | "chapter_video_first_frame_provider_prompt"
        | "galgame_background_image_prompt"
        | "galgame_event_cg_prompt" => return Ok(Vec::new()),
        _ => {
            return Err(AppError::ConfigError(format!(
                "提示词 {name} 未登记输出格式"
            )));
        }
    };
    Ok(vec![definition(name, schema)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn definitions_use_executable_contracts_including_each_blueprint_stage() {
        let engine = a4n_prompt_engine::TeraPromptEngine::from_directory(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../prompts"),
        )
        .unwrap();
        let mut chat_count = 0;
        for prompt in engine.list_all() {
            let definition = a4n_prompt::definition::parse_definition(&prompt.content).unwrap();
            if definition.request_kind == a4n_domain::prompt::PromptRequestKind::Chat {
                chat_count += 1;
                assert!(
                    !output_definitions(&prompt.name).unwrap().is_empty(),
                    "{} lacks an explicit output format",
                    prompt.name
                );
            }
            for output in output_definitions(&prompt.name).unwrap() {
                if let Some(schema) = output.schema() {
                    a4n_domain::content::ContentSchemaDefinition::new(schema.clone())
                        .unwrap_or_else(|error| panic!("{}: {error}", prompt.name));
                }
            }
        }
        assert_eq!(chat_count, 72);
        for name in [
            "blueprint_story_core",
            "blueprint_world",
            "blueprint_characters",
            "blueprint_relationships",
        ] {
            let definitions = output_definitions(name).unwrap();
            assert_eq!(definitions.len(), 1);
            a4n_domain::json_contract::OutputSchemaValidator::new(definitions[0].schema().unwrap())
                .unwrap();
        }
        assert_eq!(
            output_definitions("chapter_video_first_frame_prompts").unwrap()[0]
                .schema()
                .unwrap(),
            &crate::video::prompt_output_schema("chapter_video_first_frame_prompts").unwrap()
        );
        assert!(output_definitions("chapter_generation").is_err());
    }
}
