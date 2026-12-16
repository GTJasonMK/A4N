use a4n_domain::manga::MangaPagePromptRecord;
use a4n_error::AppError;

use a4n_db::generation::{
    RecordCompletedGenerationRunWithCheckpointInput, generation_run_exists_for_target_output,
    record_completed_run_with_checkpoint_transaction,
};

use super::super::super::pipeline::prompt::MangaPromptGenerationTrace;
use super::contracts::MangaPageGenerationTraceRecord;
use super::payload::build_manga_page_generation_trace_record;
use crate::WorkerState;

impl WorkerState {
    pub(in crate::manga) async fn record_manga_page_prompt_generation_run(
        &self,
        row: &MangaPagePromptRecord,
        trace: &MangaPromptGenerationTrace,
    ) -> Result<(), AppError> {
        let db = self.database.connection();
        if generation_run_exists_for_target_output(
            db,
            "chapter_manga_prompt",
            row.id,
            &trace.prompt_name,
            &trace.response_text,
        )
        .await?
        {
            return Ok(());
        }
        let MangaPageGenerationTraceRecord { run, checkpoint } =
            build_manga_page_generation_trace_record(row, trace)?;
        record_completed_run_with_checkpoint_transaction(
            db,
            RecordCompletedGenerationRunWithCheckpointInput { run, checkpoint },
        )
        .await?;
        Ok(())
    }
}
