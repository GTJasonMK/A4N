use a4n_video_contract::chapter_generation::PromptChainFields;
use sea_orm::FromQueryResult;
use serde_json::Value;

#[derive(Debug, Clone, FromQueryResult, PartialEq)]
pub struct ChapterVideoPromptTimelineRecord {
    pub id: i64,
    pub generated_video_id: Option<i64>,
    pub title: Option<String>,
    pub scene_summary: Option<String>,
    pub visual_prompt: String,
    pub motion_prompt: Option<String>,
}

#[derive(Debug, Clone, FromQueryResult, PartialEq)]
pub(crate) struct PromptDependencyRecord {
    pub id: i64,
    pub project_id: i64,
    pub chapter_id: i64,
    pub style: Option<String>,
    pub prompt_type: String,
    pub workflow_mode: String,
    pub aspect_ratio: Option<String>,
    pub metadata_json: Option<Value>,
}

/// 只用于视频提示词候选链匹配的窄读模型。
#[derive(Debug, Clone, FromQueryResult, PartialEq)]
pub struct ChapterVideoPromptCandidateRecord {
    pub id: i64,
    pub prompt_type: String,
    pub workflow_mode: String,
    pub shot_number: i32,
    pub metadata_json: Option<Value>,
}

impl PromptChainFields for ChapterVideoPromptCandidateRecord {
    fn id(&self) -> i64 {
        self.id
    }

    fn prompt_type(&self) -> &str {
        &self.prompt_type
    }

    fn workflow_mode(&self) -> &str {
        &self.workflow_mode
    }

    fn shot_number(&self) -> i32 {
        self.shot_number
    }

    fn metadata_json(&self) -> Option<&Value> {
        self.metadata_json.as_ref()
    }
}
