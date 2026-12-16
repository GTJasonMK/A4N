mod contracts;
mod llm;

#[cfg(test)]
pub(in crate::manga) use a4n_manga_core::pipeline::prompt::{
    MangaLlmCallInput, build_manga_step_user_message, manga_page_drawing_prompt_page_input,
    manga_page_outline_input, prepare_manga_llm_call,
};
pub(in crate::manga) use a4n_manga_core::pipeline::prompt::{
    MangaPageContentMessages, MangaPreprocessingMessages, manga_page_adaptation_user_message,
    manga_page_drawing_prompt_pipeline_user_message, manga_page_outline_user_message,
    manga_page_reference_discovery_user_message, manga_page_source_input,
    manga_page_storyboard_user_message, manga_preprocessing_summary,
};
pub(in crate::manga) use contracts::MangaPromptGenerationTrace;
pub(in crate::manga) use llm::MangaRenderTraceInput;
