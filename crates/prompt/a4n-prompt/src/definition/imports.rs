use std::collections::HashMap;

use a4n_domain::prompt::{PromptDefinition, PromptRequestKind};
use a4n_error::AppError;

/// Resolve against one caller-owned configuration snapshot, including project overrides.
pub fn resolve_definition_sources(
    name: &str,
    definition: Option<&PromptDefinition>,
    sources: &HashMap<String, String>,
) -> Result<PromptDefinition, AppError> {
    let source = |name: &str| {
        sources
            .get(name)
            .cloned()
            .ok_or_else(|| AppError::NotFound(format!("提示词不存在：{name}")))
    };
    let current = match definition {
        Some(definition) => definition.clone(),
        None => crate::definition::parse_definition(&source(name)?)
            .map_err(AppError::InvalidArgument)?,
    };
    resolve_imports(
        &current,
        &mut vec![name.to_owned()],
        &source,
        &mut HashMap::new(),
    )
}

pub fn validate_definition_sources(sources: &HashMap<String, String>) -> Result<(), AppError> {
    let source = |name: &str| {
        sources
            .get(name)
            .cloned()
            .ok_or_else(|| AppError::NotFound(format!("提示词不存在：{name}")))
    };
    let mut cache = HashMap::new();
    for (name, content) in sources {
        let definition =
            crate::definition::parse_definition(content).map_err(AppError::InvalidArgument)?;
        resolve_imports(&definition, &mut vec![name.clone()], &source, &mut cache)?;
    }
    Ok(())
}

fn resolve_imports(
    definition: &PromptDefinition,
    path: &mut Vec<String>,
    source: &impl Fn(&str) -> Result<String, AppError>,
    cache: &mut HashMap<String, PromptDefinition>,
) -> Result<PromptDefinition, AppError> {
    crate::definition::validate_definition(definition).map_err(AppError::InvalidArgument)?;
    let mut resolved = definition.clone();
    for import in &definition.imports {
        if path.contains(&import.prompt_name) || path.len() >= 16 {
            return Err(AppError::InvalidArgument(format!(
                "共享提示词循环引用或超过 16 层：{} → {}",
                path.join(" → "),
                import.prompt_name
            )));
        }
        let imported = if let Some(imported) = cache.get(&import.prompt_name) {
            imported.clone()
        } else {
            let imported = crate::definition::parse_definition(&source(&import.prompt_name)?)
                .map_err(AppError::InvalidArgument)?;
            if imported.request_kind != PromptRequestKind::Component {
                return Err(AppError::InvalidArgument(format!(
                    "{} 必须是共享组件才能被导入",
                    import.prompt_name
                )));
            }
            path.push(import.prompt_name.clone());
            let imported = resolve_imports(&imported, path, source, cache)?;
            path.pop();
            cache.insert(import.prompt_name.clone(), imported.clone());
            imported
        };
        for binding in imported.bindings {
            if !resolved.bindings.contains(&binding) {
                resolved.bindings.push(binding);
            }
        }
        for id in &import.region_ids {
            let mut region = imported
                .regions
                .iter()
                .find(|region| region.id == *id)
                .cloned()
                .ok_or_else(|| {
                    AppError::InvalidArgument(format!(
                        "{} 引用的区域不存在：{}.{}",
                        path[0], import.prompt_name, id
                    ))
                })?;
            region.id = format!("{}.{}", import.id, region.id);
            resolved.regions.push(region);
        }
    }
    resolved.imports.clear();
    resolved.validate().map_err(AppError::InvalidArgument)?;
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use a4n_domain::prompt::PromptRegionImport;

    #[test]
    fn repeated_shared_dependencies_are_resolved_once_per_snapshot() {
        let mut sources = HashMap::new();
        for index in 0..12 {
            let mut component = PromptDefinition::text("共享方法".into());
            component.request_kind = PromptRequestKind::Component;
            component.messages.clear();
            if index > 0 {
                component.imports = ["left", "right"]
                    .into_iter()
                    .map(|id| PromptRegionImport {
                        id: id.into(),
                        prompt_name: format!("node_{}", index - 1),
                        region_ids: vec!["instructions".into()],
                    })
                    .collect();
            }
            sources.insert(
                format!("node_{index}"),
                crate::definition::serialize_definition(&component).unwrap(),
            );
        }
        let mut root = PromptDefinition::text("本次方法".into());
        root.request_kind = PromptRequestKind::Component;
        root.messages.clear();
        root.imports.push(PromptRegionImport {
            id: "shared".into(),
            prompt_name: "node_11".into(),
            region_ids: vec!["instructions".into()],
        });
        let reads = std::cell::Cell::new(0);
        let resolved = resolve_imports(
            &root,
            &mut vec!["root".into()],
            &|name| {
                reads.set(reads.get() + 1);
                Ok(sources.get(name).unwrap().clone())
            },
            &mut HashMap::new(),
        )
        .unwrap();
        assert_eq!(reads.get(), 12);
        assert_eq!(resolved.regions.len(), 2);
    }
}
