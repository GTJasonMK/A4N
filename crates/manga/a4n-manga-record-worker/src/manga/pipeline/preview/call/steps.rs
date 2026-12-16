use super::super::contracts::MangaPipelinePreviewStep;

pub(in crate::manga::pipeline::preview) fn ready(
    key: &str,
    title: &str,
    prompt_name: &str,
    note: Option<String>,
    request: serde_json::Value,
) -> MangaPipelinePreviewStep {
    MangaPipelinePreviewStep {
        key: key.to_string(),
        title: title.to_string(),
        prompt_name: Some(prompt_name.to_string()),
        state: "ready".to_string(),
        note,
        request: Some(request),
    }
}

pub(in crate::manga::pipeline::preview) fn reused(
    key: &str,
    title: &str,
    prompt_name: &str,
    note: String,
) -> MangaPipelinePreviewStep {
    MangaPipelinePreviewStep {
        key: key.to_string(),
        title: title.to_string(),
        prompt_name: Some(prompt_name.to_string()),
        state: "reused".to_string(),
        note: Some(note),
        request: None,
    }
}

pub(in crate::manga::pipeline::preview) fn reused_checkpoint(
    key: &str,
    title: &str,
    prompt_name: &str,
) -> MangaPipelinePreviewStep {
    reused(
        key,
        title,
        prompt_name,
        "已有匹配的调用级 checkpoint，本次不会重新发送该请求".to_string(),
    )
}
