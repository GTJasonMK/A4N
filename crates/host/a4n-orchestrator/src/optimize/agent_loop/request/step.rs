use a4n_error::AppError;
use a4n_prompt::request::build_json_task_user_message;
use serde_json::{Value, json};

pub(in crate::optimize::agent_loop) fn build_agent_loop_step_user_message(
    observations: &[Value],
    step: usize,
) -> Result<String, AppError> {
    let payload = json!({
        "context_refs": {"base_task": "稳定上下文包 optimization_agent_base_task"},
        "loop_state": {
            "step": step,
            "progress": {"observation_count": observations.len()},
            "observations_ref": "此前 user 消息中的 loop_observation 按 sequence 顺序构成完整观察历史；保留所有成功、失败和工具结果。",
        },
    });
    build_json_task_user_message(
        "根据完整观察选择下一步",
        "遵守 system 的决策协议，只返回一个严格 JSON 对象",
        &payload,
    )
}
