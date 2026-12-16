use a4n_api_contract::galgame::GalgameScriptDetail;
use a4n_domain::collaboration::ProjectAccessRole;
use a4n_error::AppError;
use a4n_galgame_core::script::{
    find_script_detail, galgame_choice_from_record, galgame_line_from_record,
    galgame_scene_from_record,
};
use a4n_galgame_host_contract::records::GalgameScriptEdit;

use crate::GalgameRecordWorker;

mod context;
mod edits;
mod errors;
mod publication;
mod records;

pub(crate) use publication::PublishGalgameScriptInput;

impl GalgameRecordWorker {
    pub(super) async fn read_script(
        &self,
        user_id: i64,
        project_id: i64,
    ) -> Result<Option<GalgameScriptDetail>, AppError> {
        self.verify_project_access(user_id, project_id, ProjectAccessRole::Viewer)
            .await?;
        let context = self.load_galgame_context(project_id).await?;
        find_script_detail(self.database.executor(), &context).await
    }

    pub(super) async fn edit_script(
        &self,
        user_id: i64,
        project_id: i64,
        edit: GalgameScriptEdit,
    ) -> Result<serde_json::Value, AppError> {
        self.verify_project_access(user_id, project_id, ProjectAccessRole::Editor)
            .await?;
        Ok(match edit {
            GalgameScriptEdit::UpdateLine(input) => serde_json::to_value(
                galgame_line_from_record(self.update_galgame_line(project_id, input).await?)?,
            )?,
            GalgameScriptEdit::InsertLine(input) => serde_json::to_value(
                galgame_line_from_record(self.insert_galgame_line(project_id, input).await?)?,
            )?,
            GalgameScriptEdit::UpdateScene(input) => serde_json::to_value(
                galgame_scene_from_record(self.update_galgame_scene(project_id, input).await?)?,
            )?,
            GalgameScriptEdit::DeleteLine(input) => {
                self.delete_galgame_line(project_id, input.line_id).await?;
                serde_json::Value::Null
            }
            GalgameScriptEdit::ReorderLines(input) => {
                let lines = self.reorder_galgame_lines(project_id, input).await?;
                serde_json::to_value(
                    lines
                        .into_iter()
                        .map(galgame_line_from_record)
                        .collect::<Result<Vec<_>, _>>()?,
                )?
            }
            GalgameScriptEdit::UpdateChoices(input) => {
                let choices = self.update_galgame_choices(project_id, input).await?;
                serde_json::to_value(
                    choices
                        .into_iter()
                        .map(galgame_choice_from_record)
                        .collect::<Vec<_>>(),
                )?
            }
        })
    }
}
