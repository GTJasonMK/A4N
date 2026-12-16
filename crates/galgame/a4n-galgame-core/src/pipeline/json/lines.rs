use a4n_error::AppError;

use super::contracts::*;
use super::rules::*;
use crate::rules::validate_staged_presentation;
use a4n_domain::galgame::{LINE_TYPE_DIALOGUE, LINE_TYPE_MONOLOGUE};

pub(super) fn line_draft_from_raw(
    line: LineDraftRaw,
    context: &str,
) -> Result<GalgamePipelineLineDraft, AppError> {
    require_positive(line.index, &format!("{context}.lines[].index"))?;
    let line_type =
        normalize_script_line_type(line.line_type, &format!("{context}.lines[].line_type"))?;
    let speaker_name = optional_text(line.speaker_name);
    if matches!(line_type.as_str(), LINE_TYPE_DIALOGUE | LINE_TYPE_MONOLOGUE)
        && speaker_name.is_none()
    {
        return Err(invalid(format!("{context}.lines[].speaker_name 不能为空")));
    }
    Ok(GalgamePipelineLineDraft {
        index: line.index,
        origin: line.origin,
        beat_ref: validated_beat_ref(line.beat_ref, context)?,
        line_type,
        speaker_name,
        text: required_text(line.text, &format!("{context}.lines[].text"))?,
        source_span_ids: line_source_span_ids(line.origin, line.source_span_ids, context)?,
    })
}

pub(super) fn line_staged_from_raw(
    line: LineStagedRaw,
    context: &str,
) -> Result<GalgamePipelineLineStaged, AppError> {
    require_positive(line.index, &format!("{context}.lines[].index"))?;
    let line_type =
        normalize_script_line_type(line.line_type, &format!("{context}.lines[].line_type"))?;
    let speaker_name = optional_text(line.speaker_name);
    let speaker_profile_id = match line.speaker_profile_id {
        Some(id) if id <= 0 => {
            return Err(invalid(format!(
                "{context}.lines[].speaker_profile_id 必须是正整数"
            )));
        }
        other => other,
    };
    if matches!(line_type.as_str(), LINE_TYPE_DIALOGUE | LINE_TYPE_MONOLOGUE)
        && speaker_name.is_none()
    {
        return Err(invalid(format!("{context}.lines[].speaker_name 不能为空")));
    }
    if !matches!(line_type.as_str(), LINE_TYPE_DIALOGUE | LINE_TYPE_MONOLOGUE)
        && speaker_profile_id.is_some()
    {
        return Err(invalid(format!(
            "{context}.lines[].speaker_profile_id 只能用于 dialogue/monologue"
        )));
    }
    validate_staged_presentation(&line.presentation, speaker_profile_id, context)?;
    Ok(GalgamePipelineLineStaged {
        index: line.index,
        origin: line.origin,
        beat_ref: validated_beat_ref(line.beat_ref, context)?,
        line_type,
        speaker_profile_id,
        speaker_name,
        text: required_text(line.text, &format!("{context}.lines[].text"))?,
        presentation: line.presentation,
        source_span_ids: line_source_span_ids(line.origin, line.source_span_ids, context)?,
    })
}

fn line_source_span_ids(
    origin: a4n_domain::media_authoring::AdaptationOrigin,
    spans: Vec<String>,
    context: &str,
) -> Result<Vec<String>, AppError> {
    let spans =
        normalize_source_span_ids(spans, &format!("{context}.lines[].source_span_ids"), false)?;
    a4n_domain::media_authoring::validate_adaptation_evidence(
        origin,
        &spans,
        &spans.iter().cloned().collect(),
    )
    .map_err(|error| invalid(format!("{context}.lines[].source_span_ids: {error}")))?;
    Ok(spans)
}

fn validated_beat_ref(
    beat_ref: GalgamePipelineBeatRefV4,
    context: &str,
) -> Result<GalgamePipelineBeatRefV4, AppError> {
    beat_ref
        .validate()
        .map_err(|error| invalid(format!("{context}.lines[].beat_ref: {error}")))?;
    Ok(beat_ref)
}
