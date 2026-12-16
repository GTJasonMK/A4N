mod contracts;
mod execution;
mod output;
mod request;

pub(in crate::character) fn prompt_output_schema(
    name: &str,
) -> Result<Option<serde_json::Value>, a4n_error::AppError> {
    contracts::CharacterProfileSyncStage::ALL
        .into_iter()
        .find(|stage| stage.prompt_name() == name)
        .map(request::character_profile_sync_output_schema)
        .transpose()
}

pub use contracts::{
    CharacterProfileSyncChapterStateDraft, CharacterProfileSyncGenerationTrace,
    CharacterProfileSyncStageInput,
};

#[cfg(test)]
mod tests;
