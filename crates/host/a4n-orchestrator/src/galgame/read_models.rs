mod pipeline;

#[cfg(test)]
pub(in crate::galgame) use a4n_galgame_core::pipeline::context::galgame_pipeline_prompt_context_from_record;
#[cfg(test)]
pub(in crate::galgame) use a4n_galgame_core::script::galgame_media_binding_summaries;
#[cfg(test)]
pub(in crate::galgame) use a4n_galgame_core::script::galgame_script_detail_from_read_model;
pub(in crate::galgame) use pipeline::galgame_pipeline_status_summary;
