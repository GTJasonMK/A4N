use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

use super::{
    MANGA_PAGE_REFERENCE_DISCOVERY_V1, MANGA_PAGE_REFERENCE_IMAGE_LIMIT,
    MANGA_PAGE_REFERENCE_REQUIREMENT_LIMIT, MANGA_REFERENCE_TARGET_NAME_MAX_CHARS,
    MANGA_REFERENCE_USAGE_MAX_CHARS, MangaPageAdaptationV1, MangaPageContentDraftV1,
    MangaPageDrawingPromptV2, MangaPageOutlineV1, MangaPageReferenceNeedV1,
    MangaPageReferenceTargetKind, MangaPageV4, MangaPreprocessingStep, MangaReferenceAssetKind,
};
use crate::json_contract::typed_output_schema;

pub struct MangaPipelinePrompt {
    pub name: &'static str,
    pub assembly_key: &'static str,
    schema: fn() -> Value,
}

impl MangaPipelinePrompt {
    const fn new(name: &'static str, assembly_key: &'static str, schema: fn() -> Value) -> Self {
        Self {
            name,
            assembly_key,
            schema,
        }
    }

    pub fn output_schema(&self) -> Value {
        (self.schema)()
    }
}

const PREPROCESSING_ASSEMBLY: &str = "OrchestratorContext.run_manga_preprocessing";
const PAGE_PLANNING_ASSEMBLY: &str = "MangaPipeline.generate_page_prompts";
const PAGE_ASSEMBLY: &str = "MangaPipeline.process_page";

pub const MANGA_PIPELINE_PROMPTS: &[MangaPipelinePrompt] = &[
    MangaPipelinePrompt::new(
        MangaPreprocessingStep::Facts.prompt_name(),
        PREPROCESSING_ASSEMBLY,
        || MangaPreprocessingStep::Facts.output_schema(),
    ),
    MangaPipelinePrompt::new(
        MangaPreprocessingStep::Speech.prompt_name(),
        PREPROCESSING_ASSEMBLY,
        || MangaPreprocessingStep::Speech.output_schema(),
    ),
    MangaPipelinePrompt::new(
        MangaPreprocessingStep::Visuals.prompt_name(),
        PREPROCESSING_ASSEMBLY,
        || MangaPreprocessingStep::Visuals.output_schema(),
    ),
    MangaPipelinePrompt::new(
        MangaPreprocessingStep::Synthesis.prompt_name(),
        PREPROCESSING_ASSEMBLY,
        || MangaPreprocessingStep::Synthesis.output_schema(),
    ),
    MangaPipelinePrompt::new(
        "manga_page_outline",
        PAGE_PLANNING_ASSEMBLY,
        typed_output_schema::<MangaPageOutlineV1>,
    ),
    MangaPipelinePrompt::new(
        "manga_page_content",
        PAGE_PLANNING_ASSEMBLY,
        typed_output_schema::<MangaPageContentDraftV1>,
    ),
    MangaPipelinePrompt::new(
        "manga_page_adaptation_plan",
        PAGE_ASSEMBLY,
        typed_output_schema::<MangaPageAdaptationV1>,
    ),
    MangaPipelinePrompt::new(
        "manga_page_storyboard",
        PAGE_ASSEMBLY,
        typed_output_schema::<MangaPageV4>,
    ),
    MangaPipelinePrompt::new(
        "manga_page_reference_discovery",
        PAGE_ASSEMBLY,
        typed_output_schema::<ReferenceDiscoveryResponse>,
    ),
    MangaPipelinePrompt::new(
        "manga_page_drawing_prompt",
        PAGE_ASSEMBLY,
        typed_output_schema::<MangaPageDrawingPromptV2>,
    ),
];

pub fn manga_pipeline_prompt(name: &str) -> Option<&'static MangaPipelinePrompt> {
    MANGA_PIPELINE_PROMPTS
        .iter()
        .find(|prompt| prompt.name == name)
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReferenceDiscoveryResponse {
    #[schemars(extend("const"=MANGA_PAGE_REFERENCE_DISCOVERY_V1))]
    pub schema_version: String,
    #[schemars(range(min = 1))]
    pub page_number: u32,
    /// 同类型、同名称的需求只能出现一次，视觉描述与连续性用途合并到同一项。
    #[schemars(length(max=MANGA_PAGE_REFERENCE_REQUIREMENT_LIMIT))]
    pub requirements: Vec<MangaPageReferenceNeedV1>,
    #[schemars(length(max=MANGA_PAGE_REFERENCE_IMAGE_LIMIT))]
    pub references: Vec<ReferenceSelection>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReferenceSelection {
    pub target_kind: MangaPageReferenceTargetKind,
    #[schemars(length(min=1,max=MANGA_REFERENCE_TARGET_NAME_MAX_CHARS),regex(pattern=r"\S"))]
    pub target_name: String,
    pub asset_kind: MangaReferenceAssetKind,
    #[schemars(range(min = 1))]
    pub asset_id: i64,
    #[schemars(length(min=1,max=MANGA_REFERENCE_USAGE_MAX_CHARS),regex(pattern=r"\S"))]
    pub usage: String,
}
