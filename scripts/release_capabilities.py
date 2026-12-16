#!/usr/bin/env python3
"""Stage and sign one release archive per optional capability owner."""

import argparse
import base64
import filecmp
import hashlib
import json
import os
import re
import shutil
import stat
import subprocess
import tarfile
import tempfile
import time
from functools import cache
from pathlib import Path
from zipfile import ZIP_STORED, ZipFile, ZipInfo

from checks.package_size import archive_info, inventory

ROOT = Path(__file__).resolve().parent.parent
PUBLIC_KEY = ROOT / "crates/process/a4n-process-catalog/capability-package.pub"
MANIFEST = "package-manifest.json"
REQUIRED_CORE_LIBRARIES = "required-core-libraries.json"
MAX_INDEX_BYTES = 4 * 1024 * 1024
MAX_SIGNATURE_BYTES = 4096
MAX_SNAPSHOT_BYTES = 2 * (MAX_INDEX_BYTES + MAX_SIGNATURE_BYTES) + 128
CORE_LIBRARY_NAME = re.compile(r"(?:liba4n_db\.(?:so|dylib)|a4n_db\.dll|(?:lib)?std-[0-9a-f]+\.(?:so|dylib|dll))", re.I)
TARGET_PLATFORMS = {
    "x86_64-unknown-linux-gnu": "linux-x86_64",
    "x86_64-pc-windows-msvc": "windows-x86_64",
    "aarch64-apple-darwin": "macos-aarch64",
}
INSTALLER_FORMATS = {
    "linux-x86_64": (".deb", ".rpm"),
    "windows-x86_64": (".msi",),
    "macos-aarch64": (".dmg",),
}
DELIVERY_SETS = ("core", "novel", "ai-workflow", "manga", "video", "media", "full")


def release_manifest(*arguments, capture=False, source=ROOT):
    return subprocess.run(
        ["ruby", source / "scripts/release_manifest.rb", *arguments], cwd=source,
        check=True, text=True, stdout=subprocess.PIPE if capture else None,
    ).stdout


def plan_for(target, package_set):
    return json.loads(release_manifest(
        "bundle-plan", "--target", target, "--package-set", package_set, capture=True,
    ))


def binary_payloads(owner, target, extension):
    return {
        **{f"bin/{name}{extension}": f"{name}-{target}{extension}" for name in owner["binaries"]},
        **{f"bin/services/{name}{extension}": f"{name}{extension}" for name in owner["external_binaries"]},
        **{f"bin/services/{name}": name for name in owner["runtime_files"]},
    }


def package_owners(plan, owned_package):
    packages = plan["packages"]
    if owned_package is None:
        return packages
    if owned_package not in packages:
        raise ValueError(f"the selection does not contain optional owner {owned_package}")
    return {owned_package: packages[owned_package]}


def copy_payload(source, destination):
    if not source.is_file() or not source.stat().st_size:
        raise ValueError(f"missing or empty release payload: {source}")
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, destination)


def runtime_dependencies(target, path):
    if target.endswith("-linux-gnu"):
        output = subprocess.check_output(["readelf", "-d", path], text=True)
        names = re.findall(r"\(NEEDED\).*?\[([^\]]+)\]", output)
    elif target.endswith("-apple-darwin"):
        output = subprocess.check_output(["otool", "-L", path], text=True)
        names = [line.strip().partition(" (compatibility version ")[0]
                 for line in output.splitlines() if line.startswith("\t")]
    else:
        sysroot = subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip()
        reader = Path(sysroot) / "lib" / "rustlib" / target / "bin" / "llvm-readobj.exe"
        output = subprocess.check_output([reader, "--coff-imports", path], text=True)
        names = re.findall(r"^\s+Name: ([^\r\n]+)", output, re.M)
    basenames = {name.replace("\\", "/").rsplit("/", 1)[-1] for name in names}
    return {name.lower() for name in basenames if CORE_LIBRARY_NAME.fullmatch(name)}


def core_library_files(directory):
    return {path.name.lower(): path for path in directory.iterdir()
            if path.is_file() and CORE_LIBRARY_NAME.fullmatch(path.name)}


def core_library_digests(directory):
    return {path.name: archive_info(path)["sha256"] for path in core_library_files(directory).values()}


def required_core_libraries(programs, core_libraries, imports):
    pending = list(programs)
    inspected = set()
    required = {}
    while pending:
        program = pending.pop()
        if program in inspected:
            continue
        inspected.add(program)
        for name in sorted(imports(program)):
            dependency = core_libraries.get(name)
            if dependency is None:
                raise ValueError(f"{program.name} requires missing Core library {name}")
            required[dependency.name] = dependency
            pending.append(dependency)
    return required


def verify_linux_runtime_links(binary, libraries, runtime_dir=None):
    env = {key: value for key, value in os.environ.items() if not key.startswith("LD_")}
    env["LC_ALL"] = "C"
    if runtime_dir is not None:
        env["LD_LIBRARY_PATH"] = str(runtime_dir.resolve())
    result = subprocess.run(["ldd", "-r", binary], env=env, text=True, capture_output=True, check=False)
    output = result.stdout + result.stderr
    errors = [line.strip() for line in output.splitlines()
              if "undefined symbol:" in line or "=> not found" in line]
    if result.returncode or errors:
        detail = errors[0] if errors else output.strip()
        raise ValueError(f"{binary.name} cannot load the staged runtime: {detail}")
    resolved = dict(re.findall(r"^\s*(\S+) => (.+) \(0x[0-9a-f]+\)\s*$", result.stdout, re.M))
    for name, path in libraries.items():
        if name not in resolved or Path(resolved[name]).resolve() != path.resolve():
            raise ValueError(f"{binary.name} does not load the staged Core library {name}")


def verify_linux_desktop_runtime(target, runtime_dir, host, programs):
    if not target.endswith("-linux-gnu"):
        raise ValueError("desktop ELF verification requires a Linux GNU target")
    core_libraries = core_library_files(runtime_dir)

    @cache
    def imports(path):
        return runtime_dependencies(target, path)

    verify_linux_runtime_links(host, required_core_libraries([host], core_libraries, imports))
    for program in programs:
        required = required_core_libraries([program], core_libraries, imports)
        if required:
            verify_linux_runtime_links(program, required, None if program.name == "a4n-migration" else runtime_dir)


def stage(plan, target, binaries_dir, output, *, owned_package=None):
    core_libraries = core_library_files(binaries_dir)
    packages = package_owners(plan, owned_package)

    @cache
    def imports(path):
        return runtime_dependencies(target, path)

    @cache
    def digest(path):
        with path.open("rb") as stream:
            return hashlib.file_digest(stream, "sha256").hexdigest()

    output.mkdir(parents=True)
    for package_id, owner in packages.items():
        root = output / package_id
        root.mkdir()
        payloads = binary_payloads(owner, target, plan["binary_extension"])
        required = required_core_libraries(
            (binaries_dir / name for name in payloads.values()), core_libraries, imports,
        )
        for relative, name in payloads.items():
            binary = binaries_dir / name
            if target.endswith("-linux-gnu") and imports(binary):
                verify_linux_runtime_links(
                    binary, required_core_libraries([binary], core_libraries, imports), binaries_dir,
                )
            copy_payload(binary, root / relative)
        fingerprints = {name: digest(library) for name, library in required.items()}
        (root / REQUIRED_CORE_LIBRARIES).write_text(json.dumps(fingerprints, sort_keys=True) + "\n", encoding="utf-8")


def sign_file(path, public_key):
    subprocess.run(["cargo", "tauri", "signer", "sign", path], cwd=ROOT,
                   check=True, stdout=subprocess.DEVNULL)
    signature = Path(f"{path}.sig")
    signature.write_bytes(base64.b64decode(signature.read_bytes().strip(), validate=True))
    verify_file(path, signature, public_key)


def verify_file(path, signature, public_key):
    subprocess.run(["minisign", "-V", "-H", "-q", "-p", public_key, "-m", path, "-x", signature],
                   check=True)


def read_bounded(path, limit):
    with path.open("rb") as stream:
        data = stream.read(limit + 1)
    if not 0 < len(data) <= limit:
        raise ValueError(f"invalid signed metadata size: {path.name}")
    return data


def verify_index(source, index, public_key):
    source_signature = source.with_name(f"{source.name}.sig")
    if source.name.endswith(".signed.json"):
        snapshot = json.loads(read_bounded(source, MAX_SNAPSHOT_BYTES))
        if (not isinstance(snapshot, dict) or set(snapshot) != {"index", "signature"}
                or not all(isinstance(value, str) for value in snapshot.values())):
            raise ValueError("invalid signed registry snapshot")
        data = snapshot["index"].encode("utf-8")
        signature = snapshot["signature"].encode("utf-8")
    else:
        data = read_bounded(source, MAX_INDEX_BYTES)
        signature = read_bounded(source_signature, MAX_SIGNATURE_BYTES)
    if not 0 < len(data) <= MAX_INDEX_BYTES or not 0 < len(signature) <= MAX_SIGNATURE_BYTES:
        raise ValueError("invalid signed index size")
    index.write_bytes(data)
    index_signature = index.with_name(f"{index.name}.sig")
    index_signature.write_bytes(signature)
    verify_file(index, index_signature, public_key)
    return json.loads(data)


def archive_bundle(source, manifest, archive, binary_paths, *, store_for_installer=False):
    if store_for_installer:
        compression = ZIP_STORED
    else:
        try:
            from zipfile import ZIP_ZSTANDARD
        except ImportError as error:
            raise ValueError("sealing capability archives requires Python 3.14 with Zstandard ZIP support") from error
        compression = ZIP_ZSTANDARD
    members = [entry["path"] for entry in manifest["files"]] + [MANIFEST, f"{MANIFEST}.sig"]
    if len(members) > 50_000 or sum((source / name).stat().st_size for name in members) > 2 * 1024**3:
        raise ValueError(f"package exceeds the installed archive limits: {archive.name}")
    with ZipFile(archive, "x", compression=compression) as bundle:
        for name in members:
            entry = ZipInfo(name)
            entry.create_system = 3
            entry.compress_type = compression
            if not store_for_installer:
                entry.compress_level = 19
            entry.external_attr = (stat.S_IFREG | (0o755 if name in binary_paths else 0o644)) << 16
            with (source / name).open("rb") as contents, bundle.open(entry, "w") as destination:
                shutil.copyfileobj(contents, destination)
    if archive.stat().st_size > 512 * 1024**2:
        raise ValueError(f"package exceeds the download limit: {archive.name}")


def seal(plan, target, package_set, payloads, modules, output, base_url, public_key, expires_at,
         *, store_for_installer=False, update=None):
    output.mkdir(parents=True, exist_ok=True)
    packages = plan["packages"]
    if not packages:
        raise ValueError("the selection contains no optional packages")
    core_version = plan["version"]
    version = core_version
    with tempfile.TemporaryDirectory(dir=output, prefix=".capability-release-") as directory:
        work = Path(directory).resolve()
        assets = work / "assets"
        assets.mkdir()
        index_args = []
        if update is not None:
            baseline, selected_owner, version = update
            if not selected_owner or not version.strip() or store_for_installer:
                raise ValueError("an online update must select one optional owner and its package version")
            packages = package_owners(plan, selected_owner)
            base_index = work / "base-index.json"
            previous = verify_index(baseline, base_index, public_key)
            previous_timestamp = previous.get("generated_at") if isinstance(previous, dict) else None
            if type(previous_timestamp) is not int or not 0 <= previous_timestamp <= time.time():
                raise ValueError("invalid base capability index timestamp")
        receipts = []
        reports = {}
        for package_id, owner in packages.items():
            source = work / package_id
            source.mkdir()
            binaries = binary_payloads(owner, target, plan["binary_extension"])
            for relative in binaries:
                copy_payload(payloads / package_id / relative, source / relative)
            for name in owner["external_binaries"]:
                copy_payload(ROOT / "tools" / name / "LICENSE", source / f"licenses/{name}.txt")
            for module in owner["frontend"]:
                relative = f"frontend/{module}/module.js"
                copy_payload(modules / relative, source / relative)
            if owner["prompts"]:
                shutil.copytree(ROOT / "prompts", source / "prompts", ignore=shutil.ignore_patterns(".*"))
                if not (source / "prompts/_registry.yaml").is_file():
                    raise ValueError("missing prompt registry")
            manifest_path = source / MANIFEST
            release_manifest(
                "bundle-manifest", "--package-root", source, "--package-set", package_set,
                "--target", target,
                "--capability-only", "--owned-package", package_id, "--require-frontend-modules",
                "--required-core-libraries", payloads / package_id / REQUIRED_CORE_LIBRARIES,
                "--version", version, "--output", manifest_path,
            )
            sign_file(manifest_path, public_key)
            manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
            archive = assets / f"capability-{target}-{package_id}.zip"
            archive_bundle(source, manifest, archive, set(binaries) - {
                f"bin/services/{name}" for name in owner["runtime_files"]
            }, store_for_installer=store_for_installer)
            archive_metadata = archive_info(archive)
            if update is not None:
                name = f"{archive.stem}-{archive_metadata['sha256']}.zip"
                archive = archive.rename(archive.with_name(name))
            sign_file(archive, public_key)
            if update is None:
                report = inventory(source)
                report["archive"] = archive_metadata
                reports[package_id] = report
            receipts.append({
                "manifest": str(manifest_path), "archive": str(archive),
                "url": f"{base_url.rstrip('/')}/{archive.name}",
            })
        receipt_path = work / "receipts.json"
        receipt_path.write_text(json.dumps(receipts), encoding="utf-8")
        index = assets / f"capabilities-{target}.json"
        if update is not None:
            generated_at = max(int(time.time()), previous_timestamp + 1)
            index_args = ["--base-index", base_index, "--generated-at", str(generated_at)]
        release_manifest(
            "capability-index", "--manifest", receipt_path, "--target", target,
            "--version", core_version, "--expires-at", str(expires_at), "--output", index,
            *index_args,
        )
        sign_file(index, public_key)
        if update is None:
            (assets / f"capability-sizes-{target}.json").write_text(
                json.dumps(reports, ensure_ascii=False, indent=2) + "\n", encoding="utf-8",
            )
        for artifact in sorted(assets.iterdir(), key=lambda path: path.name.startswith("capabilities-")):
            artifact.replace(output / artifact.name)


def measure_installers(target, directory):
    installers = {}
    for suffix in INSTALLER_FORMATS[TARGET_PLATFORMS[target]]:
        paths = sorted(directory.glob(f"*{suffix}"))
        if len(paths) != 1:
            raise ValueError(f"expected one {suffix} installer in {directory}, found {len(paths)}")
        installers[suffix[1:]] = archive_info(paths[0])
    return installers


def measure_delivery(target, installer_dir, assets, offline_installers=None):
    installers = measure_installers(target, installer_dir)
    sizes_path = assets / f"capability-sizes-{target}.json"
    sizes = json.loads(sizes_path.read_text(encoding="utf-8"))
    full = plan_for(target, "full")
    if sizes.keys() != full["packages"].keys():
        raise ValueError(f"optional size report does not cover the full closure: {sizes_path}")
    for owner, size in sizes.items():
        expected = f"capability-{target}-{owner}.zip"
        archive = size["archive"]
        if archive["name"] != expected or (assets / expected).stat().st_size != archive["bytes"]:
            raise ValueError(f"optional size report does not match {expected}")

    selections = {}
    for package_set in DELIVERY_SETS:
        owners = list((full if package_set == "full" else plan_for(target, package_set))["packages"])
        zip_bytes = sum(sizes[owner]["archive"]["bytes"] for owner in owners)
        selections[package_set] = {
            "optional_owners": owners,
            "optional_zip_bytes": zip_bytes,
            "optional_file_bytes": sum(sizes[owner]["file_bytes"] for owner in owners),
            "download_bytes": {kind: installer["bytes"] + zip_bytes for kind, installer in installers.items()},
        }
    report = {
        "schema_version": 1,
        "target": target,
        "core_version": full["version"],
        "installers": installers,
        "selections": selections,
    }
    if offline_installers is not None:
        report["full_offline_installers"] = measure_installers(target, offline_installers)
    return report


def check_delivery_growth(report, baseline):
    if (report["schema_version"] != baseline["schema_version"] or report["target"] != baseline["target"]
            or report["selections"].keys() != baseline["selections"].keys()
            or report["installers"].keys() != baseline["installers"].keys()):
        raise ValueError("incompatible desktop delivery size baseline")
    sizes = [(name, selection["download_bytes"], baseline["selections"][name]["download_bytes"])
             for name, selection in report["selections"].items()]
    previous_offline = baseline.get("full_offline_installers", {})
    if previous_offline:
        offline = report.get("full_offline_installers", {})
        if offline.keys() != previous_offline.keys():
            raise ValueError("incompatible full offline installer size baseline")
        sizes.append(("full-offline", {kind: entry["bytes"] for kind, entry in offline.items()},
                      {kind: entry["bytes"] for kind, entry in previous_offline.items()}))
    regressions = []
    for name, downloads, previous in sizes:
        for kind, size in downloads.items():
            before = previous[kind]
            allowance = max(1024**2, before // 50)
            if size - before > allowance:
                regressions.append(
                    f"{name} ({kind}): {before:,} -> {size:,} bytes, allowance {allowance:,} bytes"
                )
    return regressions


def verify_full_offline_files(target, directory, assets, runtime_dir):
    index = f"capabilities-{target}.json"
    owners = plan_for(target, "full")["packages"]
    expected = {index, f"{index}.sig", *(f"capability-{target}-{owner}.zip" for owner in owners)}
    if directory.is_symlink() or not directory.is_dir() or {entry.name for entry in directory.iterdir()} != expected:
        raise ValueError("the installer does not contain the full offline capability layout")
    for name in sorted(expected):
        path = directory / name
        if path.is_symlink() or not path.is_file() or not filecmp.cmp(path, assets / name, shallow=False):
            raise ValueError(f"the installer differs from the signed offline payload: {name}")
    packages = json.loads((directory / index).read_text(encoding="utf-8"))["packages"]
    if sorted(package["id"] for package in packages) != sorted(owners):
        raise ValueError("the signed index does not cover the full offline capability layout")
    verify_core_requirements(packages, core_library_digests(runtime_dir))


def verify_core_requirements(packages, core_libraries):
    for package in packages:
        package_id = package["id"]
        requirements = package.get("required_core_libraries")
        if not isinstance(requirements, dict):
            raise ValueError(f"the signed index omits Core library requirements for {package_id}")
        for library, digest in requirements.items():
            if core_libraries.get(library) != digest:
                raise ValueError(f"offline package {package_id} requires a different Core library: {library}")


def embed_offline(target, assets, core, public_key, package_set=None):
    manifest_path = core / "release-manifest.json"
    release_manifest("verify", "--package-root", core, "--package-set", "core", "--manifest", manifest_path)
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    if manifest["target"] not in (target, TARGET_PLATFORMS[target]):
        raise ValueError("the Core layout targets a different platform")
    libraries = {entry["name"]: entry["sha256"] for entry in manifest["runtime_files"]
                 if CORE_LIBRARY_NAME.fullmatch(entry["name"])}
    stage_offline(target, assets, core / "capabilities", public_key, manifest, libraries, package_set)


def stage_offline(target, assets, destination, public_key, compatibility, core_libraries, package_set=None):
    name = f"capabilities-{target}.json"
    if destination.exists():
        raise ValueError("the layout already contains offline capabilities")
    with tempfile.TemporaryDirectory(dir=destination.parent, prefix=".offline-capabilities-") as directory:
        work = Path(directory)
        index_path = work / name
        signature = work / f"{name}.sig"
        copy_payload(assets / name, index_path)
        copy_payload(assets / signature.name, signature)
        verify_file(index_path, signature, public_key)
        index = json.loads(index_path.read_text(encoding="utf-8"))
        if (index["target"] != target or index["core_version"] != compatibility["version"]
                or index["protocol_version"] != compatibility["protocol_version"]
                or index["expires_at"] <= time.time()):
            raise ValueError("the signed index is incompatible with the Core layout")
        packages = {package["id"]: package for package in index["packages"]}
        if not packages or len(packages) != len(index["packages"]):
            raise ValueError("the offline capability index has invalid owner entries")
        plan = plan_for(target, ",".join(packages))
        if set(packages) != set(plan["packages"]):
            raise ValueError("the offline capability index does not contain its dependency closure")
        owners = packages.keys() if package_set is None else plan_for(target, package_set)["packages"].keys()
        if not owners or not owners <= packages.keys():
            raise ValueError("the signed index does not cover the selected optional dependency closure")
        verify_core_requirements((packages[package_id] for package_id in owners), core_libraries)
        if owners != packages.keys():
            (work / "selection.json").write_text(json.dumps(sorted(owners)) + "\n", encoding="utf-8")
        for package_id in owners:
            package = packages[package_id]
            name = f"capability-{target}-{package_id}.zip"
            archive = work / name
            copy_payload(assets / name, archive)
            with archive.open("rb") as stream:
                if hashlib.file_digest(stream, "sha256").hexdigest() != package["archive_sha256"]:
                    raise ValueError(f"archive hash does not match the signed index: {name}")
            signature = work / f"{name}.sig"
            signature.write_text(package["archive_signature"], encoding="utf-8")
            verify_file(archive, signature, public_key)
            signature.unlink()
        work.rename(destination)


def archive_web_host(target, binaries, frontend, output):
    selected = json.loads(release_manifest("selection", "--package-set", "core", capture=True))
    version = plan_for(target, "core")["version"]
    platform = TARGET_PLATFORMS[target]
    if platform.startswith("windows"):
        extension, database, standard = ".exe", "a4n_db.dll", ("std-*.dll", "libstd-*.dll")
    elif platform.startswith("macos"):
        extension, database, standard = "", "liba4n_db.dylib", ("libstd-*.dylib",)
    else:
        extension, database, standard = "", "liba4n_db.so", ("libstd-*.so",)
    libraries = sorted({path for pattern in standard for path in binaries.glob(pattern)})
    if not libraries:
        raise ValueError("the prepared binaries omit the Rust shared standard library")
    if not (frontend / "index.html").is_file():
        raise ValueError("the Core frontend has no index.html")
    output.mkdir(parents=True, exist_ok=True)
    name = f"a4n-server-{version}-{target}"
    with tempfile.TemporaryDirectory(dir=output, prefix=".web-host-") as directory:
        work = Path(directory)
        core = work / name
        for binary in selected["tools"]:
            destination = core / "bin" / f"{binary}{extension}"
            copy_payload(binaries / f"{binary}-{target}{extension}", destination)
            destination.chmod(0o755)
        for library in [binaries / database, *libraries]:
            copy_payload(library, core / "bin/services" / library.name)
        shutil.copytree(frontend, core / "static")
        (core / "README.txt").write_text(
            "A4N Core Web Host\n\n"
            "Configure A4N_DATABASE_URL and A4N_JWT_SECRET for this installation.\n"
            f"From this directory, run bin/a4n{extension} local start.\n"
            f"Use bin/a4n{extension} local stop to stop it.\n"
            "To add capabilities, open the server's package settings or use a4n package available.\n",
            encoding="utf-8",
        )
        manifest = core / "release-manifest.json"
        release_manifest(
            "generate", "--package-root", core, "--target", platform, "--package", "a4n-server",
            "--package-set", "core", "--output", manifest,
        )
        release_manifest("verify", "--package-root", core, "--package-set", "core", "--manifest", manifest)
        archive = work / f"{name}.tar.gz"
        with tarfile.open(archive, "w:gz", compresslevel=9) as stream:
            stream.add(core, arcname=name)
        archive.replace(output / archive.name)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", required=True, choices=TARGET_PLATFORMS)
    parser.add_argument("--package-set", default="full")
    subcommands = parser.add_subparsers(dest="action", required=True)
    prepare = subcommands.add_parser("stage")
    prepare.add_argument("--binaries-dir", type=Path, required=True)
    prepare.add_argument("--output", type=Path, required=True)
    prepare.add_argument("--owned-package", help="stage only this optional owner from the selected closure")
    signing = subcommands.add_parser("seal")
    signing.add_argument("--payloads", type=Path, required=True)
    signing.add_argument("--modules", type=Path, required=True)
    signing.add_argument("--output", type=Path, required=True)
    signing.add_argument("--base-url", required=True)
    signing.add_argument("--expires-at", type=int, required=True)
    signing.add_argument("--store-for-installer", action="store_true",
                         help="leave ZIP entries uncompressed for an offline installer with outer compression")
    signing.add_argument("--base-index", type=Path, help="previous signed online index for a single-owner update")
    signing.add_argument("--owned-package", help="owner to update within the selected closure")
    signing.add_argument("--package-version", help="version of the updated package")
    measurement = subcommands.add_parser("measure-delivery")
    measurement.add_argument("--installers", type=Path, required=True)
    measurement.add_argument("--offline-installers", type=Path)
    measurement.add_argument("--assets", type=Path, required=True)
    measurement.add_argument("--baseline", type=Path)
    measurement.add_argument("--regression-reason", default="")
    offline = subcommands.add_parser("embed-offline")
    offline.add_argument("--assets", type=Path, required=True)
    offline.add_argument("--package-set", dest="offline_package_set")
    offline.add_argument("--binaries-dir", type=Path, help="prepared desktop programs and their Core libraries")
    layout = offline.add_mutually_exclusive_group(required=True)
    layout.add_argument("--core", type=Path)
    layout.add_argument("--desktop-resources", type=Path)
    web = subcommands.add_parser("web-host")
    web.add_argument("--binaries-dir", type=Path, required=True)
    web.add_argument("--frontend", type=Path, required=True)
    web.add_argument("--output", type=Path, required=True)
    linux_runtime = subcommands.add_parser("verify-linux-desktop-runtime")
    linux_runtime.add_argument("--runtime-dir", type=Path, required=True)
    linux_runtime.add_argument("--host", type=Path, required=True)
    linux_runtime.add_argument("programs", type=Path, nargs="+")
    verify_offline = subcommands.add_parser("verify-full-offline-files")
    verify_offline.add_argument("--directory", type=Path, required=True)
    verify_offline.add_argument("--assets", type=Path, required=True)
    verify_offline.add_argument("--runtime-dir", type=Path, required=True)
    args = parser.parse_args()
    try:
        if args.action == "verify-linux-desktop-runtime":
            verify_linux_desktop_runtime(args.target, args.runtime_dir, args.host, args.programs)
            return
        if args.action == "verify-full-offline-files":
            verify_full_offline_files(args.target, args.directory, args.assets, args.runtime_dir)
            return
        if args.action == "measure-delivery":
            report = measure_delivery(args.target, args.installers, args.assets, args.offline_installers)
            if args.baseline is not None:
                baseline = json.loads(args.baseline.read_text(encoding="utf-8"))
                regressions = check_delivery_growth(report, baseline)
                report["baseline_core_version"] = baseline["core_version"]
                if regressions:
                    report["regressions"] = regressions
                    report["regression_reason"] = args.regression_reason.strip()
            output = args.assets / f"delivery-sizes-{args.target}.json"
            output.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
            if report.get("regressions") and not report["regression_reason"]:
                raise ValueError("desktop delivery size grew:\n" + "\n".join(report["regressions"]))
            return
        if args.action == "embed-offline":
            if args.core is not None:
                embed_offline(args.target, args.assets, args.core, PUBLIC_KEY, args.offline_package_set)
            else:
                if args.binaries_dir is None:
                    raise ValueError("--desktop-resources requires --binaries-dir for Core library verification")
                libraries = core_library_digests(args.binaries_dir)
                stage_offline(args.target, args.assets, args.desktop_resources / "capabilities",
                              PUBLIC_KEY, plan_for(args.target, "core"), libraries, args.offline_package_set)
            return
        if args.action == "web-host":
            archive_web_host(args.target, args.binaries_dir, args.frontend, args.output)
            return
        plan = plan_for(args.target, args.package_set)
        if args.action == "stage":
            stage(plan, args.target, args.binaries_dir, args.output, owned_package=args.owned_package)
        else:
            if args.expires_at <= time.time():
                raise ValueError("the capability index expiry must be in the future")
            update = (args.base_index, args.owned_package, args.package_version)
            if any(value is not None for value in update) and not all(update):
                raise ValueError("--base-index, --owned-package and --package-version are required together")
            config = json.loads((ROOT / "crates/host/a4n-tauri/tauri.conf.json").read_text(encoding="utf-8"))
            updater_key = base64.b64decode(config["plugins"]["updater"]["pubkey"], validate=True)
            if updater_key.strip() != PUBLIC_KEY.read_bytes().strip():
                raise ValueError("desktop updater and capability signing keys do not match")
            seal(plan, args.target, args.package_set, args.payloads, args.modules, args.output,
                 args.base_url, PUBLIC_KEY, args.expires_at, store_for_installer=args.store_for_installer,
                 update=update if all(update) else None)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"capability release failed: {error}\n")


if __name__ == "__main__":
    main()
