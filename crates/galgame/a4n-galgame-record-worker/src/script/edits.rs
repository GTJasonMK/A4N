mod choices;
mod lines {
    mod insertion;
    mod update;
}
mod scenes;

use std::collections::BTreeSet;

use a4n_api_contract::galgame::{UpdateGalgameChoicesInput, UpdateGalgameSceneInput};
use a4n_db::galgame::{ReplaceGalgameChoiceRecordInput, UpdateGalgameSceneRecordInput};
use a4n_domain::galgame::{
    GalgameChoiceRecord, GalgameSceneRecord, LINE_TYPE_CHOICE, SCENE_ENTRY_BRANCH, SCENE_ENTRY_MAIN,
};
use a4n_error::AppError;
use a4n_galgame_core::rules::{
    normalize_optional_text, required_text, to_i32, validate_positive_id,
};

use crate::GalgameRecordWorker;

use super::errors::galgame_scene_record_error;
