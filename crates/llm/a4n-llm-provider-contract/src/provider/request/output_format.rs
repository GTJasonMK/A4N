use a4n_domain::provider_access::ProviderExecutionIdentity;
use a4n_error::AppError;

use super::{ChatRequest, ResponseFormat};

/// Applies the output schema supported by the selected provider before context budgeting.
pub fn prepare_output_format(
    identity: &ProviderExecutionIdentity,
    mut request: ChatRequest,
) -> Result<ChatRequest, AppError> {
    request.protect_output_contract()?;
    let Some(format) = request.response_format.as_ref() else {
        return Ok(request);
    };
    format.validate().map_err(AppError::InvalidArgument)?;
    if format.json_schema.is_none() {
        return Ok(request);
    }
    if identity.text_options.native_json_schema {
        return Ok(request);
    }
    let schema = format
        .json_schema
        .as_ref()
        .expect("validated schema format");
    if schema.strict {
        return Err(AppError::ConfigError(format!(
            "{} 接入服务未声明原生严格 Schema 能力，不能执行 strict=true 请求",
            identity.service_id
        )));
    }
    request.response_format = Some(ResponseFormat::json_object());
    if let Some(trace) = request.trace_context.as_mut() {
        trace.context_plan_json = None;
        trace.context_pack_refs_json = None;
    }
    Ok(request)
}
