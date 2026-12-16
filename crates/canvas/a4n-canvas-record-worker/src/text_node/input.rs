use a4n_canvas_contract::{
    input_rules::{
        canvas_config_f32, canvas_config_i64, canvas_config_string,
        ensure_canvas_provider_slot_ready,
    },
    source_text::collect_canvas_text_source_context,
};
use a4n_db::generation::{
    GENERATION_PROMPT_KIND_CANVAS_PROMPT, GENERATION_PROMPT_KIND_CANVAS_SHOT_SCRIPT,
};
use a4n_domain::canvas::{CanvasGraphRecordDocument, CanvasNodeRecord};

pub(super) struct CanvasRenderedPrompt {
    pub prompt_kind: String,
    pub prompt_text: String,
    pub canvas_text_asset_id: Option<i64>,
    pub source_node_ids: Vec<i64>,
}

pub(super) struct CanvasLlmTextInput {
    pub instruction: String,
    pub source_context: String,
    pub output_kind: String,
    pub temperature: Option<f32>,
    pub max_tokens: Option<usize>,
    pub config_id: Option<i64>,
    pub canvas_text_asset_id: Option<i64>,
    pub source_node_ids: Vec<i64>,
}

pub(super) fn build_canvas_llm_text_input(
    node: &CanvasNodeRecord,
    document: &CanvasGraphRecordDocument,
    checkpoints: Option<&[a4n_db::workflow::WorkflowCheckpointSummary]>,
) -> Result<CanvasLlmTextInput, String> {
    ensure_canvas_provider_slot_ready(&node.config_json, "LLM")?;
    let sources = collect_canvas_text_source_context(node, document, checkpoints, "LlmTextNode")?;
    let config_id = canvas_config_i64(&node.config_json, "llm_config_id")?;
    let instruction = canvas_config_string(&node.config_json, "instruction")
        .ok_or_else(|| "LlmTextNode 缺少指令".to_string())?;
    if sources.text.trim().is_empty() {
        return Err("LlmTextNode 缺少输入文本".to_string());
    }
    let output_kind = canvas_config_string(&node.config_json, "output_kind")
        .ok_or_else(|| {
            format!(
                "LlmTextNode 缺少输出类型，必须设置为 {GENERATION_PROMPT_KIND_CANVAS_SHOT_SCRIPT} 或其他合法类型"
            )
        })?;
    let temperature = canvas_config_f32(&node.config_json, "temperature")?;
    let max_tokens = canvas_config_i64(&node.config_json, "max_tokens")?
        .map(|value| usize::try_from(value).map_err(|_| "max_tokens 超出 usize 范围".to_string()))
        .transpose()?;

    Ok(CanvasLlmTextInput {
        instruction,
        source_context: sources.text,
        output_kind,
        temperature,
        max_tokens,
        config_id,
        canvas_text_asset_id: sources.canvas_text_asset_id,
        source_node_ids: sources.source_node_ids,
    })
}

pub(super) fn build_canvas_rendered_prompt(
    node: &CanvasNodeRecord,
    document: &CanvasGraphRecordDocument,
    checkpoints: Option<&[a4n_db::workflow::WorkflowCheckpointSummary]>,
) -> Result<CanvasRenderedPrompt, String> {
    let sources =
        collect_canvas_text_source_context(node, document, checkpoints, "RenderTextNode")?;
    let template = canvas_config_string(&node.config_json, "template")
        .ok_or_else(|| "RenderTextNode 缺少模板".to_string())?;
    let prompt_text = template.replace("{{context}}", &sources.text);
    if prompt_text.trim().is_empty() {
        return Err("RenderTextNode 缺少可渲染的文本内容".to_string());
    }
    let prompt_kind = canvas_config_string(&node.config_json, "output_kind")
        .ok_or_else(|| {
            format!(
                "RenderTextNode 缺少输出类型，必须设置为 {GENERATION_PROMPT_KIND_CANVAS_PROMPT} 或其他合法类型"
            )
        })?;
    Ok(CanvasRenderedPrompt {
        prompt_kind,
        prompt_text,
        canvas_text_asset_id: sources.canvas_text_asset_id,
        source_node_ids: sources.source_node_ids,
    })
}
