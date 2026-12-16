//! 导入记录提示词。
use a4n_domain::video_prompt::ChapterVideoPromptRecord;

pub(in crate::video) fn imported_video_prompt_text(prompt: &ChapterVideoPromptRecord) -> String {
    let mut sections = vec![prompt.visual_prompt.trim().to_string()];
    if let Some(motion) = prompt
        .motion_prompt
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        sections.push(format!("Motion Prompt:\n{motion}"));
    }
    sections.join("\n\n")
}
