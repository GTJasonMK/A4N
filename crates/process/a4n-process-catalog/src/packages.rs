use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use a4n_capability_catalog::{
    CapabilityFrontendModule, CapabilityPackage, CapabilityPackageCatalog, capability_catalog,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityPackageSelection {
    pub packages: Vec<String>,
    pub services: Vec<String>,
    pub workers: Vec<String>,
    pub tools: Vec<String>,
    pub external_binaries: Vec<String>,
    pub frontend: Vec<String>,
}

pub fn capability_frontend_modules() -> Result<Vec<CapabilityFrontendModule>, String> {
    Ok(validated_catalog()?.frontend_modules().to_vec())
}

pub fn capability_service_owners() -> Result<HashMap<String, String>, String> {
    Ok(validated_catalog()?
        .packages()
        .iter()
        .flat_map(|package| {
            package
                .services
                .iter()
                .cloned()
                .map(move |service| (service, package.id.clone()))
        })
        .collect())
}

fn validated_catalog() -> Result<&'static CapabilityPackageCatalog, String> {
    static CATALOG: OnceLock<Result<&'static CapabilityPackageCatalog, String>> = OnceLock::new();
    CATALOG
        .get_or_init(validate_process_ownership)
        .as_ref()
        .copied()
        .map_err(Clone::clone)
}

fn validate_process_ownership() -> Result<&'static CapabilityPackageCatalog, String> {
    let catalog = capability_catalog()?;
    let known_services = crate::service_catalog().map_err(|error| error.to_string())?;
    let known_workers = crate::stateful_worker_catalog().map_err(|error| error.to_string())?;
    let known_tools = crate::release_tool_catalog().map_err(|error| error.to_string())?;
    let mut service_owners = HashSet::new();
    let mut worker_owners = HashSet::new();
    let mut external_binary_owners = HashSet::new();
    for package in catalog.packages() {
        for service in &package.services {
            if !known_services.iter().any(|entry| &entry.name == service)
                || !service_owners.insert(service)
            {
                return Err(format!("service {service} must have one known owner"));
            }
        }
        for worker in &package.workers {
            if !known_workers.iter().any(|entry| &entry.name == worker)
                || !worker_owners.insert(worker)
            {
                return Err(format!("worker {worker} must have one known owner"));
            }
        }
        if package
            .tools
            .iter()
            .any(|name| !known_tools.iter().any(|entry| &entry.binary == name))
        {
            return Err(format!("{} references an unknown tool", package.id));
        }
        for name in &package.external_binaries {
            if name.is_empty()
                || !name
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
                || known_tools.iter().any(|tool| &tool.binary == name)
                || !external_binary_owners.insert(name)
            {
                return Err(format!(
                    "external binary {name} must have one owner and a distinct file name"
                ));
            }
        }
    }
    if service_owners.len() != known_services.len() || worker_owners.len() != known_workers.len() {
        return Err("capability packages must own every service and worker exactly once".into());
    }
    Ok(catalog)
}

pub fn resolve_capability_package_set(
    requested: &[String],
) -> Result<CapabilityPackageSelection, String> {
    let packages = validated_catalog()?.packages();
    let by_id = packages
        .iter()
        .map(|package| (package.id.as_str(), package))
        .collect::<HashMap<_, _>>();
    let mut selected = HashSet::new();
    let mut visiting = HashSet::new();
    fn visit(
        id: &str,
        by_id: &HashMap<&str, &CapabilityPackage>,
        selected: &mut HashSet<String>,
        visiting: &mut HashSet<String>,
    ) -> Result<(), String> {
        if selected.contains(id) {
            return Ok(());
        }
        let package = by_id
            .get(id)
            .ok_or_else(|| format!("unknown capability package: {id}"))?;
        if !visiting.insert(id.to_string()) {
            return Err(format!("capability package dependency cycle includes {id}"));
        }
        for dependency in &package.dependencies {
            visit(dependency, by_id, selected, visiting)?;
        }
        visiting.remove(id);
        selected.insert(id.to_string());
        Ok(())
    }
    for package in packages.iter().filter(|package| package.required) {
        visit(&package.id, &by_id, &mut selected, &mut visiting)?;
    }
    for id in requested {
        visit(id, &by_id, &mut selected, &mut visiting)?;
    }
    let entries = packages
        .iter()
        .filter(|package| selected.contains(&package.id))
        .collect::<Vec<_>>();
    let collect = |field: fn(&CapabilityPackage) -> &[String]| {
        let mut seen = HashSet::new();
        entries
            .iter()
            .flat_map(|package| field(package))
            .filter(|name| seen.insert((*name).clone()))
            .cloned()
            .collect::<Vec<_>>()
    };
    let services = collect(|package| &package.services);
    let workers = collect(|package| &package.workers);
    let service_catalog = crate::service_catalog().map_err(|error| error.to_string())?;
    let worker_catalog = crate::stateful_worker_catalog().map_err(|error| error.to_string())?;
    let mut tool_names = collect(|package| &package.tools)
        .into_iter()
        .collect::<HashSet<_>>();
    tool_names.extend(
        service_catalog
            .iter()
            .filter(|entry| services.contains(&entry.name))
            .map(|entry| entry.binary.clone()),
    );
    tool_names.extend(
        worker_catalog
            .iter()
            .filter(|entry| workers.contains(&entry.name))
            .map(|entry| entry.binary.clone()),
    );
    let tools = crate::release_tool_catalog()
        .map_err(|error| error.to_string())?
        .into_iter()
        .filter(|entry| tool_names.contains(&entry.binary))
        .map(|entry| entry.binary)
        .collect();
    Ok(CapabilityPackageSelection {
        packages: entries.iter().map(|package| package.id.clone()).collect(),
        services,
        workers,
        tools,
        external_binaries: collect(|package| &package.external_binaries),
        frontend: collect(|package| &package.frontend),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability_package_entry_ref;

    #[test]
    fn core_contains_the_required_base_packages_and_no_optional_provider() {
        let core = resolve_capability_package_set(&[]).unwrap();
        assert_eq!(
            core.packages,
            ["platform", "novel-management", "export", "export-render"]
        );
        assert_eq!(core.workers.len(), 24);
        assert_eq!(core.services, ["export"]);
        assert_eq!(core.frontend, ["novel", "export"]);
        assert!(
            !core
                .tools
                .iter()
                .any(|name| name == "a4n-embedding-service")
        );
    }

    #[test]
    fn frontend_module_routes_and_sources_have_one_catalog_owner() {
        let modules = capability_frontend_modules().unwrap();
        assert_eq!(modules.len(), 7);
        assert!(modules.iter().all(|module| {
            capability_package_entry_ref(&module.package_id)
                .is_some_and(|package| package.frontend.contains(&module.id))
                && (!module.routes.is_empty() || module.settings_tab.is_some())
        }));
        assert!(modules.iter().any(|module| {
            module.settings_tab.as_deref() == Some("prompt") && module.package_id == "ai-workflow"
        }));
        assert!(modules.iter().any(|module| {
            module.settings_tab.as_deref() == Some("agent") && module.package_id == "agent"
        }));
    }

    #[test]
    fn manga_installs_images_and_text_without_the_ffmpeg_service() {
        let selection = resolve_capability_package_set(&["manga".into()]).unwrap();
        for needed in ["prompt", "llm", "image"] {
            assert!(selection.services.iter().any(|service| service == needed));
        }
        assert!(!selection.packages.iter().any(|id| id == "media-runtime"));
        assert!(!selection.services.iter().any(|service| service == "media"));
    }

    #[test]
    fn media_dependencies_do_not_install_other_user_features() {
        let selection =
            resolve_capability_package_set(&["galgame".into(), "video".into()]).unwrap();
        assert!(selection.packages.iter().any(|id| id == "image-provider"));
        assert!(!selection.packages.iter().any(|id| id == "manga"));
        assert!(
            !selection
                .workers
                .iter()
                .any(|name| name == "manga-record-worker")
        );
        assert_eq!(
            selection
                .services
                .iter()
                .filter(|name| *name == "image")
                .count(),
            1
        );
        assert_eq!(
            selection
                .workers
                .iter()
                .filter(|name| *name == "workflow-read-worker")
                .count(),
            1
        );
        assert!(
            selection
                .tools
                .iter()
                .any(|tool| tool == "a4n-video-service")
        );
        assert!(
            selection
                .tools
                .iter()
                .any(|tool| tool == "a4n-video-record-worker")
        );
    }

    #[test]
    fn rag_and_each_embedding_backend_are_independent() {
        for (id, owner, service) in [
            ("vector-rag", "rag-provider", "rag"),
            ("embedding-api", "embedding-api-provider", "embedding"),
            (
                "embedding-local",
                "embedding-local-provider",
                "embedding-local",
            ),
        ] {
            let selection = resolve_capability_package_set(&[id.into()]).unwrap();
            let owner = capability_package_entry_ref(owner).unwrap();
            assert_eq!(owner.services, [service]);
            assert!(owner.dependencies.is_empty());
            assert!(selection.packages.contains(&owner.id));
            let optional_services: Vec<_> = selection
                .services
                .iter()
                .filter(|name| name.as_str() != "export")
                .map(String::as_str)
                .collect();
            assert_eq!(optional_services, [service]);
        }
    }

    #[test]
    fn text_and_raw_images_have_independent_provider_closures() {
        let text = resolve_capability_package_set(&["ai-workflow".into()]).unwrap();
        assert!(text.services.iter().any(|service| service == "llm"));
        assert!(text.services.iter().any(|service| service == "prompt"));
        assert!(!text.services.iter().any(|service| service == "image"));
        assert!(
            !text
                .packages
                .iter()
                .any(|id| id == "image-provider" || id == "image-generation")
        );
        let images = resolve_capability_package_set(&["image-generation".into()]).unwrap();
        assert!(images.services.iter().any(|service| service == "image"));
        assert!(
            !images
                .services
                .iter()
                .any(|service| service == "llm" || service == "prompt")
        );
        assert!(!images.packages.iter().any(|id| id == "ai-workflow"));
        for media in ["manga", "video", "galgame"] {
            let selected = resolve_capability_package_set(&[media.into()]).unwrap();
            assert!(
                selected.packages.iter().any(|id| id == "image-generation"),
                "{media}"
            );
            assert_eq!(
                selected
                    .services
                    .iter()
                    .filter(|service| *service == "image")
                    .count(),
                1
            );
        }
    }

    #[test]
    fn canvas_installs_editing_without_generation() {
        let selection = resolve_capability_package_set(&["canvas".into()]).unwrap();
        assert_eq!(selection.services, ["export", "media"]);
        assert!(
            selection
                .workers
                .iter()
                .any(|name| name == "canvas-record-worker")
        );
        for package in ["ai-workflow", "image-generation", "video-provider"] {
            assert!(!selection.packages.iter().any(|id| id == package));
        }
        let video = resolve_capability_package_set(&["video-provider".into()]).unwrap();
        assert_eq!(video.services, ["export", "prompt", "llm", "video"]);
        assert!(
            !video
                .workers
                .iter()
                .any(|name| name == "video-record-worker")
        );
    }

    #[test]
    fn only_video_installs_the_chapter_video_worker() {
        for id in ["canvas", "galgame", "video", "video-provider"] {
            let selection = resolve_capability_package_set(&[id.into()]).unwrap();
            assert_eq!(
                selection.services.iter().any(|name| name == "video"),
                matches!(id, "video" | "video-provider")
            );
            assert_eq!(
                selection.services.iter().any(|name| name == "media"),
                id != "video-provider"
            );
            assert!(
                selection
                    .workers
                    .iter()
                    .any(|name| name == "artifact-media-worker")
            );
            assert_eq!(
                selection
                    .workers
                    .iter()
                    .any(|name| name == "video-record-worker"),
                id == "video"
            );
            assert_eq!(
                selection
                    .workers
                    .iter()
                    .any(|name| name == "galgame-record-worker"),
                id == "galgame"
            );
            assert_eq!(
                selection
                    .tools
                    .iter()
                    .any(|name| name == "a4n-video-record-worker"),
                id == "video"
            );
            assert_eq!(
                selection.frontend.iter().any(|name| name == "video"),
                id == "video"
            );
        }
    }

    #[test]
    fn derived_media_share_one_snapshot_reader_without_lineage_ui() {
        let owner = "source-snapshot-reader";
        let worker = "source-snapshot-worker";
        for package in ["manga", "video", "galgame"] {
            let selection = resolve_capability_package_set(&[package.into()]).unwrap();
            assert!(selection.packages.iter().any(|id| id == owner));
            assert!(selection.workers.iter().any(|name| name == worker));
            assert!(!selection.packages.iter().any(|id| id == "lineage-view"));
            assert!(!selection.frontend.iter().any(|id| id == "lineage"));
        }
        let all = resolve_capability_package_set(
            &["manga", "video", "galgame", "lineage-view"].map(str::to_owned),
        )
        .unwrap();
        assert_eq!(all.workers.iter().filter(|name| *name == worker).count(), 1);
        let core = resolve_capability_package_set(&[]).unwrap();
        assert!(!core.workers.iter().any(|name| name == worker));
    }

    #[test]
    fn every_process_has_a_single_owner_and_user_dependencies_close() {
        let catalog = validated_catalog().unwrap();
        assert_eq!(
            capability_service_owners().unwrap().len(),
            crate::service_catalog().unwrap().len()
        );
        for package in catalog.packages() {
            resolve_capability_package_set(std::slice::from_ref(&package.id)).unwrap();
        }
        assert!(resolve_capability_package_set(&["unknown".into()]).is_err());
    }
}
