//! 视频生成配置实体

use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "video_gen_config")]
pub struct Model {
    pub owner_user_id: Option<i64>,
    pub provider_id: Option<String>,
    pub service_id: Option<String>,
    pub connection_id: Option<i64>,
    #[sea_orm(default_value = 1)]
    pub config_revision: i64,
    #[sea_orm(primary_key)]
    pub id: i64,

    pub name: String,
    pub backend: String,
    pub base_url: Option<String>,
    pub api_key_encrypted: Option<String>,

    pub model: String,
    pub max_concurrent: i32,
    pub default_width: i32,
    pub default_height: i32,
    pub default_duration_secs: i32,
    pub min_duration_secs: i32,
    pub max_duration_secs: i32,
    pub duration_mode: String,
    #[sea_orm(column_type = "Json")]
    pub supported_durations_json: Option<serde_json::Value>,
    pub default_fps: i32,
    pub is_default: bool,
    #[sea_orm(column_type = "JsonBinary")]
    pub pricing_json: serde_json::Value,
    pub created_at: chrono::NaiveDateTime,
    pub updated_at: chrono::NaiveDateTime,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
