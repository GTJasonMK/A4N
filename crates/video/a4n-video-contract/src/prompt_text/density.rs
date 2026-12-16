use a4n_domain::prompt_language::PromptOutputLanguage;
use a4n_error::AppError;

use super::{
    MIN_FRAME_PROMPT_CHARS, MIN_PROVIDER_MOTION_PROMPT_CHARS, MIN_PROVIDER_VISUAL_PROMPT_CHARS,
    required_text, validate_optional_prompt_text,
};

#[derive(Debug, Clone, Copy)]
pub enum PromptTextKind {
    VideoVisual,
    VideoMotion,
    FramePrompt,
    FrameNegative,
}

pub fn required_min_prompt_text(
    value: String,
    field: &str,
    prompt_output_language: PromptOutputLanguage,
    kind: PromptTextKind,
) -> Result<String, AppError> {
    let text = required_text(value, field)?;
    validate_prompt_text_density(&text, field, prompt_output_language, kind)?;
    validate_optional_prompt_text(&text, field)?;
    Ok(text)
}

pub fn prompt_density_rule(
    language: PromptOutputLanguage,
    kind: PromptTextKind,
    field: &str,
) -> String {
    let minimum = format!("{field} 至少 {} 个字符", zh_min_chars(kind));
    match language {
        PromptOutputLanguage::ZhCn => minimum,
        PromptOutputLanguage::En => format!(
            "{minimum}，且至少 {} 个英文词或 {} 个字符",
            english_min_words(kind),
            english_min_chars(kind)
        ),
    }
}

fn validate_prompt_text_density(
    text: &str,
    field: &str,
    prompt_output_language: PromptOutputLanguage,
    kind: PromptTextKind,
) -> Result<(), AppError> {
    validate_min_chars(text, field, zh_min_chars(kind))?;
    if prompt_output_language == PromptOutputLanguage::En {
        validate_min_english_density(
            text,
            field,
            english_min_words(kind),
            english_min_chars(kind),
        )?;
    }
    Ok(())
}

fn validate_min_chars(text: &str, field: &str, min_chars: usize) -> Result<(), AppError> {
    let char_count = text.chars().count();
    if char_count >= min_chars {
        return Ok(());
    }
    Err(AppError::InvalidArgument(format!(
        "{field} 过短，至少需要 {min_chars} 个字符，当前 {char_count} 个字符"
    )))
}

fn validate_min_english_density(
    text: &str,
    field: &str,
    min_words: usize,
    min_chars: usize,
) -> Result<(), AppError> {
    let word_count = text
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .count();
    let char_count = text.chars().count();
    if word_count >= min_words || char_count >= min_chars {
        return Ok(());
    }
    Err(AppError::InvalidArgument(format!(
        "{field} 过短，英文输出至少需要 {min_words} 个英文词或 {min_chars} 个字符，当前 {word_count} 个英文词、{char_count} 个字符"
    )))
}

fn zh_min_chars(kind: PromptTextKind) -> usize {
    match kind {
        PromptTextKind::VideoVisual => MIN_PROVIDER_VISUAL_PROMPT_CHARS,
        PromptTextKind::VideoMotion => MIN_PROVIDER_MOTION_PROMPT_CHARS,
        PromptTextKind::FramePrompt => MIN_FRAME_PROMPT_CHARS,
        PromptTextKind::FrameNegative => 20,
    }
}

fn english_min_words(kind: PromptTextKind) -> usize {
    match kind {
        PromptTextKind::VideoVisual | PromptTextKind::FramePrompt => 60,
        PromptTextKind::VideoMotion => 30,
        PromptTextKind::FrameNegative => 8,
    }
}

fn english_min_chars(kind: PromptTextKind) -> usize {
    match kind {
        PromptTextKind::VideoVisual => 320,
        PromptTextKind::VideoMotion => 180,
        PromptTextKind::FramePrompt => 350,
        PromptTextKind::FrameNegative => 60,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generation_density_meets_provider_minimums_in_both_languages() {
        for (kind, field, minimum) in [
            (
                PromptTextKind::VideoVisual,
                "visual_prompt",
                MIN_PROVIDER_VISUAL_PROMPT_CHARS,
            ),
            (
                PromptTextKind::VideoMotion,
                "motion_prompt",
                MIN_PROVIDER_MOTION_PROMPT_CHARS,
            ),
            (
                PromptTextKind::FramePrompt,
                "frame_prompt",
                MIN_FRAME_PROMPT_CHARS,
            ),
        ] {
            assert!(
                validate_prompt_text_density(
                    &"字".repeat(minimum - 1),
                    field,
                    PromptOutputLanguage::ZhCn,
                    kind
                )
                .is_err()
            );
            assert!(
                validate_prompt_text_density(
                    &"字".repeat(minimum),
                    field,
                    PromptOutputLanguage::ZhCn,
                    kind
                )
                .is_ok()
            );
            assert!(
                prompt_density_rule(PromptOutputLanguage::ZhCn, kind, field)
                    .contains(&minimum.to_string())
            );
        }
        // 30 个单字母词只有 59 个字符，不能通过生成检查后再被 Provider 拒绝。
        let words = vec!["a"; 30].join(" ");
        assert!(
            validate_prompt_text_density(
                &words,
                "motion_prompt",
                PromptOutputLanguage::En,
                PromptTextKind::VideoMotion
            )
            .is_err()
        );
        assert!(
            validate_prompt_text_density(
                &(words + "."),
                "motion_prompt",
                PromptOutputLanguage::En,
                PromptTextKind::VideoMotion
            )
            .is_ok()
        );
    }
}
