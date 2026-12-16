use super::*;
use crate::pipeline::GalgamePipelineSourceSpan;
use crate::pipeline::json::*;
use a4n_api_contract::galgame::GalgameSpeakerProfile;
use a4n_domain::galgame::*;
use serde_json::json;

mod branches;
mod fixtures;
mod lines;
mod sources;
mod success;
mod visual;

use fixtures::*;
