#!/usr/bin/env python3
"""Check cloud deployment error propagation and container build boundaries locally."""

from __future__ import annotations

import fcntl
import hashlib
import json
import os
import subprocess
import tarfile
import tempfile
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]
CLOUD = ROOT / "scripts/deploy/deploy-cloud.sh"
REMOTE = CLOUD.parent / "deploy-cloud/remote.sh"


class DeployCloudTest(unittest.TestCase):
    def stage_archive(
        self, root: Path, package_set: str, *, base_manifest: dict | None = None,
        updated_worker: str = "a4n-admin-worker",
    ) -> Path:
        selection = json.loads(subprocess.check_output(
            ["ruby", "scripts/release_manifest.rb", "selection", "--package-set", package_set],
            cwd=ROOT, text=True,
        ))
        paths = [f"bin/{binary}" for binary in selection["tools"]]
        target = root / "target"
        cached_release = target / "deploy-cloud/release"
        (cached_release / "bin/services").mkdir(parents=True)
        for relative in paths:
            binary = cached_release / relative
            marker = "# new worker\n" if base_manifest and relative == f"bin/{updated_worker}" else ""
            binary.write_text(f'#!/bin/sh\n{marker}exit "${{FIXTURE_MIGRATION_STATUS:-0}}"\n')
            binary.chmod(0o755)
        replace_database = base_manifest and updated_worker == "a4n-admin-worker"
        database = "bin/services/liba4n_db.so"
        (cached_release / database).write_text(
            "new Core database runtime" if replace_database else "fixture shared database library",
        )
        (cached_release / "bin/services/libstd-fixture.so").write_text("fixture standard library")
        (target / "release/deps").mkdir(parents=True)
        (target / "release/deps/liba4n_db.so").write_text("optional build overwrote the Cargo dylib")
        (root / "frontend").mkdir()
        (root / "frontend/index.html").write_text('<script src="/a4n/assets/main.js"></script>\n')
        (root / "prompts").mkdir()
        (root / "prompts/_registry.yaml").write_text("fixture: prompt registry\n")
        payloads = ["static"] if not base_manifest or replace_database else []
        release_payloads = ["static"]
        if "prompt" in selection["services"]:
            release_payloads.append("prompts")
            if not base_manifest:
                payloads.append("prompts")
        if "embedding-local" in selection["services"]:
            release_payloads.append("onnxruntime")
            if base_manifest:
                (cached_release / "bin/services/libonnxruntime.so.1").write_text("fixture ONNX Runtime")
            else:
                (root / "onnxruntime/lib").mkdir(parents=True)
                (root / "onnxruntime/lib/libonnxruntime.so").write_text("fixture ONNX Runtime")
        plan = {
            "release_paths": paths, "capability_packages": selection["packages"], "payloads": payloads,
            "release_payloads": release_payloads, "artifact_paths": [f"bin/{updated_worker}"],
            "base_release_id": "base",
            "replaceable_runtime_paths": [database] if replace_database else [],
        }
        (root / "plan.json").write_text(json.dumps(plan))
        (root / "state.json").write_text(json.dumps({
            "release_id": "base", "release_manifest": base_manifest,
        }))

        result = subprocess.run(
            ["bash", "-c", r'''
set -euo pipefail
root="$1"
mode="$2"
shift 2
source scripts/deploy/deploy-cloud.sh
DEPLOY_MODE="$mode"
DEPLOY_PLAN_PATH="$root/plan.json"
REMOTE_STATE_CACHE="$root/state.json"
PACKAGE_SET="$(plan_emit package-set)"
mapfile -t RELEASE_PATHS < <(plan_emit release-paths)
mapfile -t PLAN_PAYLOADS < <(plan_emit payloads)
mapfile -t RELEASE_PAYLOADS < <(plan_emit release-payloads)
FRONTEND_PACKAGE_DIST="$root/frontend"
PROMPTS_DIR="$root/prompts"
prepare_package
''', "test", str(root), "delta" if base_manifest else "full"],
            cwd=ROOT, text=True, capture_output=True, timeout=10,
            env=dict(os.environ, CARGO_TARGET_DIR=str(target), A4N_DEPLOY_ENV_FILE="/dev/null",
                     A4N_DEPLOY_HOST="fixture.invalid", A4N_DEPLOY_SSH_KEY="/unused",
                     A4N_DEPLOY_PUBLIC_ORIGIN="https://fixture.invalid", A4N_DEPLOY_BASE_PATH="/a4n",
                     A4N_ONNXRUNTIME_ROOT=str(root / "onnxruntime")),
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        return target / "deploy-cloud/a4n-deploy.tar.gz"

    def test_core_archive_and_delta_match_their_manifests(self) -> None:
        with tempfile.TemporaryDirectory(prefix="a4n-cloud-package-") as directory:
            root = Path(directory)
            core_archive = self.stage_archive(root / "core", "core")
            with tarfile.open(core_archive) as archive:
                manifest = json.load(archive.extractfile("./release-manifest.json"))
                files = {entry.name.removeprefix("./") for entry in archive if entry.isfile()}
                self.assertEqual(archive.extractfile("./bin/services/liba4n_db.so").read(),
                                 b"fixture shared database library")
            self.assertEqual(
                files,
                {entry["path"] for name in ("binaries", "tools", "runtime_files") for entry in manifest[name]}
                | {"release-manifest.json", "release-manifest.sha256", "static/index.html"},
            )
            self.assertEqual(manifest["services"], ["export"])
            self.assertEqual(manifest["shared_libraries"], ["libstd-fixture.so", "liba4n_db.so"])

            delta_archive = self.stage_archive(root / "delta", "core", base_manifest=manifest)
            with tarfile.open(delta_archive) as archive:
                delta = json.load(archive.extractfile("delta-manifest.json"))
                target = json.load(archive.extractfile("release-manifest.json"))
                self.assertEqual(
                    set(archive.getnames()),
                    {"delta-manifest.json", "release-manifest.json", "release-manifest.sha256",
                     "bin/a4n-admin-worker", "bin/services/liba4n_db.so", "static", "static/index.html"},
                )
                self.assertEqual({item["path"] for item in delta["files"]},
                                 {"bin/a4n-admin-worker", "bin/services/liba4n_db.so", "static"})
                expected = next(item for item in target["runtime_files"] if item["name"] == "liba4n_db.so")
                self.assertEqual(hashlib.sha256(archive.extractfile(expected["path"]).read()).hexdigest(), expected["sha256"])

    def test_manga_delta_carries_only_the_changed_worker(self) -> None:
        with tempfile.TemporaryDirectory(prefix="a4n-cloud-manga-delta-") as directory:
            root = Path(directory)
            package_set = "manga,embedding-local"
            original = self.stage_archive(root / "before", package_set)
            with tarfile.open(original) as archive:
                base = json.load(archive.extractfile("./release-manifest.json"))
            candidate = self.stage_archive(root / "after", package_set, base_manifest=base,
                                           updated_worker="a4n-manga-record-worker")
            with tarfile.open(candidate) as archive:
                delta = json.load(archive.extractfile("delta-manifest.json"))
                target = json.load(archive.extractfile("release-manifest.json"))
                self.assertEqual(delta["files"], [{"path": "bin/a4n-manga-record-worker", "kind": "file"}])
                self.assertEqual(set(archive.getnames()),
                                 {"delta-manifest.json", "release-manifest.json", "release-manifest.sha256",
                                  "bin/a4n-manga-record-worker"})
                self.assertEqual(base["runtime_files"], target["runtime_files"])
                self.assertIn("libonnxruntime.so.1", {entry["name"] for entry in target["runtime_files"]})

    def test_remote_switch_to_core_keeps_data_and_restores_old_files_on_failure(self) -> None:
        with tempfile.TemporaryDirectory(prefix="a4n-cloud-selection-") as directory:
            root = Path(directory)
            original = self.stage_archive(root / "video", "video")
            candidate = self.stage_archive(root / "core", "core")
            app = root / "installed site"
            app.mkdir()
            with tarfile.open(original) as archive:
                archive.extractall(app, filter="data")
            (app / "licenses").mkdir()
            (app / "licenses/qdrant.txt").write_text("Qdrant fixture license")
            (app / "bin/services/qdrant").write_text("Qdrant fixture binary")
            subprocess.run([
                "ruby", "scripts/release_manifest.rb", "generate", "--package-root", str(app),
                "--target", "linux-x86_64", "--package", "a4n-server",
                "--package-set", "video,qdrant-local", "--output", str(app / "release-manifest.json"),
            ], cwd=ROOT, check=True, capture_output=True)
            original_with_qdrant = root / "video-with-qdrant.tar.gz"
            with tarfile.open(original_with_qdrant, "w:gz") as archive:
                archive.add(app, arcname=".")
            (app / "data/packages").mkdir(parents=True)
            protected = {
                ".env": b"A4N_DATABASE_URL=postgresql://fixture.invalid/fixture\n",
                "data/packages/installed-packages.json": b"independent capability lock",
                "data/work.txt": b"user work",
                "bin/services/operator-tool": b"operator tool",
                "licenses/operator-notice.txt": b"operator notice",
            }
            for relative, payload in protected.items():
                (app / relative).write_bytes(payload)
            original_manifest = (app / "release-manifest.json").read_bytes()
            original_worker = (app / "bin/a4n-video-record-worker").read_bytes()
            original_prompts = (app / "prompts/_registry.yaml").read_bytes()
            original_qdrant = (app / "bin/services/qdrant").read_bytes()
            original_license = (app / "licenses/qdrant.txt").read_bytes()

            for package, migration_status in ((candidate, 77), (candidate, 0), (original_with_qdrant, 0)):
                with self.subTest(package=package, migration_status=migration_status):
                    result = subprocess.run(
                        ["bash", "-c", r'''
set -euo pipefail
source scripts/deploy/deploy-cloud/build.sh
source scripts/deploy/deploy-cloud/remote.sh
export FIXTURE_APP="$1" FIXTURE_MIGRATION_STATUS="$3"
REMOTE_DIR="$FIXTURE_APP"
REMOTE_PACKAGE="$2"
REMOTE_SERVICE=fixture.service
REQUIRED_PROCESSES=(host export)
SSH_OPTS=()
REMOTE=fixture.invalid
touch "$FIXTURE_APP/active"
log_section() { :; }
log_ok() { :; }
ssh() { shift; bash -c "$*"; }
sudo() { "$@"; }
systemctl() {
    case "$1" in
        stop) rm "$FIXTURE_APP/active" ;;
        start) touch "$FIXTURE_APP/active" ;;
        is-active) test -f "$FIXTURE_APP/active" ;;
    esac
}
curl() { printf 'ok'; }
pgrep() {
    case "$*" in
        *a4n-server*) printf '10000\n' ;;
        *a4n-export-service*) printf '10001\n' ;;
    esac
}
readlink() {
    if [[ "$1" == /proc/10000/exe ]]; then
        printf '%s\n' "$FIXTURE_APP/bin/a4n-server"
    elif [[ "$1" == /proc/10001/exe ]]; then
        printf '%s\n' "$FIXTURE_APP/bin/a4n-export-service"
    else
        command readlink "$@"
    fi
}
export -f sudo systemctl curl pgrep readlink
replace_remote_app
verify_remote_runtime
''', "test", str(app), str(package), str(migration_status)],
                        cwd=ROOT, text=True, capture_output=True, timeout=15,
                    )
                    self.assertEqual(result.returncode, migration_status, result.stdout + result.stderr)
                    self.assertTrue((app / "active").is_file())
                    for relative, payload in protected.items():
                        self.assertEqual((app / relative).read_bytes(), payload)
                    if migration_status or package == original_with_qdrant:
                        self.assertEqual((app / "release-manifest.json").read_bytes(), original_manifest)
                        self.assertEqual((app / "bin/a4n-video-record-worker").read_bytes(), original_worker)
                        self.assertEqual((app / "prompts/_registry.yaml").read_bytes(), original_prompts)
                        self.assertEqual((app / "bin/services/qdrant").read_bytes(), original_qdrant)
                        self.assertEqual((app / "licenses/qdrant.txt").read_bytes(), original_license)
                        self.assertEqual((app / "licenses/qdrant.txt").stat().st_mode & 0o777, 0o644)
                    else:
                        self.assertFalse((app / "bin/a4n-video-record-worker").exists())
                        self.assertFalse((app / "prompts").exists())
                        self.assertFalse((app / "bin/services/qdrant").exists())
                        self.assertFalse((app / "licenses/qdrant.txt").exists())
                        self.assertEqual(json.loads((app / "release-manifest.json").read_text())["services"], ["export"])

    def test_frontend_build_uses_an_isolated_package_directory(self) -> None:
        with tempfile.TemporaryDirectory(prefix="a4n-cloud-frontend-") as directory:
            temp = Path(directory)
            frontend = temp / "frontend"
            shared_dist = frontend / "dist"
            shared_dist.mkdir(parents=True)
            (shared_dist / "index.html").write_text("shared output\n", encoding="utf-8")
            cache = temp / "target/deploy-cloud"
            result = subprocess.run(
                ["bash", "-c", r'''
set -euo pipefail
source "$1"
FRONTEND_DIR="$2"
CACHE_ROOT="$3"
PUBLIC_BASE_PATH=/a4n
API_BASE_URL=/a4n/api
PACKAGE_SET=platform,novel-management,export,export-render
ensure_frontend_dependencies() { :; }
log_section() { :; }
log_ok() { :; }
die() { printf '%s\\n' "$*" >&2; exit 1; }
npm() {
    [[ "$*" == "run build -- --outDir $CACHE_ROOT/frontend-dist" ]]
    [[ "$VITE_A4N_BASE_PATH" == /a4n && "$VITE_A4N_API_BASE_URL" == /a4n/api ]]
    [[ "$VITE_A4N_PACKAGE_SET" == "$PACKAGE_SET" ]]
    mkdir -p "$CACHE_ROOT/frontend-dist"
    printf '<script src="/a4n/assets/app.js"></script>\\n' > "$CACHE_ROOT/frontend-dist/index.html"
}
build_frontend
[[ "$FRONTEND_PACKAGE_DIST" == "$CACHE_ROOT/frontend-dist" ]]
grep -Fq '/a4n/assets/' "$FRONTEND_PACKAGE_DIST/index.html"
[[ "$(cat "$FRONTEND_DIR/dist/index.html")" == "shared output" ]]
''', "test", str(CLOUD.parent / "deploy-cloud/build.sh"), str(frontend), str(cache)],
                cwd=ROOT, text=True, capture_output=True, timeout=10,
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_smoke_checks_served_assets_without_local_frontend_output(self) -> None:
        with tempfile.TemporaryDirectory(prefix="a4n-cloud-smoke-") as directory:
            requests = Path(directory) / "requests"
            result = subprocess.run(
                ["bash", "-c", r'''
set -euo pipefail
source "$1"
REQUEST_LOG="$2"
RUN_SMOKE=true
PUBLIC_ORIGIN=https://fixture.invalid
PUBLIC_BASE_PATH=/a4n
PUBLIC_APP_URL="$PUBLIC_ORIGIN$PUBLIC_BASE_PATH"
ROOT_EXPECTED_STATUS=any
FRONTEND_DIST=/does-not-exist
log_section() { :; }
log_ok() { :; }
die() { printf '%s\n' "$*" >&2; exit 1; }
curl() {
    local url="${!#}"
    printf '%s\n' "$url" >> "$REQUEST_LOG"
    if [[ "$*" == *'%{http_code}'* ]]; then
        case "$url" in
            */temp-media/*) printf 404 ;;
            */a4n) printf 308 ;;
            *) printf 200 ;;
        esac
    elif [[ "$url" == */api/health ]]; then
        printf ok
    else
        printf '<script src="/a4n/assets/served.js"></script><script src="/a4n/assets/second.js"></script>'
    fi
}
smoke_test
''', "test", str(CLOUD.parent / "deploy-cloud/finalize.sh"), str(requests)],
                cwd=ROOT, text=True, capture_output=True, timeout=10,
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            urls = requests.read_text().splitlines()
            self.assertIn("https://fixture.invalid/a4n/assets/served.js", urls)
            self.assertNotIn("https://fixture.invalid/a4n/assets/second.js", urls)

    def test_smoke_rejects_served_asset_with_wrong_base_path(self) -> None:
        result = subprocess.run(
            ["bash", "-c", r'''
set -euo pipefail
source "$1"
RUN_SMOKE=true
PUBLIC_ORIGIN=https://fixture.invalid
PUBLIC_BASE_PATH=/a4n
PUBLIC_APP_URL="$PUBLIC_ORIGIN$PUBLIC_BASE_PATH"
ROOT_EXPECTED_STATUS=any
log_section() { :; }
log_ok() { :; }
die() { printf '%s\n' "$*" >&2; exit 1; }
curl() {
    if [[ "$*" == *'%{http_code}'* ]]; then
        if [[ "$*" == *temp-media* ]]; then
            printf 404
        elif [[ "$*" == *fixture.invalid/a4n ]]; then
            printf 308
        else
            printf 200
        fi
    elif [[ "$*" == */api/health* ]]; then
        printf ok
    else
        printf '<script type="module" src="/assets/served.js"></script>'
    fi
}
if (smoke_test); then
    exit 1
else
    status=$?
fi
[[ "$status" == 1 ]]
''', "test", str(CLOUD.parent / "deploy-cloud/finalize.sh")],
            cwd=ROOT, text=True, capture_output=True, timeout=10,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("JS asset 路径不匹配 /a4n/assets", result.stderr)

    def test_help_and_lock_conflicts_leave_another_build_untouched(self) -> None:
        with tempfile.TemporaryDirectory(prefix="a4n-deploy-lock-") as directory:
            temp = Path(directory)
            target = temp / "target"
            cache = target / "deploy-cloud"
            cache.mkdir(parents=True)
            cidfile = cache / "build-container.cid"
            cidfile.write_text("a" * 64, encoding="utf-8")
            fake_bin = temp / "bin"
            fake_bin.mkdir()
            docker = fake_bin / "docker"
            docker.write_text(
                '#!/usr/bin/env python3\nimport os, pathlib\npathlib.Path(os.environ["A4N_TEST_DOCKER_LOG"]).write_text("called")\nprint("builder-fixture")\n',
                encoding="utf-8",
            )
            docker.chmod(0o755)
            environment = {key: value for key, value in os.environ.items() if not key.startswith("A4N_")}
            environment.update({
                "PATH": f"{fake_bin}:{environment['PATH']}",
                "CARGO_TARGET_DIR": str(target),
                "A4N_DEPLOY_ENV_FILE": "/dev/null",
                "A4N_DEPLOY_HOST": "fixture.invalid",
                "A4N_DEPLOY_SSH_KEY": str(temp / "unused-key"),
                "A4N_DEPLOY_PUBLIC_ORIGIN": "https://fixture.invalid",
                "A4N_DEPLOY_BUILDER_IMAGE": "builder-fixture",
                "A4N_TEST_DOCKER_LOG": str(temp / "docker.log"),
            })
            with (target / "deploy-cloud.lock").open("w") as lock:
                fcntl.flock(lock, fcntl.LOCK_EX)
                for args, status in ((["--help"], 0), ([], 1)):
                    result = subprocess.run([str(CLOUD), *args], cwd=ROOT, env=environment,
                                            text=True, capture_output=True, timeout=10)
                    self.assertEqual(result.returncode, status, result.stdout + result.stderr)
                    self.assertTrue(cidfile.exists())
                    self.assertFalse((temp / "docker.log").exists())

    def test_builder_image_does_not_upload_the_build_cache_as_context(self) -> None:
        with tempfile.TemporaryDirectory(prefix="a4n-builder-context-") as directory:
            temp = Path(directory)
            result = subprocess.run(
                ["bash", "-c", r'''
set -euo pipefail
source "$1"
CACHE_ROOT="$2"
RUST_BASE_IMAGE=rust-fixture
UBUNTU_BASE_IMAGE=ubuntu-fixture
BUILDER_IMAGE=builder-fixture
REBUILD_BUILDER=true
log_section() { :; }
log_info() { :; }
docker() {
    if [[ "$1" == build ]]; then
        printf '%s\n' "$@" > "$CACHE_ROOT/args"
        cat > "$CACHE_ROOT/context"
    fi
}
ensure_builder_image
''', "test", str(CLOUD.parent / "deploy-cloud/build.sh"), str(temp)],
                cwd=ROOT, text=True, capture_output=True, timeout=10,
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertEqual((temp / "args").read_text().splitlines(), ["build", "-t", "builder-fixture", "-"])
            self.assertIn("FROM rust-fixture", (temp / "context").read_text())

    def test_incremental_ssh_status_survives_a_conditional_caller(self) -> None:
        for status in (0, 42, 255):
            with self.subTest(status=status):
                result = subprocess.run(
                    ["bash", "-c", r'''
set -euo pipefail
source "$1"
SIMULATED_STATUS="$2"
SSH_OPTS=()
REQUIRED_PROCESSES=(export)
REMOTE=fixture.invalid
REMOTE_DIR=/unused/app
REMOTE_PACKAGE=/unused/package.tar.gz
REMOTE_SERVICE=fixture.service
log_section() { :; }
log_ok() { printf 'success-log\n'; }
remote_shell_quote() { printf "'%s'" "$1"; }
ssh() { cat >/dev/null; return "$SIMULATED_STATUS"; }
if replace_remote_delta; then
    result=0
else
    result=$?
fi
exit "$result"
''', "test", str(REMOTE), str(status)],
                    cwd=ROOT, text=True, capture_output=True, timeout=10,
                )
                self.assertEqual(result.returncode, status, result.stdout + result.stderr)
                self.assertEqual("success-log" in result.stdout, status == 0)

    def test_container_build_uses_an_isolated_target_and_callers_identity(self) -> None:
        for offline in ("true", "false"):
            with self.subTest(offline=offline), tempfile.TemporaryDirectory(prefix="a4n-cloud-build-") as directory:
                temp = Path(directory)
                fake_bin = temp / "bin"
                fake_bin.mkdir()
                for name in ("registry", "git"):
                    (temp / "host-cargo" / name).mkdir(parents=True)
                docker_log = temp / "docker.json"
                cargo_log = temp / "cargo.jsonl"
                docker = fake_bin / "docker"
                docker.write_text('''#!/usr/bin/env python3
import json, os, pathlib, subprocess, sys
args = sys.argv[1:]
with pathlib.Path(os.environ["A4N_TEST_DOCKER_LOG"]).open("a") as log:
    print(json.dumps(args), file=log)
target = next(args[i + 1].removesuffix(":/cargo-target") for i, value in enumerate(args)
              if value == "-v" and args[i + 1].endswith(":/cargo-target"))
release = next(args[i + 1].removesuffix(":/cloud-release") for i, value in enumerate(args)
               if value == "-v" and args[i + 1].endswith(":/cloud-release"))
command = args[args.index("-euc") - 1:]
command[2] = command[2].replace("/cargo-target", target).replace("/cloud-release", release)
sys.exit(subprocess.run(command, env=dict(os.environ, CARGO_TARGET_DIR=target)).returncode)
''', encoding="utf-8")
                docker.chmod(0o755)
                cargo = fake_bin / "cargo"
                cargo.write_text('''#!/usr/bin/env python3
import json, os, pathlib, sys
args = sys.argv[1:]
packages = [args[i + 1] for i, value in enumerate(args) if value == "-p"]
flags = os.environ.get("CARGO_ENCODED_RUSTFLAGS", "").split(chr(31))
with pathlib.Path(os.environ["A4N_TEST_CARGO_LOG"]).open("a") as log:
    print(json.dumps({"packages": packages, "flags": flags, "args": args}), file=log)
target = pathlib.Path(args[args.index("--target-dir") + 1]) / "release"
(target / "deps").mkdir(parents=True, exist_ok=True)
for package in packages:
    path = target / package
    path.write_text(" ".join(flags))
    path.chmod(0o755)
if any(name.endswith("-worker") for name in packages):
    (target / "deps/liba4n_db.so").write_text(" ".join(packages))
''', encoding="utf-8")
                cargo.chmod(0o755)
                rustlib = temp / "rustlib"
                rustlib.mkdir()
                (rustlib / "libstd-fixture.so").write_text("fixture standard library")
                for name, command in {
                    "rustc": f"printf '%s\\n' '{rustlib}'",
                    "getconf": "printf 'glibc 2.39\\n'",
                    "protoc": "printf 'libprotoc fixture\\n'",
                    "objcopy": "exit 0",
                    "readelf": "exit 0",
                }.items():
                    path = fake_bin / name
                    path.write_text(f"#!/bin/sh\n{command}\n")
                    path.chmod(0o755)
                environment = {key: value for key, value in os.environ.items() if not key.startswith("A4N_")}
                environment.update({
                    "PATH": f"{fake_bin}:{environment['PATH']}",
                    "CARGO_TARGET_DIR": str(temp / "native-target"),
                    "CARGO_HOME": str(temp / "host-cargo"),
                    "A4N_DEPLOY_ENV_FILE": "/dev/null",
                    "A4N_DEPLOY_HOST": "fixture.invalid",
                    "A4N_DEPLOY_SSH_KEY": str(temp / "unused-key"),
                    "A4N_DEPLOY_PUBLIC_ORIGIN": "https://fixture.invalid",
                    "A4N_DEPLOY_RECORD_DIR": str(temp / "records"),
                    "A4N_ONNXRUNTIME_ROOT": str(temp / "onnx"),
                    "A4N_DEPLOY_CARGO_OFFLINE": offline,
                    "A4N_TEST_DOCKER_LOG": str(docker_log),
                    "A4N_TEST_CARGO_LOG": str(cargo_log),
                })
                result = subprocess.run(
                    ["bash", "-c", r'''
set -euo pipefail
entry="$1"
shift
source "$entry"
log_section() { :; }
log_info() { :; }
log_ok() { :; }
ensure_builder_image() { :; }
BUILD_PACKAGES=(a4n-server a4n-admin-worker a4n-export-service a4n-import-service a4n-image-service a4n-manga-record-worker)
if [[ "$CARGO_OFFLINE" == false ]]; then BUILD_PACKAGES+=(a4n-embedding-local-service); fi
for package in "${BUILD_PACKAGES[@]}"; do RELEASE_PATHS+=("bin/$package"); done
BUILD_PATHS=("${RELEASE_PATHS[@]}")
build_backend
BUILD_PACKAGES=(a4n-manga-record-worker)
BUILD_PATHS=(bin/a4n-manga-record-worker)
build_backend
[[ "$CARGO_TARGET_DIR" == "$BUILD_TARGET_DIR" ]]
if [[ "$CARGO_OFFLINE" == false ]]; then
    mkdir -p "$A4N_ONNXRUNTIME_ROOT/lib"
    printf new > "$A4N_ONNXRUNTIME_ROOT/lib/libonnxruntime.so"
    printf old > "$BUILD_RELEASE_DIR/bin/services/libonnxruntime.so.1"
    if (DEPLOY_MODE=delta; BUILD_PACKAGES=(a4n-embedding-local-service); build_backend); then
        exit 1
    fi
fi
''', "test", str(CLOUD)],
                    cwd=ROOT, env=environment, text=True, capture_output=True, timeout=10,
                )
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                args, _ = map(json.loads, docker_log.read_text(encoding="utf-8").splitlines())
                self.assertEqual(args[args.index("--user") + 1], f"{os.getuid()}:{os.getgid()}")
                mounts = [args[index + 1] for index, value in enumerate(args) if value == "-v"]
                cache = temp / "native-target/deploy-cloud"
                self.assertIn(f"{temp / 'native-target'}:/cargo-target", mounts)
                self.assertIn(f"{cache / 'cargo-home'}:/cargo-home", mounts)
                self.assertIn(f"{cache / 'release'}:/cloud-release", mounts)
                self.assertIn(f"{ROOT}:/work:ro", mounts)
                self.assertIn("CARGO_HOME=/cargo-home", args)
                cached = cache / "release/bin"
                self.assertTrue((cached / "a4n-server").is_file())
                self.assertEqual((cached / "services/liba4n_db.so").read_text(), "a4n-admin-worker")
                self.assertEqual((temp / "native-target/release/deps/liba4n_db.so").read_text(),
                                 "a4n-manga-record-worker")
                builds = [json.loads(line) for line in cargo_log.read_text().splitlines()]
                optional_services = ["a4n-image-service"]
                if offline == "false":
                    optional_services.append("a4n-embedding-local-service")
                self.assertEqual([build["packages"] for build in builds], [
                    ["a4n-server"], ["a4n-import-service"], optional_services,
                    ["a4n-manga-record-worker"], ["a4n-export-service"], ["a4n-admin-worker"],
                    ["a4n-manga-record-worker"],
                ])
                self.assertEqual(["prefer-dynamic" in build["flags"] for build in builds],
                                 [False, False, False, False, True, True, False])
                self.assertEqual(['profile.release.opt-level="z"' in build["args"] for build in builds],
                                 [False, True, True, True, False, False, True])
                self.assertTrue(all(("--offline" in build["args"]) == (offline == "true") for build in builds))
                self.assertEqual(f"{temp / 'onnx'}:/opt/a4n-onnxruntime:ro" in mounts, offline == "false")
                self.assertEqual("ORT_LIB_PATH=/opt/a4n-onnxruntime/lib" in args, offline == "false")
                if offline == "false":
                    self.assertIn("本地 ONNX Runtime 与已部署版本字节不同", result.stderr)
                if offline == "true":
                    self.assertIn(f"{temp / 'host-cargo/registry'}:/cargo-home/registry:ro", mounts)
                    self.assertIn(f"{temp / 'host-cargo/git'}:/cargo-home/git:ro", mounts)

    def test_upload_uses_rsync_progress_and_atomic_replace(self) -> None:
        with tempfile.TemporaryDirectory(prefix="a4n-cloud-upload-") as directory:
            temp = Path(directory)
            package = temp / "package.tar.gz"
            package.write_bytes(b"deployment-package")
            package_sha256 = subprocess.check_output(["sha256sum", str(package)], text=True).split()[0]
            package.with_name(f"{package.name}.sha256").write_text(
                f"{package_sha256}  {package.name}\n", encoding="utf-8"
            )
            remote_dir = temp / "remote"
            remote_dir.mkdir()
            previous_package = remote_dir / "a4n-deploy.tar.gz"
            previous_package.write_bytes(b"previous-deployment-package")
            args_file = temp / "rsync.args"
            basis_file = temp / "rsync.basis"
            result = subprocess.run(
                ["bash", "-c", r'''
set -euo pipefail
source "$1"
PACKAGE_PATH="$2"
REMOTE=fixture.invalid
REMOTE_PACKAGE="$3/a4n-deploy.tar.gz"
PACKAGE_SIZE=18K
SSH_OPTS=()
RSYNC_ARGS_FILE="$4"
BASIS_FILE="$5"
log_section() { :; }
log_info() { printf '%s\n' "$*"; }
log_ok() { :; }
die() { printf '%s\n' "$*" >&2; exit 1; }
ssh() {
    local command="${!#}"
    case "$command" in
        "command -v rsync"*) return 0 ;;
        *) bash -c "$command" ;;
    esac
}
rsync() {
    printf '%s\n' "$@" > "$RSYNC_ARGS_FILE"
    local args=("$@")
    local source="${args[${#args[@]}-2]}"
    local destination="${args[${#args[@]}-1]}"
    destination="${destination#fixture.invalid:}"
    destination="${destination#\'}"
    destination="${destination%\'}"
    cat "$destination" > "$BASIS_FILE"
    mkdir -p "$(dirname "$destination")"
    cp "$source" "$destination"
}
upload_package
test -f "$3/a4n-deploy.tar.gz"
test ! -e "$3/a4n-deploy.tar.gz.part"
grep -Fx -- '--info=progress2' "$4"
grep -Fx -- '--partial' "$4"
''', "test", str(CLOUD.parent / "deploy-cloud/build.sh"), str(package), str(remote_dir), str(args_file), str(basis_file)],
                cwd=ROOT, text=True, capture_output=True, timeout=10,
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertIn("rsync", result.stdout)
            self.assertEqual((temp / "rsync.basis").read_bytes(), b"previous-deployment-package")

    def test_upload_does_not_stream_after_ssh_probe_failure(self) -> None:
        with tempfile.TemporaryDirectory(prefix="a4n-cloud-upload-ssh-failure-") as directory:
            temp = Path(directory)
            package = temp / "package.tar.gz"
            package.write_bytes(b"deployment-package")
            package.with_name(f"{package.name}.sha256").write_text(
                f"{subprocess.check_output(['sha256sum', str(package)], text=True).split()[0]}  {package.name}\n",
                encoding="utf-8",
            )
            stream_marker = temp / "stream-started"
            result = subprocess.run(
                ["bash", "-c", r'''
set -euo pipefail
source "$1"
PACKAGE_PATH="$2"
REMOTE=fixture.invalid
REMOTE_PACKAGE=/unused/a4n-deploy.tar.gz
SSH_OPTS=()
log_section() { :; }
log_info() { :; }
log_warn() { :; }
die() { printf '%s\\n' "$*" >&2; exit 1; }
ssh() { return 255; }
sleep() { :; }
dd() { : > "$STREAM_MARKER"; }
STREAM_MARKER="$3"
upload_package
''', "test", str(CLOUD.parent / "deploy-cloud/build.sh"), str(package), str(stream_marker)],
                cwd=ROOT, text=True, capture_output=True, timeout=10,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("SSH 检查远端 rsync 失败", result.stderr)
            self.assertFalse(stream_marker.exists())

    def test_upload_falls_back_to_dd_with_atomic_replace(self) -> None:
        with tempfile.TemporaryDirectory(prefix="a4n-cloud-upload-dd-") as directory:
            temp = Path(directory)
            package = temp / "package.tar.gz"
            package.write_bytes(b"deployment-package")
            package_sha256 = subprocess.check_output(["sha256sum", str(package)], text=True).split()[0]
            package.with_name(f"{package.name}.sha256").write_text(
                f"{package_sha256}  {package.name}\n", encoding="utf-8"
            )
            remote_dir = temp / "remote"
            remote_dir.mkdir()
            result = subprocess.run(
                ["bash", "-c", r'''
set -euo pipefail
source "$1"
PACKAGE_PATH="$2"
REMOTE=fixture.invalid
REMOTE_PACKAGE="$3/a4n-deploy.tar.gz"
PACKAGE_SIZE=18K
SSH_OPTS=()
log_section() { :; }
log_info() { printf '%s\n' "$*"; }
log_ok() { :; }
die() { printf '%s\n' "$*" >&2; exit 1; }
command() {
    if [[ "${1:-}" == '-v' && "${2:-}" == rsync ]]; then
        return 1
    fi
    builtin command "$@"
}
ssh() {
    local command="${!#}"
    bash -c "$command"
}
upload_package
test -f "$3/a4n-deploy.tar.gz"
test ! -e "$3/a4n-deploy.tar.gz.part"
cmp "$2" "$3/a4n-deploy.tar.gz"
''', "test", str(CLOUD.parent / "deploy-cloud/build.sh"), str(package), str(remote_dir)],
                cwd=ROOT, text=True, capture_output=True, timeout=10,
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertIn("SSH", result.stdout)


if __name__ == "__main__":
    unittest.main()
