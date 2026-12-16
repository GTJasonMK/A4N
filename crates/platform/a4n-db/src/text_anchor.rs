mod current;
mod evidence;
mod insertion;
mod types;
mod validation;

pub use current::{
    delete_chapter_content_anchor_records, ensure_chapter_content_anchor_records_batch,
    ensure_chapter_content_anchor_records_batch_records,
    read_current_chapter_content_anchor_records_batch,
    read_current_chapter_content_anchor_records_batch_records,
    rebuild_chapter_content_anchor_records,
};
pub(crate) use evidence::delete_chapter_content_profile_evidence_records_batch;
pub(crate) use evidence::earliest_current_profile_evidence_chapters;
pub use evidence::{
    delete_chapter_content_profile_evidence_records, earliest_current_profile_evidence_chapter,
    merge_profile_evidence_records_batch,
};
pub(crate) use insertion::insert_content_anchor_records;
pub(crate) use insertion::insert_content_anchor_records_batch;
pub(crate) use types::TextAnchorContentInsertInput;
use types::TextAnchorDbResult;
pub use types::{
    CurrentChapterContentAnchorRecordRows, CurrentChapterContentAnchorRows,
    CurrentChapterContentSource, TextAnchorDbError,
};
pub use validation::validate_anchor_ref_records;

pub const SOURCE_KIND_CHAPTER_CONTENT: &str = "chapter_content";
pub const EVIDENCE_ROLE_FIRST_SEEN: &str = "first_seen";
pub const EVIDENCE_ROLE_APPEARANCE: &str = "appearance";
pub const EVIDENCE_ROLE_STATE_CHANGE: &str = "state_change";
pub const EVIDENCE_ROLE_LOCATION: &str = "location";
pub const EVIDENCE_ROLE_RELATIONSHIP: &str = "relationship";
pub const EVIDENCE_ROLE_BEHAVIOR: &str = "behavior";

pub fn normalize_profile_evidence_role(role: &str) -> Result<&'static str, String> {
    match role.trim() {
        EVIDENCE_ROLE_FIRST_SEEN => Ok(EVIDENCE_ROLE_FIRST_SEEN),
        EVIDENCE_ROLE_APPEARANCE => Ok(EVIDENCE_ROLE_APPEARANCE),
        EVIDENCE_ROLE_STATE_CHANGE => Ok(EVIDENCE_ROLE_STATE_CHANGE),
        EVIDENCE_ROLE_LOCATION => Ok(EVIDENCE_ROLE_LOCATION),
        EVIDENCE_ROLE_RELATIONSHIP => Ok(EVIDENCE_ROLE_RELATIONSHIP),
        EVIDENCE_ROLE_BEHAVIOR => Ok(EVIDENCE_ROLE_BEHAVIOR),
        "" => Err("项目族导入包档案证据 evidence_role 不能为空".into()),
        other => Err(format!("项目族导入包档案证据 evidence_role 无效: {other}")),
    }
}
pub(super) const PROJECT_KIND_TEXT: &str = "text";

#[cfg(test)]
mod tests;
