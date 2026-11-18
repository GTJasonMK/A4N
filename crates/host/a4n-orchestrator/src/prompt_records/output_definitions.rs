use a4n_api_contract::prompt::PromptOutputDefinition;
use a4n_domain::{json_contract::typed_output_schema, project::*};
use a4n_error::AppError;
use serde_json::Value;

// Reuse the execution owners' schemas; this is presentation routing, not another contract.
pub(super) fn output_definitions(name: &str) -> Result<Vec<PromptOutputDefinition>, AppError> {
    let definition = |name: &str, schema: Value| PromptOutputDefinition {
        name: name.into(),
        schema,
    };
    if name == BLUEPRINT_STAGE_SYSTEM_PROMPT {
        return [
            ("blueprint_story_core", BLUEPRINT_STORY_CORE_SHAPE),
            ("blueprint_world", BLUEPRINT_WORLD_SHAPE),
            ("blueprint_characters", BLUEPRINT_CHARACTERS_SHAPE),
            ("blueprint_relationships", BLUEPRINT_RELATIONSHIPS_SHAPE),
        ]
        .into_iter()
        .map(|(name, shape)| {
            Ok(definition(
                name,
                a4n_domain::json_contract::json_schema_from_output_shape(&serde_json::from_str(
                    shape,
                )?)
                .map_err(AppError::ConfigError)?,
            ))
        })
        .collect();
    }
    let schema = match name {
        "inspiration" => a4n_domain::inspiration::inspiration_output_schema(),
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
        _ => return Ok(Vec::new()),
    };
    Ok(vec![definition(name, schema)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn definitions_use_executable_contracts_including_each_blueprint_stage() {
        let definitions = output_definitions(BLUEPRINT_STAGE_SYSTEM_PROMPT).unwrap();
        assert_eq!(definitions.len(), 4);
        for item in definitions {
            a4n_domain::json_contract::OutputSchemaValidator::new(&item.schema).unwrap();
        }
        assert_eq!(
            output_definitions("chapter_video_first_frame_prompts").unwrap()[0].schema,
            crate::video::prompt_output_schema("chapter_video_first_frame_prompts").unwrap()
        );
        assert!(output_definitions("chapter_generation").unwrap().is_empty());
    }
}
