use super::*;
use std::io::{Read, Write};

#[test]
fn package_sources_require_https_and_do_not_accept_embedded_credentials() {
    for valid in [
        "https://packages.example.invalid/index.json",
        "https://packages.example.invalid/archive.zip?token=opaque",
        "http://127.0.0.1:4567/index.json",
        "http://[::1]:4567/index.json",
    ] {
        assert!(validate_package_url(valid).is_ok(), "{valid}");
    }
    for invalid in [
        "file:///tmp/archive.zip",
        "http://packages.example.invalid/index.json",
        "https://user:secret@example.invalid/index.json",
        "https://example.invalid/a#entry",
        "http://localhost:4567/index.json",
        "https://[",
        "",
    ] {
        let error = validate_package_url(invalid).unwrap_err().to_string();
        assert!(!error.contains("secret"));
        assert!(!error.contains("token=opaque"));
    }
}

fn index_at(generated_at: u64) -> CapabilityIndex {
    CapabilityIndex {
        schema_version: a4n_process_catalog::CAPABILITY_INDEX_SCHEMA_VERSION,
        core_version: "1.0.0".into(),
        target: "x86_64-unknown-linux-gnu".into(),
        protocol_version: 1,
        generated_at,
        expires_at: generated_at + 100,
        packages: vec![],
    }
}

#[test]
fn offline_selection_only_retains_signed_owners_with_all_dependencies() {
    use a4n_process_catalog::{
        CapabilityIndexPackage, capability_package_entry_ref, resolve_capability_package_set,
    };

    let core = resolve_capability_package_set(&[]).unwrap().packages;
    let video = resolve_capability_package_set(&["video".into()])
        .unwrap()
        .packages;
    let owners: Vec<_> = video.into_iter().filter(|id| !core.contains(id)).collect();
    let mut index = index_at(100);
    index.packages = owners
        .iter()
        .cloned()
        .chain(["external-import".into(), "import-transform".into()])
        .map(|id| CapabilityIndexPackage {
            dependencies: capability_package_entry_ref(&id)
                .unwrap()
                .dependencies
                .clone(),
            id,
            version: "1.0.0".into(),
            archive_url: "https://packages.example.invalid/archive.zip".into(),
            archive_sha256: "0".repeat(64),
            manifest_sha256: "1".repeat(64),
            archive_signature: "fixture".into(),
            required_core_libraries: Default::default(),
        })
        .collect();
    index.validate().unwrap();

    let mut selected = index.clone();
    retain_offline_selection(&mut selected, &owners).unwrap();
    assert_eq!(
        selected.installation_order("video").unwrap().len(),
        owners.len()
    );
    assert!(selected.installation_order("external-import").is_err());
    assert!(retain_offline_selection(&mut index.clone(), &["video".into()]).is_err());
    assert!(retain_offline_selection(&mut index.clone(), &["manga".into()]).is_err());
    let mut duplicates = owners;
    duplicates.push("video".into());
    assert!(retain_offline_selection(&mut index, &duplicates).is_err());
}

#[test]
fn signed_index_refresh_rejects_replay_and_timestamp_collisions() {
    let previous = index_at(100);
    assert!(ensure_no_index_rollback(&previous, &index_at(99)).is_err());
    assert!(ensure_no_index_rollback(&previous, &index_at(101)).is_ok());
    assert!(ensure_no_index_rollback(&previous, &previous).is_ok());
    let mut changed = previous.clone();
    changed.expires_at += 1;
    assert!(ensure_no_index_rollback(&previous, &changed).is_err());
}

#[test]
fn corrupted_cache_is_an_explicit_error() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("index.json");
    assert!(read_signed_cache(&path).unwrap().is_none());
    std::fs::write(&path, b"partial").unwrap();
    assert!(read_signed_cache(&path).is_err());
    std::fs::write(
        &path,
        serde_json::to_vec(&SignedIndexCache {
            bytes: b"{}".to_vec(),
            signature: "unsigned".into(),
        })
        .unwrap(),
    )
    .unwrap();
    let cache = read_signed_cache(&path).unwrap().unwrap();
    assert!(verify_signed_capability_index(&cache.bytes, &cache.signature).is_err());
}

#[test]
fn official_index_url_is_scoped_to_the_core_version_and_target() {
    let compatibility = HostCompatibility {
        core_version: "1.2.3".into(),
        target: "aarch64-apple-darwin".into(),
        protocol_version: 2,
        offline_directory: None,
    };
    assert_eq!(
        official_registry_url("a4n/project", &compatibility)
            .unwrap()
            .as_str(),
        "https://raw.githubusercontent.com/a4n/project/refs/heads/a4n-capability-registry/v1.2.3/capabilities-aarch64-apple-darwin.signed.json"
    );
    assert!(official_registry_url("a4n/../project", &compatibility).is_err());
}

#[tokio::test]
async fn signed_index_snapshot_receives_exact_index_bytes_in_one_request() {
    let index = "{\n  \"title\": \"镜头\"\n}\n";
    let signature = "fixture signature\n";
    let body =
        serde_json::to_vec(&serde_json::json!({"index": index, "signature": signature})).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 2048];
        let length = stream.read(&mut request).unwrap();
        assert!(request[..length].starts_with(b"GET /index.signed.json HTTP/1.1"));
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .unwrap();
        stream.write_all(&body).unwrap();
    });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let received = download_signed_index(
        &client,
        Url::parse(&format!("http://{address}/index.signed.json")).unwrap(),
    )
    .await;
    server.join().unwrap();
    let received = received.unwrap();
    assert_eq!(received.bytes, index.as_bytes());
    assert_eq!(received.signature, signature);
}

#[tokio::test]
async fn index_download_enforces_limit_without_content_length() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 2048];
        stream.read(&mut request).unwrap();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n123456789")
            .unwrap();
    });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let result = download_limited(
        &client,
        Url::parse(&format!("http://{address}/index")).unwrap(),
        8,
    )
    .await;
    server.join().unwrap();
    assert!(result.unwrap_err().to_string().contains("大小限制"));
}

#[tokio::test]
async fn index_download_does_not_follow_redirects() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 2048];
        stream.read(&mut request).unwrap();
        stream.write_all(b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/private\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
    });
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(download_redirect_policy())
        .build()
        .unwrap();
    let result = download_limited(
        &client,
        Url::parse(&format!("http://{address}/index?token=private")).unwrap(),
        100,
    )
    .await;
    server.join().unwrap();
    let error = result.unwrap_err().to_string();
    assert!(error.contains("302"));
    assert!(!error.contains("private"));
}

#[test]
fn release_redirect_allows_only_the_single_https_asset_hop() {
    let release =
        Url::parse("https://github.com/a4n/repo/releases/download/v1.2.3/capabilities.json")
            .unwrap();
    let asset =
        Url::parse("https://release-assets.githubusercontent.com/file?token=opaque").unwrap();
    assert!(is_release_asset_redirect(
        std::slice::from_ref(&release),
        &asset
    ));
    assert!(!is_release_asset_redirect(
        &[release.clone(), asset.clone()],
        &asset
    ));
    for source in [
        "https://github.com/a4n/repo/blob/main/index.json",
        "https://other.invalid/a4n/repo/releases/download/v1.2.3/capabilities.json",
    ] {
        assert!(!is_release_asset_redirect(
            &[Url::parse(source).unwrap()],
            &asset
        ));
    }
    for target in [
        "http://release-assets.githubusercontent.com/file",
        "https://release-assets.githubusercontent.com:444/file",
        "https://release-assets.githubusercontent.com.invalid/file",
        "https://user@release-assets.githubusercontent.com/file",
    ] {
        assert!(!is_release_asset_redirect(
            std::slice::from_ref(&release),
            &Url::parse(target).unwrap(),
        ));
    }
}
