use std::collections::HashSet;

use a4n_domain::source_spans::{SourceSpan, source_span_context_excerpt, source_spans_for_content};
use a4n_error::AppError;

pub(super) fn scoped_source(
    content: &str,
    chapter_id: i64,
    chapter_number: i32,
    source_span_ids: &[String],
) -> Result<(String, Vec<SourceSpan>), AppError> {
    let spans = source_spans_for_content(chapter_id, chapter_number, content);
    let selected = select_source_spans(
        &spans,
        &source_span_ids.iter().map(String::as_str).collect(),
    )?;
    let text =
        source_span_context_excerpt(content, &selected).map_err(AppError::InvalidArgument)?;
    Ok((text, selected))
}

fn select_source_spans(
    source_spans: &[SourceSpan],
    ids: &HashSet<&str>,
) -> Result<Vec<SourceSpan>, AppError> {
    let selected = source_spans
        .iter()
        .filter(|span| ids.contains(span.id.as_str()))
        .cloned()
        .collect::<Vec<_>>();
    if selected.len() != ids.len() {
        return Err(AppError::InvalidArgument(
            "视频输入引用了不存在的原文片段".into(),
        ));
    }
    Ok(selected)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_selection_rejects_a_partially_missing_scope() {
        let spans = a4n_domain::source_spans::source_spans_for_content(1, 1, "打开门。走进屋。");
        let valid = HashSet::from([spans[0].id.as_str()]);
        assert_eq!(select_source_spans(&spans, &valid).unwrap().len(), 1);
        let invalid = HashSet::from([spans[0].id.as_str(), "missing"]);
        assert!(select_source_spans(&spans, &invalid).is_err());
    }
}
