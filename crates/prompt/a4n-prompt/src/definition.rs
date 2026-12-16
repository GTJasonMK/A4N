//! Explicit, reversible region boundaries; Markdown layout has no parsing role.

use a4n_domain::prompt::{PromptDefinition, PromptRegion};
use serde::{Deserialize, Serialize};

mod imports;
pub use imports::{resolve_definition_sources, validate_definition_sources};

const DEFINITION: &str = "<!-- a4n:definition ";
const REGION: &str = "<!-- a4n:region ";
const END: &str = " -->";

pub fn equivalent_source(left: &str, right: &str) -> Result<bool, String> {
    Ok(parse_definition(left)? == parse_definition(right)?)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RegionMetadata {
    id: String,
    title: String,
    kind: a4n_domain::prompt::PromptRegionKind,
    enabled: bool,
}

pub fn parse_definition(source: &str) -> Result<PromptDefinition, String> {
    let (header, rest) = source
        .split_once('\n')
        .ok_or("提示词缺少定义头和区域正文")?;
    let metadata = header
        .trim_end_matches('\r')
        .strip_prefix(DEFINITION)
        .and_then(|text| text.strip_suffix(END))
        .ok_or("提示词须以 a4n:definition 定义头开始")?;
    let mut definition: PromptDefinition =
        serde_json::from_str(metadata).map_err(|error| format!("提示词定义无效：{error}"))?;
    if !definition.regions.is_empty() {
        return Err("定义头中的 regions 必须为空，区域正文在后续具名块中声明".into());
    }
    let mut current: Option<RegionMetadata> = None;
    let mut content = String::new();
    for line in rest.split_inclusive('\n') {
        if let Some(metadata) = line.trim_end_matches(['\r', '\n']).strip_prefix(REGION) {
            if let Some(previous) = current.take() {
                definition.regions.push(region(previous, &content, "\n\n"));
            } else if !content.trim().is_empty() {
                return Err("首个区域之前不能有未归属正文".into());
            }
            content.clear();
            let metadata = metadata.strip_suffix(END).ok_or("区域定义未闭合")?;
            current = Some(
                serde_json::from_str(metadata).map_err(|error| format!("区域定义无效：{error}"))?,
            );
        } else {
            content.push_str(line);
        }
    }
    if let Some(metadata) = current {
        definition.regions.push(region(metadata, &content, "\n"));
    } else if !content.trim().is_empty() {
        return Err("正文必须归入具名区域".into());
    }
    validate_definition(&definition)?;
    Ok(definition)
}

fn region(metadata: RegionMetadata, content: &str, separator: &str) -> PromptRegion {
    PromptRegion {
        id: metadata.id,
        title: metadata.title,
        kind: metadata.kind,
        enabled: metadata.enabled,
        content: content
            .strip_suffix(separator)
            .unwrap_or(content)
            .to_owned(),
    }
}

pub fn validate_definition(definition: &PromptDefinition) -> Result<(), String> {
    definition.validate()?;
    if !definition.bound_sources.is_empty() || definition.compiled_from.is_some() {
        return Err("资料身份与版本由程序在编译时绑定，不能作为可编辑模板保存".into());
    }
    for region in &definition.regions {
        if region
            .content
            .lines()
            .any(|line| line.starts_with(DEFINITION) || line.starts_with(REGION))
        {
            return Err(format!("区域 {} 不能包含区域定义标记", region.id));
        }
    }
    Ok(())
}

pub fn serialize_definition(definition: &PromptDefinition) -> Result<String, String> {
    validate_definition(definition)?;
    let mut header = definition.clone();
    header.regions.clear();
    let mut source = format!(
        "{DEFINITION}{}{END}\n",
        serde_json::to_string(&header).map_err(|error| error.to_string())?
    );
    for region in &definition.regions {
        let metadata = RegionMetadata {
            id: region.id.clone(),
            title: region.title.clone(),
            kind: region.kind,
            enabled: region.enabled,
        };
        source.push_str(&format!(
            "\n{REGION}{}{END}\n{}\n",
            serde_json::to_string(&metadata).map_err(|error| error.to_string())?,
            region.content
        ));
    }
    Ok(source)
}

pub fn template_source(definition: &PromptDefinition) -> String {
    let regions = if definition.request_kind == a4n_domain::prompt::PromptRequestKind::Component {
        definition
            .regions
            .iter()
            .filter(|region| region.enabled)
            .collect::<Vec<_>>()
    } else {
        definition
            .messages
            .iter()
            .flat_map(|message| match &message.source {
                a4n_domain::prompt::PromptMessageSource::Regions { region_ids } => region_ids
                    .iter()
                    .filter_map(|id| {
                        definition
                            .regions
                            .iter()
                            .find(|region| region.id == *id && region.enabled)
                    })
                    .collect(),
                _ => Vec::new(),
            })
            .collect()
    };
    regions
        .into_iter()
        .map(|region| region.content.clone())
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use a4n_domain::prompt::*;

    #[test]
    fn every_registered_default_has_explicit_valid_regions() {
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../prompts");
        let engine = a4n_prompt_engine::TeraPromptEngine::from_directory(&directory).unwrap();
        let entries = engine.list_all();
        assert!(entries.len() >= 84);
        let mut identities = std::collections::HashSet::new();
        for entry in entries {
            let definition = parse_definition(&entry.content)
                .unwrap_or_else(|error| panic!("{}: {error}", entry.name));
            assert!(
                identities.insert((definition.task.clone(), definition.stage.clone())),
                "{} has a duplicate task/stage",
                entry.name
            );
            assert_eq!(
                parse_definition(&serialize_definition(&definition).unwrap()).unwrap(),
                definition
            );
        }
    }

    #[test]
    fn roundtrips_explicit_regions_without_splitting_markdown_or_template_blocks() {
        let definition = PromptDefinition {
            schema_version: 1,
            task: "writing".into(),
            stage: "chapter".into(),
            compiled_from: None,
            request_kind: PromptRequestKind::Chat,
            imports: Vec::new(),
            bindings: Vec::new(),
            bound_sources: Vec::new(),
            regions: vec![PromptRegion {
                id: "method".into(),
                title: "执行方法".into(),
                kind: PromptRegionKind::Method,
                enabled: true,
                content: "{% if topic %}\n第一段。\n\n---\n\n## 任务\n\n{{ topic }}\n{% endif %}"
                    .into(),
            }],
            messages: vec![PromptMessageDefinition {
                id: "system".into(),
                role: Some(PromptMessageRole::System),
                source: PromptMessageSource::Regions {
                    region_ids: vec!["method".into()],
                },
            }],
            parameters: PromptRequestParameters::default(),
            output_contract: None,
        };
        let source = serialize_definition(&definition).unwrap();
        assert_eq!(parse_definition(&source).unwrap(), definition);
        let mut invalid = definition;
        invalid.regions[0].content = "<!-- a4n:region {} -->".into();
        assert!(serialize_definition(&invalid).is_err());
        assert!(parse_definition("## 猜测的标题\n\n正文").is_err());
    }

    #[test]
    fn provider_prompt_order_comes_from_message_bindings() {
        let mut definition = PromptDefinition::text("先到门口".into());
        definition.request_kind = PromptRequestKind::Image;
        definition.regions.push(PromptRegion {
            id: "light".into(),
            title: "光线".into(),
            kind: PromptRegionKind::Style,
            enabled: true,
            content: "窗边逆光".into(),
        });
        definition.messages = vec![PromptMessageDefinition {
            id: "prompt".into(),
            role: Some(PromptMessageRole::User),
            source: PromptMessageSource::Regions {
                region_ids: vec!["light".into(), "instructions".into()],
            },
        }];
        definition.validate().unwrap();
        assert_eq!(template_source(&definition), "窗边逆光\n\n先到门口");
        definition.regions[1].enabled = false;
        assert_eq!(template_source(&definition), "先到门口");
    }

    #[test]
    fn serialization_preserves_all_region_body_whitespace() {
        for body in ["\n\n正文\n\n", "尾部空格 \n", "\n", "\r\n正文\r\n", ""] {
            let mut definition = PromptDefinition::text(body.into());
            let mut second = definition.regions[0].clone();
            second.id = "second".into();
            definition.regions.push(second);
            definition.messages[0].source = PromptMessageSource::Regions {
                region_ids: vec!["instructions".into(), "second".into()],
            };
            assert_eq!(
                parse_definition(&serialize_definition(&definition).unwrap()).unwrap(),
                definition
            );
        }
    }

    #[test]
    fn canonical_metadata_formatting_is_not_a_prompt_customization() {
        let definition = PromptDefinition::text("原文\n\n保持段落".into());
        let canonical = serialize_definition(&definition).unwrap();
        let compact = canonical
            .replace("\"bindings\":[],", "")
            .replace("\"bound_sources\":[],", "");
        assert!(equivalent_source(&compact, &canonical).unwrap());
        assert!(!equivalent_source(&compact, &canonical.replace("保持段落", "修改段落")).unwrap());
        let mut forged = definition;
        forged
            .bindings
            .push(a4n_domain::content::ContentFieldBinding {
                variable: "reference".into(),
                producer: "writing".into(),
                field_id: None,
                required: true,
                document_id: None,
                chapter_id: None,
            });
        forged
            .bound_sources
            .push(a4n_domain::prompt::PromptBoundSource {
                variable: "reference".into(),
                project_id: 1,
                document_id: 9,
                producer: "writing".into(),
                field_id: None,
                document_revision: 2,
                schema_revision: "a".repeat(64),
            });
        assert!(
            serialize_definition(&forged)
                .unwrap_err()
                .contains("由程序")
        );
        let mut input_only = PromptDefinition::text(String::new());
        input_only.regions.clear();
        input_only.messages.remove(0);
        assert_eq!(
            parse_definition(&serialize_definition(&input_only).unwrap()).unwrap(),
            input_only
        );
    }
}
