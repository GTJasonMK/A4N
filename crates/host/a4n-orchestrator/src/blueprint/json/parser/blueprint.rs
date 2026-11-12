use a4n_domain::project::ParsedBlueprint;
use a4n_error::AppError;

mod metadata;
mod sections;
mod top_level;
use metadata::parse_blueprint_metadata;
use sections::parse_blueprint_sections;
use top_level::parse_blueprint_top_level;

pub(in crate::blueprint) fn parse_blueprint_json(
    content: &str,
) -> Result<ParsedBlueprint, AppError> {
    let raw = parse_blueprint_top_level(content)?;

    let (world_setting, characters, relationships) = parse_blueprint_sections(&raw)?;

    let (title, genre, style, tone, target_audience, one_sentence_summary, full_synopsis) =
        parse_blueprint_metadata(&raw)?;

    Ok(ParsedBlueprint {
        title,
        genre,
        style,
        tone,
        target_audience,
        one_sentence_summary,
        full_synopsis,
        world_setting,
        characters,
        relationships,
    })
}
