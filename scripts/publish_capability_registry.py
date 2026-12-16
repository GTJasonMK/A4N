#!/usr/bin/env python3
"""Verify public release assets and advance the official capability registry."""

import argparse
import json
import re
import subprocess
import tempfile
import time
from pathlib import Path
from zipfile import BadZipFile, ZipFile

import release_capabilities as release

REGISTRY_REF = "refs/heads/a4n-capability-registry"
MAX_ARCHIVE_BYTES = 512 * 1024**2


def run(*command, cwd=None, capture=False):
    return subprocess.run(command, cwd=cwd, text=True, check=True,
                          stdout=subprocess.PIPE if capture else None).stdout


def validate_tag(value, pattern):
    if not re.fullmatch(pattern, value):
        raise ValueError(f"invalid release tag: {value}")


def github_release(repo, tag):
    return json.loads(run("gh", "release", "view", tag, "--repo", repo,
                          "--json", "tagName,isDraft,isPrerelease,assets", capture=True))


def checkout_registry(repo, directory):
    run("git", "init", "--quiet", directory)
    run("git", "remote", "add", "origin", f"https://github.com/{repo}.git", cwd=directory)
    ref = subprocess.run(["git", "ls-remote", "--exit-code", "origin", REGISTRY_REF],
                         cwd=directory, stdout=subprocess.DEVNULL, check=False)
    if ref.returncode == 2:
        return
    ref.check_returncode()
    run("git", "fetch", "--quiet", "--depth=1", "origin", REGISTRY_REF, cwd=directory)
    run("git", "checkout", "--quiet", "--detach", "FETCH_HEAD", cwd=directory)


def packages_by_owner(index):
    entries = index["packages"]
    packages = {}
    for entry in entries:
        owner = entry["id"]
        if not re.fullmatch(r"[a-z0-9-]+", owner) or owner in packages:
            raise ValueError("invalid or duplicate owner in signed registry index")
        packages[owner] = entry
    return packages


def verify_archive(archive, public_key, work):
    signature = archive.with_name(f"{archive.name}.sig")
    if not 0 < archive.stat().st_size <= MAX_ARCHIVE_BYTES:
        raise ValueError(f"invalid archive size: {archive.name}")
    release.read_bounded(signature, release.MAX_SIGNATURE_BYTES)
    release.verify_file(archive, signature, public_key)
    manifest = work / release.MANIFEST
    manifest_signature = work / f"{release.MANIFEST}.sig"
    with ZipFile(archive) as bundle:
        names = bundle.namelist()
        for path, limit in ((manifest, release.MAX_INDEX_BYTES),
                            (manifest_signature, release.MAX_SIGNATURE_BYTES)):
            if names.count(path.name) != 1 or not 0 < bundle.getinfo(path.name).file_size <= limit:
                raise ValueError(f"invalid signed manifest in {archive.name}")
            path.write_bytes(bundle.read(path.name))
    release.verify_file(manifest, manifest_signature, public_key)
    return manifest


def prepare_snapshot(assets, installed, target, core_version, base_url, core_source, work, *, update):
    index_name = f"capabilities-{target}.json"
    saved_index = work / index_name
    key = core_source / release.PUBLIC_KEY.relative_to(release.ROOT)
    candidate = release.verify_index(assets / index_name, saved_index, key)
    now = int(time.time())
    if (candidate["target"] != target or candidate["core_version"] != core_version
            or not 0 <= candidate["generated_at"] <= now < candidate["expires_at"]):
        raise ValueError("candidate index does not match this Core, platform or publication time")
    plan = json.loads(release.release_manifest("bundle-plan", "--target", target,
                                              "--package-set", "core", capture=True, source=core_source))
    if plan["version"] != core_version or plan["protocol_version"] != candidate["protocol_version"]:
        raise ValueError("signed registry does not match the Core release source")

    packages = packages_by_owner(candidate)
    selected = packages.keys()
    generator_args = []
    if installed.exists():
        baseline_file = work / "baseline.json"
        baseline = release.verify_index(installed, baseline_file, key)
        compatibility = ("core_version", "target", "schema_version", "protocol_version")
        if any(baseline[field] != candidate[field] for field in compatibility):
            raise ValueError("published registry is incompatible with the candidate index")
        if not update and baseline["generated_at"] > candidate["generated_at"]:
            return None, set()
        if baseline == candidate:
            if update and not any(record["archive_url"].startswith(f"{base_url}/") for record in packages.values()):
                raise ValueError("the active registry does not reference this capability release")
            return None, set()
        if not update:
            raise ValueError("the registry for this Core and target is already initialized")
        prior = packages_by_owner(baseline)
        selected = [owner for owner in packages if packages[owner] != prior.get(owner)]
        if prior.keys() != packages.keys() or len(selected) != 1:
            raise ValueError("an update must replace exactly one owner in the published registry")
        generator_args = ["--base-index", baseline_file]
    elif update:
        raise ValueError("publish the Core registry before promoting a capability update")

    receipts = []
    names = {index_name, f"{index_name}.sig"}
    for owner in selected:
        record = packages[owner]
        stem = f"capability-{target}-{owner}"
        if update:
            digest = record["archive_sha256"]
            if not re.fullmatch(r"[0-9a-f]{64}", digest):
                raise ValueError("updated archive SHA-256 is invalid")
            stem += f"-{digest}"
        archive = assets / f"{stem}.zip"
        expected_url = f"{base_url}/{archive.name}"
        if record["archive_url"] != expected_url:
            raise ValueError(f"archive URL is outside its publication release: {owner}")
        manifest_dir = work / owner
        manifest_dir.mkdir()
        manifest = verify_archive(archive, key, manifest_dir)
        receipts.append({"manifest": str(manifest), "archive": str(archive), "url": expected_url})
        names.update((archive.name, f"{archive.name}.sig"))
    receipt_file = work / "receipts.json"
    receipt_file.write_text(json.dumps(receipts), encoding="utf-8")
    rebuilt = work / "verified-index.json"
    release.release_manifest("capability-index", "--manifest", receipt_file, "--target", target,
                             "--version", core_version, "--generated-at", str(candidate["generated_at"]),
                             "--expires-at", str(candidate["expires_at"]), "--output", rebuilt,
                             *generator_args, source=core_source)
    if json.loads(rebuilt.read_bytes()) != candidate:
        raise ValueError("published archives and manifest signatures do not match the signed index")
    snapshot = json.dumps({
        "index": saved_index.read_bytes().decode("utf-8"),
        "signature": saved_index.with_name(f"{index_name}.sig").read_bytes().decode("utf-8"),
    }, ensure_ascii=False, separators=(",", ":")).encode("utf-8") + b"\n"
    return snapshot, names


def download_assets(repo, tag, directory, patterns):
    directory.mkdir()
    options = [value for pattern in patterns for value in ("--pattern", pattern)]
    run("gh", "release", "download", tag, "--repo", repo, "--dir", directory, *options)


def publish(repo, core_tag, core_source, work, *, update_tag=None, target=None):
    if not re.fullmatch(r"[a-zA-Z0-9_-][a-zA-Z0-9_.-]*/[a-zA-Z0-9_-][a-zA-Z0-9_.-]*", repo):
        raise ValueError("invalid GitHub repository")
    validate_tag(core_tag, r"v[0-9]+\.[0-9]+\.[0-9]+(?:[-+][A-Za-z0-9.+-]+)?")
    if (update_tag is None) != (target is None):
        raise ValueError("a capability update requires its release tag and target")
    if target is not None and target not in release.TARGET_PLATFORMS:
        raise ValueError("unsupported capability update target")
    if update_tag is not None:
        validate_tag(update_tag, r"capability-[A-Za-z0-9][A-Za-z0-9.-]*")
    core = github_release(repo, core_tag)
    if core["tagName"] != core_tag or core["isDraft"]:
        raise ValueError("the Core release must be public")
    update = update_tag is not None
    tag = update_tag if update else core_tag
    details = github_release(repo, tag) if update else core
    if update and (details["tagName"] != tag or not details["isPrerelease"]):
        raise ValueError("capability updates must use a separate prerelease")

    registry = work / "registry"
    checkout_registry(repo, registry)
    version_directory = registry / core_tag
    if version_directory.is_symlink():
        raise ValueError("invalid registry version directory")
    version_directory.mkdir(exist_ok=True)
    changed = []
    platforms = [target] if update else release.TARGET_PLATFORMS
    for platform in platforms:
        index_prefix = f"capabilities-{platform}"
        installed = version_directory / f"{index_prefix}.signed.json"
        if installed.is_symlink():
            raise ValueError("invalid registry snapshot path")
        assets = work / f"assets-{platform}"
        download_assets(repo, tag, assets, [f"{index_prefix}.json*", f"capability-{platform}-*.zip*"])
        check = work / f"verify-{platform}"
        check.mkdir()
        base_url = f"https://github.com/{repo}/releases/download/{tag}"
        snapshot, names = prepare_snapshot(assets, installed, platform, core_tag[1:], base_url,
                                          core_source, check, update=update)
        if snapshot is None:
            if update and details["isDraft"]:
                raise ValueError("the active registry references a draft capability release")
            continue
        if update:
            if {asset["name"] for asset in details["assets"]} != names:
                raise ValueError("the update release must contain only the verified archive, index and signatures")
            if details["isDraft"]:
                run("gh", "release", "edit", tag, "--repo", repo, "--draft=false", "--latest=false")
                public = github_release(repo, tag)
                if public["tagName"] != tag or public["isDraft"] or not public["isPrerelease"]:
                    raise ValueError("the verified capability release did not become a public prerelease")
                public_assets = work / "public-assets"
                download_assets(repo, tag, public_assets, sorted(names))
                for name in names:
                    if release.archive_info(public_assets / name) != release.archive_info(assets / name):
                        raise ValueError(f"published capability asset changed: {name}")
        installed.write_bytes(snapshot)
        changed.append(installed.relative_to(registry))
    if changed:
        run("git", "add", "--", *changed, cwd=registry)
        run("git", "-c", "user.name=A4N Capability Release", "-c", "user.email=release@users.noreply.github.com",
            "commit", "--quiet", "-m", f"Publish capability registry {tag}", cwd=registry)
        run("git", "push", "origin", f"HEAD:{REGISTRY_REF}", cwd=registry)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repository", required=True)
    parser.add_argument("--core-tag", required=True)
    parser.add_argument("--core-source", type=Path, required=True)
    parser.add_argument("--update-tag")
    parser.add_argument("--target", choices=release.TARGET_PLATFORMS)
    args = parser.parse_args()
    try:
        with tempfile.TemporaryDirectory(prefix="a4n-capability-registry-") as directory:
            publish(args.repository, args.core_tag, args.core_source.resolve(), Path(directory).resolve(),
                    update_tag=args.update_tag, target=args.target)
    except (OSError, ValueError, KeyError, TypeError, BadZipFile, subprocess.CalledProcessError) as error:
        parser.exit(1, f"capability registry publication failed: {error}\n")


if __name__ == "__main__":
    main()
