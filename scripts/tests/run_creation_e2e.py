#!/usr/bin/env python3
"""Run creation-stage acceptance against a fresh local stack and real Chromium."""

from __future__ import annotations

import argparse
import base64
import fcntl
import hashlib
import json
import os
import secrets
import shlex
import signal
import shutil
import subprocess
import sys
import tempfile
import time
import uuid
import urllib.error
import urllib.request
from pathlib import Path
from urllib.parse import quote, urlsplit

from run_browser_full_project_e2e import (
    RunnerError, configure_onnxruntime, ensure_executable, free_port,
    provider_audit, secure_mkdir, start_process, stop_process, wait_http, write_report,
    tail,
)
from run_cli_contract_e2e import Cli, checked, secure_json, wait_package_startup
from run_all_workflows_e2e import FIXTURE_PATHS
from model_evidence import CREATION_BUILD_FEATURE
from runner_support import raise_interrupted

ROOT = Path(__file__).resolve().parents[2]
CAPABILITY_PUBLIC_KEY = Path("crates/process/a4n-process-catalog/capability-package.pub")
STAGES = ("inspiration", "blueprint", "outline", "chapter", "analysis", "director", "shooting", "segments", "media")
SUITES = {
    "provider_access": ("run_provider_access_cli_e2e.py", set(STAGES)),
    "authoring": ("run_authoring_stage_cli_e2e.py", set(STAGES[:5])),
    "custom_outputs": ("run_custom_output_cli_e2e.py", {"blueprint", "outline"}),
    "checkpoints": ("run_checkpoint_call_cli_e2e.py", {"blueprint", "shooting", "segments", "media"}),
    "facts": ("run_fact_feedback_cli_e2e.py", {"chapter", "analysis"}),
    "analysis_anchors": ("run_analysis_anchor_cli_e2e.py", {"analysis"}),
    "director": ("run_director_timeline_cli_e2e.py", set(STAGES[5:])),
    "shooting": ("run_shooting_async_cli_e2e.py", {"shooting", "segments"}),
    "image_publication": ("run_image_publication_cli_e2e.py", {"media"}),
}
FULL_GENERATION_SUITES = {
    "model_probes": "run_model_probe_cli_e2e.py",
    "media_authoring": "run_media_authoring_cli_e2e.py",
    "character_sync_resume": "run_character_sync_resume_cli_e2e.py",
    "scene_sync": "run_scene_sync_cli_e2e.py",
    "agent_delegation": "run_agent_cli_e2e.py",
    "agent_domains": "run_agent_domains_cli_e2e.py",
    "specialized_agent": "run_specialized_agent_cli_e2e.py",
    "llm_lifecycle": "run_llm_lifecycle_cli_e2e.py",
    "llm_cache": "run_llm_cache_cli_e2e.py",
    "image_publication": "run_image_publication_cli_e2e.py",
    "image_checkpoint_recovery": "run_image_checkpoint_recovery_cli_e2e.py",
    "portrait_generation": "run_portrait_generation_cli_e2e.py",
    "all_workflows": "run_all_workflows_e2e.py",
}
POST_BROWSER_SUITES = {"image_checkpoint_recovery", "all_workflows"}
BROWSER_FEATURE_SPECS = (
    "./e2e/full-project/full-project.e2e.mjs",
    "./e2e/package-lifecycle/package-lifecycle.e2e.mjs",
)
EMBEDDING_DIMENSION = 384


REMOVED_AGENT_HOST_CALLBACKS = (
    "/agent/lease/renew",
    "/agent/activation",
    "/agent/usage",
    "/agent/wait-run",
    "/agent/context-summary",
    "/agent/execution/lookup",
    "/agent/execution/prepare",
    "/agent/execution/update",
    "/agent/execution/result",
    "/agent/memory",
    "/agent/tools/search",
    "/agent/tools/describe",
    "/agent/skills/search",
    "/agent/skills/load",
    "/agent/scope/chapters",
    "/agent/history",
    "/agent/editor/wait",
    "/agent/editor/expire",
    "/agent/approval/expire",
    "/agent/recovery/expired",
    "/agent/wait/scan",
    "/agent/wait/wake",
    "/agent/inbox/claim",
    "/agent/inbox/consume",
    "/agent/inbox/persist",
    "/agent/inbox/message",
    "/agent/message",
    "/agent/budget",
    "/agent/result-refs",
    "/agent/approval/check",
    "/agent/approval/request",
    "/agent/delegation/review",
    "/agent/delegation/scope",
    "/agent/delegation/thread",
    "/agent/event",
    "/agent/delegation/start",
    "/agent/generation/cancel/scan",
    "/agent/workflow/cancel/scan",
)


def verify_agent_host_boundary(control_url: str) -> dict:
    statuses = {}
    for method, path, expected in [
        *(("POST", path, 404) for path in REMOVED_AGENT_HOST_CALLBACKS),
        ("GET", "/agent/package", 401),
    ]:
        request = urllib.request.Request(control_url + "/internal" + path, method=method,
                                         data=b"{}" if method == "POST" else None,
                                         headers={"Content-Type": "application/json"})
        try:
            with urllib.request.urlopen(request, timeout=5) as response:
                status = response.status
        except urllib.error.HTTPError as error:
            status = error.code
            error.close()
        if status != expected:
            raise RunnerError(f"Agent Host callback {path} returned {status}, expected {expected}")
        statuses[path] = status
    return {"success": True, "removed_callbacks": len(REMOVED_AGENT_HOST_CALLBACKS), "statuses": statuses}


def process_tools(root: Path = ROOT) -> list[dict]:
    catalog = root / "crates/process/a4n-process-catalog"
    workers = json.loads((catalog / "worker-catalog.json").read_text())
    selected = {"a4n", "a4n-server", "a4n-control", "a4n-edge", "a4n-migration"}
    selected.update(worker["binary"] for worker in workers)
    release_rows = subprocess.check_output(["ruby", root / "scripts/release_manifest.rb", "tool-rows"], text=True)
    tools = [{"package": package, "binary": binary} for package, binary in
             (row.split("\t", 1) for row in release_rows.splitlines()) if binary in selected]
    if {tool["binary"] for tool in tools} != selected:
        raise RunnerError("进程 catalog 缺少独立 Worker 的发布工具")
    return tools


BINARIES = tuple(tool["binary"] for tool in process_tools())


def install_prebundled_fixture(source: Path, data: Path) -> None:
    # Development fixture only; production signature/install acceptance uses real signed bundles.
    catalog = source / "crates/process/a4n-capability-catalog/capability-package-catalog.json"
    packages = json.loads(catalog.read_text())["packages"]
    secure_json(secure_mkdir(data / "packages") / "installed-packages.json", {
        "schema_version": 1,
        "packages": [{"id": package["id"], "version": "0.1.0", "root": "builtin",
                      "manifest_sha256": hashlib.sha256(catalog.read_bytes()).hexdigest()} for package in packages],
    })


def build_signed_frontend_fixture(source: Path, binaries: Path, secret: Path, fixture: Path) -> None:
    target = subprocess.check_output(["rustc", "-vV"], text=True).split("host: ", 1)[1].splitlines()[0]
    release = ["ruby", str(source / "scripts/release_manifest.rb")]
    selection = ["--target", target, "--package-set", "full"]
    plan = json.loads(subprocess.check_output([*release, "bundle-plan", *selection]))
    subprocess.run(["node", source / "scripts/dev/build-capability-frontend-modules.mjs",
                    "--package-set", "full", "--output", fixture], cwd=source, check=True)
    for package, owner in plan["packages"].items():
        if not owner["frontend"]:
            continue
        bundle = fixture / "bundles" / package
        for module in owner["frontend"]:
            relative = Path("frontend") / module / "module.js"
            (bundle / relative).parent.mkdir(parents=True, exist_ok=True)
            os.link(fixture / relative, bundle / relative)
        for program in owner["binaries"]:
            (bundle / "bin").mkdir(exist_ok=True)
            os.link(binaries / program, bundle / "bin" / program)
        manifest = bundle / "package-manifest.json"
        subprocess.run([*release, "bundle-manifest", *selection, "--package-root", bundle,
                        "--capability-only", "--owned-package", package, "--require-frontend-modules",
                        "--version", plan["version"], "--output", manifest], check=True)
        signature = manifest.with_suffix(".json.sig")
        subprocess.run(["minisign", "-S", "-s", secret, "-m", manifest, "-x", signature],
                       check=True, stdout=subprocess.DEVNULL)
        subprocess.run(["minisign", "-V", "-H", "-q", "-p", source / CAPABILITY_PUBLIC_KEY,
                        "-m", manifest, "-x", signature], check=True)
    shutil.copyfile(source / CAPABILITY_PUBLIC_KEY, fixture / "key.pub")
    (fixture / "frontend-sha256").write_text(frontend_fingerprint(source))


def install_signed_frontend_fixture(data: Path, fixture: Path) -> None:
    packages = data / "packages"
    installed = packages / "installed-packages.json"
    lock = json.loads(installed.read_text())
    for entry in lock["packages"]:
        bundle = fixture / "bundles" / entry["id"]
        if not bundle.is_dir():
            continue
        relative = Path("bundles") / entry["id"]
        shutil.copytree(bundle, packages / relative, copy_function=os.link)
        manifest = (bundle / "package-manifest.json").read_bytes()
        entry.update(root=relative.as_posix(), version=json.loads(manifest)["version"],
                     manifest_sha256=hashlib.sha256(manifest).hexdigest())
    staged = installed.with_suffix(".new")
    secure_json(staged, lock)
    staged.replace(installed)


def build_creation_fixture(report_dir: Path, source: Path, supplied: Path | None) -> Path:
    if supplied:
        fixture = supplied.resolve() / "frontend-fixture"
        if (fixture / "frontend-sha256").read_text() != frontend_fingerprint(source):
            raise RunnerError("指定能力前端模块与本次被测源码不同")
        shutil.copyfile(fixture / "key.pub", source / CAPABILITY_PUBLIC_KEY)
        binaries = build_binaries(report_dir, supplied, source)
        shutil.copytree(fixture, binaries / "frontend-fixture")
        return binaries
    with tempfile.TemporaryDirectory(dir=report_dir, prefix=".fixture-signing-") as directory:
        key = Path(directory) / "private.key"
        public = Path(directory) / "public.key"
        subprocess.run(["minisign", "-G", "-W", "-p", public, "-s", key], check=True, stdout=subprocess.DEVNULL)
        shutil.copyfile(public, source / CAPABILITY_PUBLIC_KEY)
        binaries = build_binaries(report_dir, None, source)
        build_signed_frontend_fixture(source, binaries, key, binaries / "frontend-fixture")
        return binaries


def inject_optional_startup_failure(report_dir: Path, binary: Path, worker: str = "source-snapshot-worker") -> tuple[Path, Path]:
    marker = report_dir / (worker + ".repaired")
    wrapper = report_dir / (worker + ".sh")
    wrapper.write_text(
        "#!/bin/sh\n"
        f"if [ ! -f {shlex.quote(str(marker))} ]; then\n"
        f"  echo {shlex.quote('injected ' + worker + ' startup failure (exit 71)')} >&2\n"
        "  exit 71\n"
        "fi\n"
        f"exec {shlex.quote(str(binary))} \"$@\"\n"
    )
    wrapper.chmod(0o700)
    return wrapper, marker


def process_ids(binary: Path) -> list[int]:
    matches = []
    for process in Path("/proc").iterdir():
        if not process.name.isdigit():
            continue
        try:
            executable = (process / "exe").resolve(strict=True)
        except (FileNotFoundError, ProcessLookupError, PermissionError):
            continue
        if executable == binary:
            matches.append(int(process.name))
    return matches


def unique_process_id(binary: Path) -> int:
    matches = process_ids(binary)
    if len(matches) != 1:
        raise RunnerError(f"隔离环境应当恰有一个 {binary.name} 进程，实际为 {matches}")
    return matches[0]


def verify_optional_startup_isolation(cli: Cli, fixtures: list[tuple[str, str, Path]]) -> dict:
    def overview():
        return checked(cli, ["call", "get_package_overview", "--args", "{}"], "package overview")[0]["data"]

    def availability():
        return checked(cli, ["call", "list_package_command_availability", "--args", "-"],
                       "canvas admission", json.dumps({"input": {"commands": ["save_canvas_graph"]}}))[0]["data"][0]

    before = overview()
    failed_packages = []
    for package_id, worker, _ in fixtures:
        failed = next(package for package in before if package["package_id"] == package_id)
        operation = failed.get("lifecycle") or {}
        if (failed["host_state"] != "disabled" or failed["health"] == "healthy"
                or operation.get("state") != "failed" or worker not in operation.get("error", "")):
            raise RunnerError(f"可选 Worker 启动失败没有隔离并记录原因: {failed}")
        failed_packages.append(failed)
    required = [package for package in before if package["required"]]
    if not required or not all(package["host_state"] == "enabled" for package in required):
        raise RunnerError("可选 Worker 失败影响了核心功能包")
    denied = availability()
    if denied["available"] or denied["reason_code"] != "disabled":
        raise RunnerError(f"失败能力仍允许调用: {denied}")
    for package_id, _, marker in fixtures:
        marker.write_text("repaired\n")
        enabled = checked(cli, ["call", "start_package_lifecycle", "--args", "-", "--allow-destructive"],
                          "repair package without Host restart", json.dumps({"input": {
                              "package_id": package_id, "action": "enable", "operation_id": str(uuid.uuid4()),
                          }}))[0]["data"]
        if enabled["state"] != "completed":
            raise RunnerError(f"修复后无法启用可选 Worker: {enabled}")
    recovered = [package for package in overview() if package["package_id"] in {entry[0] for entry in fixtures}]
    allowed = availability()
    if (len(recovered) != len(fixtures)
            or not all(package["host_state"] == "enabled" and package["health"] == "healthy" for package in recovered)
            or not allowed["available"]):
        raise RunnerError(f"修复后的能力状态或准入未恢复: {recovered}, {allowed}")
    return {"success": True, "before": failed_packages, "denied": denied, "after": recovered, "allowed": allowed}


def verify_video_worker_lifecycle(cli: Cli, binaries: Path, video_file: Path) -> dict:
    def call(command, args, *, destructive=False):
        parts = ["call", command, "--args", "-"]
        if destructive:
            parts.append("--allow-destructive")
        return checked(cli, parts, command, json.dumps(args))[0]["data"]

    def lifecycle(action):
        operation = call("start_package_lifecycle", {"input": {
            "package_id": "video", "action": action, "operation_id": str(uuid.uuid4()),
        }}, destructive=True)
        if operation["state"] != "completed":
            raise RunnerError(f"共享依赖验收中的 Video {action} 未完成: {operation}")
        return operation

    project = call("create_canvas_project", {"input": {"title": "shared video record ownership"}})
    video_bytes = video_file.read_bytes()

    def import_video(name):
        imported = call("import_canvas_media", {"input": {
            "project_id": project["id"], "media_kind": "video", "file_name": name,
            "mime_type": "video/mp4", "data_base64": base64.b64encode(video_bytes).decode(),
        }})
        return imported["video"]["id"]

    def playback_hash(video_id):
        playback = call("load_video_playback_data", {"videoId": video_id})
        content = base64.b64decode(playback["data_base64"], validate=True)
        if not content or playback["mime_type"] != "video/mp4":
            raise RunnerError("Canvas 视频没有返回有效播放数据")
        return hashlib.sha256(content).hexdigest()

    video_id = import_video("shared-video.mp4")
    expected = playback_hash(video_id)
    video_worker = binaries / "a4n-video-record-worker"
    media_worker = binaries / "a4n-artifact-media-worker"
    video_pid = unique_process_id(video_worker)
    media_pid = unique_process_id(media_worker)
    evidence = {"project_id": project["id"], "video_id": video_id,
                "playback_sha256": expected, "video_pid": video_pid, "media_pid": media_pid}
    secure_json(video_file.parent / "shared-video-worker-before.json", evidence)
    disabled = lifecycle("disable")
    secure_json(video_file.parent / "shared-video-worker-disabled.json", {**evidence, "operation": disabled})
    try:
        actual = playback_hash(video_id)
        imported_while_disabled = import_video("canvas-only.mp4")
        if imported_while_disabled == video_id or playback_hash(imported_while_disabled) != hashlib.sha256(video_bytes).hexdigest():
            raise RunnerError("停用 Video 后导入的 Canvas 视频记录或播放字节不一致")
        if process_ids(video_worker):
            raise RunnerError("停用 Video 后导演 Worker 仍然在运行")
        if actual != expected or unique_process_id(media_worker) != media_pid:
            raise RunnerError("停用 Video 改变了 Canvas 的媒体 Worker 或播放数据")
    finally:
        enabled = lifecycle("enable")
    restarted_pid = unique_process_id(video_worker)
    if restarted_pid == video_pid or unique_process_id(media_worker) != media_pid:
        raise RunnerError("重新启用 Video 时 Worker 生命周期错误")
    return {"success": True, "project_id": project["id"], "video_id": video_id,
            "imported_while_disabled": imported_while_disabled,
            "playback_sha256": expected, "video_pid": video_pid, "media_pid": media_pid,
            "restarted_video_pid": restarted_pid,
            "disable_operation": disabled["operation_id"], "enable_operation": enabled["operation_id"]}


def source_fingerprint(root: Path = ROOT, *, fixture_public_key: bytes | None = None) -> str:
    paths = [root / name for name in ("Cargo.toml", "Cargo.lock", "tools/onnxruntime/VERSION", "scripts/cargo.sh", "scripts/lib/common.sh")]
    paths += [root / name for name in (".cargo/config", ".cargo/config.toml", "rust-toolchain", "rust-toolchain.toml") if (root / name).is_file()]
    paths += [path for path in (root / "crates").rglob("*") if path.is_file()]
    paths += [path for path in (root / "prompts").rglob("*") if path.is_file()]
    paths += [path for path in (root / "scripts").rglob("*") if path.is_file() and "__pycache__" not in path.parts]
    paths += [path for path in (root / ".github").rglob("*") if path.is_file()]
    paths += [path for path in (root / "frontend/e2e").rglob("*") if path.is_file()]
    paths += [root / name for name in ("frontend/package.json", "frontend/package-lock.json")]
    return files_fingerprint(root, checkout_input_paths(root,paths), fixture_public_key=fixture_public_key)


def frontend_fingerprint(root: Path = ROOT) -> str:
    paths = [path for directory in ("src", "public", "resources") for path in (root / "frontend" / directory).rglob("*") if path.is_file()]
    paths += [path for path in (root / "frontend").iterdir() if path.is_file() and path.suffix in {".json", ".ts", ".html"}]
    return files_fingerprint(root, checkout_input_paths(root,paths))


def checkout_input_paths(root:Path,paths:list[Path])->list[Path]:
    if not (root/".git").exists():return paths
    names=set(subprocess.check_output(["git","ls-files","-z","--cached","--others","--exclude-standard"],cwd=root).decode().split("\0"))
    return [path for path in paths if str(path.relative_to(root)) in names]


def files_fingerprint(root: Path, paths: list[Path], *, fixture_public_key: bytes | None = None) -> str:
    digest = hashlib.sha256()
    for path in sorted(paths):
        digest.update(str(path.relative_to(root)).encode() + b"\0")
        contents = fixture_public_key if fixture_public_key is not None and path == root / CAPABILITY_PUBLIC_KEY else path.read_bytes()
        digest.update(hashlib.sha256(contents).digest())
    return digest.hexdigest()


def snapshot_source(report_dir: Path, application_source: Path | None = None) -> Path:
    destination = secure_mkdir(report_dir / "source")
    files = subprocess.check_output(["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"], cwd=ROOT).decode().split("\0")
    test_files = [name for name in files if name.startswith(("scripts/tests/", "frontend/e2e/"))]
    application = application_source.resolve() if application_source else ROOT
    if application_source:
        files = [path.name for path in application.iterdir() if path.is_file()]
        for directory in (".cargo", ".github", "crates", "prompts", "frontend", "scripts", "tools/onnxruntime"):
            for parent, directories, names in os.walk(application / directory):
                directories[:] = [name for name in directories if name not in {"node_modules", "dist", "__pycache__"}]
                files += [str((Path(parent) / name).relative_to(application)) for name in names]
    for name in files:
        if not name or Path(name).name.startswith(".env") or not (name.startswith((".cargo/", ".github/", "crates/", "prompts/", "frontend/", "scripts/", "tools/onnxruntime/")) or "/" not in name):
            continue
        if name.startswith(("scripts/tests/", "frontend/e2e/")):
            continue
        path = application / name
        if path.is_file():
            target = destination / name
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(path, target)
    for name in test_files:
        path = ROOT / name
        if path.is_file():
            target = destination / name
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(path, target)
    (destination / "frontend/node_modules").symlink_to(ROOT / "frontend/node_modules", target_is_directory=True)
    # Stop dotenv's parent search at the test snapshot, before the user's worktree configuration.
    (destination / ".env").write_text("# Isolated creation E2E environment is supplied by the runner.\n")
    return destination


def refresh_snapshot_build_times(source: Path) -> None:
    # Refresh only after taking the build lock: an earlier queued build may have newer artifacts.
    for path in (source / "crates").rglob("*"):
        if path.is_file():
            path.touch()


def build_binaries(report_dir: Path, supplied: Path | None, source: Path) -> Path:
    fingerprint = source_fingerprint(source)
    tools = process_tools(source)
    programs = tuple(tool["binary"] for tool in tools)
    if supplied:
        supplied = supplied.resolve()
        receipt = json.loads((supplied / "source.json").read_text())
        if receipt["source_sha256"] != fingerprint:
            raise RunnerError("指定二进制与本次被测源码不同；请去掉 --binaries-dir 重新构建")
        for name in programs:
            ensure_executable(supplied / name, name)
            if hashlib.sha256((supplied / name).read_bytes()).hexdigest() != receipt["binaries"][name]:
                raise RunnerError(f"二进制校验值变化：{name}")
        destination = secure_mkdir(report_dir / "bin")
        for name in (*programs, "source.json"):
            shutil.copy2(supplied / name, destination / name)
        return destination
    target_dir, build_lock = build_cache_paths()
    clean_target = should_clean_build_target(target_dir)
    # Test signing must never populate the workspace's usual executable and library cache.
    target_dir /= "creation-signed"
    env = os.environ.copy()
    env.update(CARGO_TARGET_DIR=str(target_dir), CARGO_INCREMENTAL="0",
               CARGO_ARTIFACTS_DISABLED="1", CARGO_BUILD_JOBS="2",
               CARGO_PROFILE_DEV_DEBUG="0", CARGO_PROFILE_TEST_DEBUG="0")
    destination = secure_mkdir(report_dir / "bin")
    with build_lock.open("a") as lock, (report_dir / "build.log").open("w") as log:
        fcntl.flock(lock, fcntl.LOCK_EX)
        try:
            refresh_snapshot_build_times(source)
            command = ["build", "--manifest-path", str(source / "Cargo.toml"), "--locked", "--features", CREATION_BUILD_FEATURE]
            for tool in tools:
                command += ["-p", tool["package"]]
            subprocess.run(["bash", "-c", 'set -euo pipefail; task_source="$1"; shift; source "$task_source/scripts/lib/common.sh"; require_onnxruntime; exec "$task_source/scripts/cargo.sh" "$@"', "creation-e2e", str(source), *command],
                           cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT, check=True)
            if source_fingerprint(source) != fingerprint:
                raise RunnerError("构建修改了输入快照，无法证明验证版本一致")
            hashes = {}
            for name in programs:
                shutil.copy2(Path(env["CARGO_TARGET_DIR"]) / "debug" / name, destination / name)
                hashes[name] = hashlib.sha256((destination / name).read_bytes()).hexdigest()
            secure_json(destination / "source.json", {"source_sha256": fingerprint, "binaries": hashes})
        finally:
            if clean_target:
                subprocess.run([str(ROOT / "scripts/cargo.sh"), "clean"], cwd=ROOT, env=env,
                               stdout=log, stderr=subprocess.STDOUT, check=True)
    return destination


def build_cache_paths() -> tuple[Path, Path]:
    override = os.environ.get("A4N_E2E_CARGO_TARGET_DIR")
    if override:
        target = Path(override).expanduser()
        target_dir = (target if target.is_absolute() else ROOT / target).resolve()
        target_root = (ROOT / "target").resolve()
        if (
            not target_dir.is_relative_to(ROOT)
            or not target_dir.is_relative_to(target_root)
            or target_dir == target_root
        ):
            raise RunnerError("A4N_E2E_CARGO_TARGET_DIR 必须是 checkout/target 下的专用目录")
        target_dir.parent.mkdir(parents=True, exist_ok=True)
        return target_dir, target_dir.parent / ".creation-e2e-build.lock"

    configured_target = os.environ.get("CARGO_TARGET_DIR")
    target = Path(configured_target).expanduser() if configured_target else None
    target_dir = (
        (target if target.is_absolute() else ROOT / target).resolve()
        if target is not None
        else None
    )
    common = Path(subprocess.check_output(
        ["git", "rev-parse", "--path-format=absolute", "--git-common-dir"],
        cwd=ROOT,
        text=True,
    ).strip())
    work = common.parent / "work"
    if ROOT in (work / "debug", work / "integration"):
        return target_dir or ROOT / "target", work / f".{ROOT.name}-build.lock"
    if ROOT.is_relative_to(work / "agent"):
        return target_dir or work / ".build/agent-target", work / ".agent-build.lock"
    if target_dir is not None:
        target_dir.parent.mkdir(parents=True, exist_ok=True)
        return target_dir, target_dir.parent / ".creation-e2e-build.lock"
    raise RunnerError(
        "必须从 work/debug、work/integration、work/agent 工作树运行，或显式设置 CARGO_TARGET_DIR"
    )


def should_clean_build_target(target_dir: Path) -> bool:
    target_dir = target_dir.resolve()
    checkout_target = (ROOT / "target").resolve()
    if target_dir == checkout_target:
        return False
    if target_dir.is_relative_to(checkout_target):
        return True
    return target_dir.name == "agent-target" and target_dir.parent.name == ".build"


def selected_suites(stages: set[str]) -> list[str]:
    unknown = stages - set(STAGES)
    if unknown or not stages:
        raise RunnerError(f"无效阶段：{sorted(unknown) if unknown else '空'}")
    # The browser journey always starts at inspiration and walks through every
    # stage up to the requested endpoint.  Run the corresponding CLI suites
    # for that whole prefix so a later browser stage never inherits an
    # unverified worker/runtime state from a skipped prerequisite.
    last_stage = max(STAGES.index(stage) for stage in stages)
    required_stages = set(STAGES[: last_stage + 1])
    selected = [name for name, (_, covered) in SUITES.items() if required_stages & covered]
    if stages == set(STAGES):
        selected.extend(FULL_GENERATION_SUITES)
    return list(dict.fromkeys(selected))


def selected_browser_specs(include_feature_flows: bool) -> list[str]:
    specs = ["./e2e/full-project/generation-stages.e2e.mjs"]
    if include_feature_flows:
        specs.extend(BROWSER_FEATURE_SPECS)
    for spec in specs:
        path = ROOT / "frontend" / spec.removeprefix("./")
        if not path.is_file():
            raise RunnerError(f"浏览器功能用例不存在：{spec}")
    return specs


def authorize_browser_mock_embedding(cli: Cli, provider_url: str) -> None:
    if urlsplit(provider_url).hostname not in {"127.0.0.1", "localhost", "::1"}:
        raise RunnerError("浏览器 Mock 授权只接受 loopback 地址")
    catalog = checked(cli, ["call", "list_model_provider_catalog", "--args", "{}"], "browser provider catalog")[0]["data"]
    provider = next(item for item in catalog["providers"] if item["id"] == "openai")
    service = next(item for item in provider["services"] if item["adapter"] == "embedding-api")
    service.update(default_base_url=provider_url, trusted_internal_origin=True)
    checked(cli, ["call", "admin_update_model_provider", "--args", "-"], "authorize browser Mock embedding", json.dumps({"input": provider}, ensure_ascii=False))


def full_generation_matrix_report(suites: dict) -> dict:
    failed = [
        name
        for name in FULL_GENERATION_SUITES
        if suites.get(name, {}).get("success") is not True
    ]
    return {
        "status": "failed" if failed else "passed",
        "required_suites": list(FULL_GENERATION_SUITES),
        "failed_suites": failed,
    }


def stop_owned_workers(binary_dir: Path, browser_artifacts: Path | None = None, *,
                       installed_bundles: Path | None = None) -> None:
    def workers():
        owned = []
        for process in Path("/proc").iterdir():
            if not process.name.isdigit():
                continue
            try:
                executable = (process / "cmdline").read_bytes().split(b"\0", 1)[0].decode()
            except (FileNotFoundError, PermissionError, UnicodeDecodeError):
                continue
            is_browser = False
            if browser_artifacts is not None:
                try:
                    marker = f"A4N_BROWSER_E2E_ARTIFACT_DIR={browser_artifacts}".encode()
                    is_browser = marker in (process / "environ").read_bytes().split(b"\0")
                except (FileNotFoundError, PermissionError, ProcessLookupError):
                    pass
            is_installed_worker = (installed_bundles is not None and Path(executable).is_relative_to(installed_bundles))
            if executable and (Path(executable).parent == binary_dir or is_installed_worker or is_browser):
                owned.append(int(process.name))
        return owned
    for sig in (signal.SIGTERM, signal.SIGKILL):
        for pid in workers():
            try:
                os.kill(pid, sig)
            except ProcessLookupError:
                pass
        deadline = time.monotonic() + 5
        while workers() and time.monotonic() < deadline:
            time.sleep(.1)
    if workers():
        raise RunnerError("本轮 Worker 尚未退出")


def acceptance_result(stages: set[str], suites: dict, browser: dict) -> dict:
    result = {}
    for stage in STAGES:
        if stage not in stages:
            continue
        required = selected_suites({stage})
        checks = {}
        for name in required:
            suite = suites.get(name, {})
            if name == "authoring":
                prefix = set(STAGES[: STAGES.index(stage) + 1]) & SUITES[name][1]
                checks[name] = all(
                    suite.get("stages", {}).get(required_stage, {}).get("status") == "passed"
                    and any(check.get("stage") == required_stage
                            for check in suite.get("checks", []) if isinstance(check, dict))
                    for required_stage in prefix
                )
            else:
                checks[name] = suite.get("success") is True and bool(suite.get("checks"))
        checks["browser"] = browser.get(stage, {}).get("status") == "passed"
        browser_status = browser.get(stage, {}).get("status")
        status = "passed" if all(checks.values()) else "blocked" if browser_status in (None, "not_run") else "failed"
        result[stage] = {"status": status, "checks": checks}
    return result


def acceptance_passed(report: dict) -> bool:
    generation_matrix = report.get("generation_matrix", {}).get("status", "not_requested")
    return (report.get("browser", {}).get("exit_code") == 0
            and bool(report.get("stages")) and bool(report.get("suites"))
            and all(stage["status"] == "passed" for stage in report["stages"].values())
            and all(suite["success"] is True for suite in report["suites"].values())
            and generation_matrix in {"passed", "not_requested"})


def read_suite_report(path: Path, exit_code: int) -> dict:
    result = {"success": False, "exit_code": exit_code, "report": str(path), "checks": [], "stages": {}}
    try:
        value = json.loads(path.read_text())
        if not isinstance(value, dict) or not isinstance(value.get("checks"), list) or not isinstance(value.get("stages", {}), dict):
            raise RunnerError("测试组报告格式错误")
        result.update(checks=value["checks"], stages=value.get("stages", {}))
        result["success"] = exit_code == 0 and value.get("success") is True and bool(value["checks"])
        if not result["success"]:
            result["error"] = "测试组超过 1800 秒" if exit_code == 124 else value.get("error") or "测试组未成功完成或未产生检查"
    except (OSError, ValueError, RunnerError) as error:
        result["error"] = f"无法读取测试组结果：{error}"
    return result


def read_all_workflows_report(path: Path, exit_code: int) -> dict:
    result = {"success": False, "exit_code": exit_code, "report": str(path), "checks": []}
    try:
        value = json.loads(path.read_text())
        fixtures = value.get("fixtures") if isinstance(value, dict) else None
        coverage = fixtures.get("paths") if isinstance(fixtures, dict) else None
        paths = coverage.get("paths") if isinstance(coverage, dict) else None
        if not isinstance(coverage, dict) or not isinstance(paths, dict):
            raise RunnerError("全工作流报告缺少 fixtures.paths.paths")
        missing = sorted(set(FIXTURE_PATHS) - set(paths))
        if missing:
            raise RunnerError(f"全工作流报告缺少业务路径：{missing}")
        malformed = [name for name in FIXTURE_PATHS if not isinstance(paths[name], dict)]
        if malformed:
            raise RunnerError(f"全工作流报告业务路径格式错误：{malformed}")
        result["checks"] = [
            {"path": name, "status": paths[name].get("status")}
            for name in FIXTURE_PATHS
        ]
        failed = [
            name
            for name in FIXTURE_PATHS
            if paths[name].get("status") != "passed"
        ]
        result["success"] = (
            exit_code == 0
            and value.get("success") is True
            and value.get("mode") == "fixture_only"
            and fixtures.get("enabled") is True
            and fixtures.get("only") is True
            and coverage.get("complete") is True
            and not failed
        )
        if not result["success"]:
            result["error"] = value.get("fatal_error") or f"全工作流 fixture 未完整通过：{failed}"
    except (OSError, ValueError, RunnerError) as error:
        result["error"] = f"无法读取全工作流结果：{error}"
    return result


def stop_postgres(container: str, log_path: Path) -> None:
    try:
        with log_path.open("a") as log:
            subprocess.run(["docker", "logs", container], stdout=log, stderr=subprocess.STDOUT, check=True, timeout=10)
    finally:
        subprocess.run(["docker", "rm", "-f", container], stdout=subprocess.DEVNULL, check=True, timeout=30)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--stage", action="append", choices=("all", *STAGES), default=[])
    parser.add_argument("--binaries-dir", type=Path, help="复用本工具构建且校验值仍匹配的 bin 目录")
    parser.add_argument("--application-source", type=Path, help="重现某份已保存的源码快照；报告明确记录被测版本，测试脚本使用当前版本")
    parser.add_argument("--report-dir", type=Path)
    parser.add_argument("--postgres-image", default=os.environ.get("A4N_E2E_POSTGRES_IMAGE", "postgres:16"))
    parser.add_argument("--browser-feature-flows", action="store_true", help="在创作阶段外运行完整项目和功能包用户流程")
    parser.add_argument("--startup-isolation", action="store_true", help="注入可选 Worker 启动失败，验证 Core 存活和原地修复")
    parser.add_argument("--list", action="store_true", help="列出阶段和实际运行的测试组")
    args = parser.parse_args()
    stages = set(STAGES) if not args.stage or "all" in args.stage else set(args.stage)
    suites = selected_suites(stages)
    if args.browser_feature_flows and "agent_delegation" not in suites:
        suites.append("agent_delegation")
    browser_specs = selected_browser_specs(args.browser_feature_flows)
    if args.list:
        print(json.dumps({"stages": [s for s in STAGES if s in stages], "cli_suites": suites, "browser_specs": browser_specs}, ensure_ascii=False, indent=2))
        return 0
    run_id = time.strftime("%Y%m%dT%H%M%S") + "-" + uuid.uuid4().hex[:8]
    if args.report_dir and args.report_dir.exists() and any(args.report_dir.iterdir()):
        raise RunnerError("--report-dir 必须是新的空目录，避免覆盖证据或复用旧数据库")
    report_dir = (args.report_dir or ROOT / "data/creation-e2e" / run_id).resolve()
    if not report_dir.is_relative_to(ROOT):
        raise RunnerError("报告和运行数据必须位于当前工作树内")
    secure_mkdir(report_dir)
    full_generation_run = stages == set(STAGES)
    report = {
        "success": False,
        "run_id": run_id,
        "requested_stages": sorted(stages),
        "suites": {},
        "stages": {stage: {"status": "not_run"} for stage in sorted(stages)},
        "generation_matrix": {
            "status": "not_run" if full_generation_run else "not_requested",
            "required_suites": list(FULL_GENERATION_SUITES) if full_generation_run else [],
            "failed_suites": [],
        },
        "failures": [],
    }
    processes = []
    browser_tmp = None
    container = "a4n-creation-e2e-" + run_id.lower()
    postgres_started = False
    try:
        for program in ("cargo", "node", "npm", "docker", "ffmpeg", "minisign"):
            if shutil.which(program) is None:
                raise RunnerError(f"缺少运行依赖：{program}")
        ensure_executable(ROOT / "tools/qdrant/bin/qdrant", "Qdrant")
        ensure_executable(Path(os.environ.get("A4N_WDIO_CHROMIUM_BINARY", "/usr/bin/chromium")), "Chromium")
        ensure_executable(Path(os.environ.get("A4N_WDIO_CHROMEDRIVER_BINARY", "/usr/bin/chromedriver")), "ChromeDriver")
        if not (ROOT / "frontend/node_modules/vite/bin/vite.js").is_file():
            raise RunnerError("前端依赖未安装，请先在 frontend 运行 npm ci")
        source = snapshot_source(report_dir, args.application_source)
        binaries = build_creation_fixture(report_dir, source, args.binaries_dir)
        fixture_public_key = (source / CAPABILITY_PUBLIC_KEY).read_bytes()
        report["source"] = {
            "path": str(source), "sha256": source_fingerprint(source),
            "frontend_sha256": frontend_fingerprint(source),
            "fixture_public_key_sha256": hashlib.sha256(fixture_public_key).hexdigest(),
        }
        report["binaries"] = str(binaries)
        frontend = source / "frontend"
        env = {k: v for k, v in os.environ.items() if not k.startswith("A4N_") or k.startswith("A4N_WDIO_") or k == "A4N_ONNXRUNTIME_ROOT"}
        for key in (
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
            "NODE_USE_ENV_PROXY",
        ):
            env.pop(key, None)
        env["NO_PROXY"] = "localhost,127.0.0.1"
        env.update(NODE_ENV="production", VITE_A4N_API_TRANSPORT="web", VITE_A4N_API_BASE_URL="/api", VITE_A4N_BASE_PATH="/")
        with (report_dir / "frontend-build.log").open("w") as log:
            subprocess.run(["npm", "run", "build"], cwd=frontend, env=env, stdout=log, stderr=subprocess.STDOUT, check=True)
        password = secrets.token_urlsafe(32)
        pg_env = {**env, "POSTGRES_PASSWORD": password}
        data = secure_mkdir(report_dir / "data")
        install_prebundled_fixture(source, data)
        pgdata = secure_mkdir(data / "postgres")
        with (report_dir / "postgres.log").open("w") as log:
            subprocess.run(["docker", "run", "-d", "--name", container, "--shm-size=256m", "-e", "POSTGRES_PASSWORD", "-e", "POSTGRES_USER=a4n_e2e", "-e", "POSTGRES_DB=a4n_e2e",
                            "-p", "127.0.0.1::5432", "--mount", f"type=bind,src={pgdata},dst=/var/lib/postgresql/data", args.postgres_image,
                            "-c", "max_connections=300"],
                           env=pg_env, stdout=log, stderr=subprocess.STDOUT, check=True)
            postgres_started = True
            for _ in range(100):
                ready = subprocess.run(["docker", "exec", container, "pg_isready", "-h", "127.0.0.1", "-U", "a4n_e2e", "-d", "a4n_e2e"], stdout=log, stderr=subprocess.STDOUT)
                if ready.returncode == 0:
                    break
                time.sleep(.2)
            else:
                raise RunnerError("隔离 PostgreSQL 未就绪")
        pg_port = subprocess.check_output(["docker", "inspect", "--format", '{{(index (index .NetworkSettings.Ports "5432/tcp") 0).HostPort}}', container], text=True).strip()
        ports = set()
        def port():
            value = free_port()
            while value in ports:
                value = free_port()
            ports.add(value)
            return value
        api_port, provider_port, qdrant_http, qdrant_grpc = [port() for _ in range(4)]
        server_url, provider_url = f"http://127.0.0.1:{api_port}", f"http://127.0.0.1:{provider_port}/v1"
        request_log = report_dir / "provider.jsonl"
        username = "creation-e2e"
        env.update({
            "A4N_DATABASE_URL": f"postgres://a4n_e2e:{quote(password, safe='')}@127.0.0.1:{pg_port}/a4n_e2e",
            "A4N_JWT_SECRET": secrets.token_urlsafe(32), "A4N_RUNTIME_PROFILE": "full",
            "A4N_PROVIDER_CREDENTIAL_KEY": base64.b64encode(secrets.token_bytes(32)).decode(),
            "A4N_MANAGED_SIDECARS": "0", "A4N_WEB_ADDR": f"127.0.0.1:{api_port}", "A4N_CONTROL_ADDR": f"127.0.0.1:{port()}",
            "A4N_DATA_DIR": str(data), "A4N_CACHE_DIR": str(data / "cache"), "A4N_TEMP_DIR": str(data / "tmp"), "TMPDIR": str(data / "tmp"),
            "A4N_LOG_DIR": str(data / "logs"), "A4N_QDRANT_URL": f"http://127.0.0.1:{qdrant_grpc}", "A4N_QDRANT_COLLECTION": "creation_e2e",
            "A4N_BOOTSTRAP_ADMIN_USERNAME": username, "A4N_BOOTSTRAP_ADMIN_EMAIL": "creation-e2e@example.invalid", "A4N_BOOTSTRAP_ADMIN_PASSWORD": password,
            "A4N_PASSWORD": password, "A4N_PROMPT_SERVICE_PROMPTS_DIR": str(source / "prompts"), "A4N_FRONTEND_DIST": str(frontend / "dist"),
            "A4N_E2E_EMBEDDING_DIMENSION": str(EMBEDDING_DIMENSION),
            "A4N_CONTROL_BINARY": str(binaries / "a4n-control"), "A4N_EDGE_BINARY": str(binaries / "a4n-edge"),
            "A4N_PUBLIC_LLM_NAME": "Creation E2E LLM", "A4N_PUBLIC_LLM_PROVIDER": "openai", "A4N_PUBLIC_LLM_BASE_URL": provider_url,
            "A4N_PUBLIC_LLM_API_KEY": "a4n-e2e-provider-key", "A4N_PUBLIC_LLM_MODEL": "a4n-creation-journey", "A4N_PUBLIC_LLM_MAX_CONTEXT_TOKENS": "128000", "A4N_PUBLIC_LLM_MAX_OUTPUT_TOKENS": "8192",
            "A4N_PUBLIC_IMAGE_NAME": "Creation E2E Image", "A4N_PUBLIC_IMAGE_BACKEND": "openai-compatible-image-edit", "A4N_PUBLIC_IMAGE_BASE_URL": provider_url,
            "A4N_PUBLIC_IMAGE_API_KEY": "a4n-e2e-provider-key", "A4N_PUBLIC_IMAGE_MODEL": "gpt-image-2.6-sunburst",
            "A4N_PUBLIC_VIDEO_NAME": "Creation E2E Video", "A4N_PUBLIC_VIDEO_BACKEND": "openai-compatible-video", "A4N_PUBLIC_VIDEO_BASE_URL": provider_url,
            "A4N_PUBLIC_VIDEO_API_KEY": "a4n-e2e-provider-key", "A4N_PUBLIC_VIDEO_MODEL": "grok-imagine-video-1.5", "A4N_PUBLIC_VIDEO_DEFAULT_DURATION_SECS": "6",
            "RUST_LOG": "warn",
        })
        for name in ("cache", "tmp", "logs", "downloads"):
            secure_mkdir(data / name)
        for worker in json.loads((source / "crates/process/a4n-process-catalog/worker-catalog.json").read_text()):
            env[worker["addr_env"]] = f"127.0.0.1:{port()}"
            env[worker["addr_env"].removesuffix("_ADDR") + "_BINARY"] = str(binaries / worker["binary"])
        if args.startup_isolation:
            startup_fixtures = []
            for package_id, worker in [("lineage-view", "source-snapshot-worker"), ("canvas", "canvas-record-worker")]:
                wrapper, marker = inject_optional_startup_failure(report_dir, binaries / ("a4n-" + worker), worker)
                env["A4N_" + worker.replace("-", "_").upper() + "_BINARY"] = str(wrapper)
                startup_fixtures.append((package_id, worker, marker))
            report["startup_isolation"] = {"success": False, "workers": [entry[1] for entry in startup_fixtures], "failure_exit_code": 71}
        configure_onnxruntime(env)
        secure_json(report_dir / "qdrant.yaml", {"storage": {"storage_path": str(data / "qdrant"), "snapshots_path": str(data / "qdrant-snapshots")}, "service": {"host": "127.0.0.1", "http_port": qdrant_http, "grpc_port": qdrant_grpc}, "telemetry_disabled": True})
        video = report_dir / "fixture.mp4"
        subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "color=c=navy:s=320x180:r=24", "-t", "6", "-c:v", "libx264", "-pix_fmt", "yuv420p", str(video)], check=True)
        def start(name, command):
            process, handle = start_process(command, cwd=source, env=env, log_path=report_dir / (name + ".log"))
            processes.append((process, handle))
            return process
        qdrant = start("qdrant", [ensure_executable(ROOT / "tools/qdrant/bin/qdrant", "Qdrant"), "--config-path", str(report_dir / "qdrant.yaml")])
        wait_http(f"http://127.0.0.1:{qdrant_http}/healthz", process=qdrant, timeout=60)
        mock = start("provider", [sys.executable, str(source / "scripts/tests/mock_openai_provider.py"), "--port", str(provider_port), "--log", str(request_log), "--embedding-dimension", str(EMBEDDING_DIMENSION), "--video-file", str(video)])
        wait_http(provider_url.removesuffix("/v1") + "/health", process=mock, timeout=60)
        with (report_dir / "migration.log").open("w") as log:
            subprocess.run([str(binaries / "a4n-migration")], cwd=source, env=env, stdout=log, stderr=subprocess.STDOUT, check=True, timeout=60)
        server = start("server", [str(binaries / "a4n-server")])
        wait_http(server_url + "/api/health", process=server, timeout=90)
        report["agent_host_boundary"] = verify_agent_host_boundary("http://" + env["A4N_CONTROL_ADDR"])
        cli = Cli(str(binaries / "a4n"), server_url, data / "bootstrap.json", data / "bootstrap-context.json", 60, env)
        checked(cli, ["health"], "health")
        checked(cli, ["capabilities", "check"], "CLI/Server contract")
        checked(cli, ["auth", "login", "--username", username, "--password-stdin"], "login", password + "\n")
        wait_package_startup(cli)
        if args.startup_isolation:
            control_before = unique_process_id(binaries / "a4n-control")
            report["startup_isolation"].update(verify_optional_startup_isolation(cli, startup_fixtures))
            control_after = unique_process_id(binaries / "a4n-control")
            if control_before != control_after:
                raise RunnerError("可选能力修复期间 Control 重启了")
            report["startup_isolation"]["control_pid"] = control_after
            write_report(report_dir / "report.json", report)
        pending_index = checked(
            cli, ["call", "list_pending_task_index", "--args", "{}"], "admin pending task index",
        )[0]["data"]
        if not isinstance(pending_index, list):
            raise RunnerError("管理员待处理任务索引必须返回列表")
        report["admin_pending_task_index"] = {"success": True, "count": len(pending_index)}
        for package in ("ai-workflow", "embedding-api", "vector-rag", "video", "manga", "agent", "canvas", "export", "external-import", "galgame"):
            checked(cli, ["call", "start_package_lifecycle", "--args", "-", "--allow-destructive"], "enable " + package,
                    json.dumps({"input": {"package_id": package, "action": "enable", "operation_id": str(uuid.uuid4())}}))
        if args.browser_feature_flows:
            report["video_worker_lifecycle"] = verify_video_worker_lifecycle(cli, binaries, video)
            write_report(report_dir / "report.json", report)
        def execute_suite(name: str) -> None:
            script = SUITES[name][0] if name in SUITES else FULL_GENERATION_SUITES[name]
            output = report_dir / (name + ".json")
            command = [sys.executable, str(source / "scripts/tests" / script)]
            if name == "all_workflows":
                command += [
                    "--a4n", str(binaries / "a4n"), "--server", server_url,
                    "--username", username, "--password-env", "A4N_PASSWORD",
                    "--report", str(output), "--execute-writes", "--allow-destructive", "--fixture-only",
                    "--embedding-dimension", str(EMBEDDING_DIMENSION),
                    "--timeout", "120",
                ]
            elif name == "image_checkpoint_recovery":
                command += [
                    "--a4n", str(binaries / "a4n"), "--server", server_url,
                    "--username", username, "--data-dir", str(data), "--report", str(output),
                ]
            else:
                command += [
                    "--a4n", str(binaries / "a4n"), "--server", server_url,
                    "--username", username, "--provider-url", provider_url,
                    "--provider-log", str(request_log), "--report", str(output),
                ]
            if name in {"checkpoints", "facts", "scene_sync", "agent_delegation", "media_authoring", "director"}:
                command += ["--embedding-dimension", str(EMBEDDING_DIMENSION)]
            if name=="model_probes":command += ["--postgres-container",container]
            if name == "authoring":
                last_requested_stage = max(STAGES.index(stage) for stage in stages)
                authoring_stages = set(STAGES[: last_requested_stage + 1]) & SUITES[name][1]
                command += ["--through-stage", max(authoring_stages, key=STAGES.index)]
            with (report_dir / (name + ".log")).open("w") as log:
                try:
                    exit_code = subprocess.run(command, cwd=source, env=env, stdout=log, stderr=subprocess.STDOUT, timeout=1800).returncode
                except subprocess.TimeoutExpired:
                    exit_code = 124
            report["suites"][name] = (
                read_all_workflows_report(output, exit_code)
                if name == "all_workflows"
                else read_suite_report(output, exit_code)
            )
            write_report(report_dir / "report.json", report)
            print(json.dumps({"suite": name, "success": report["suites"][name]["success"]}), flush=True)

        pre_browser_failed: str | None = None
        for name in suites:
            if name in POST_BROWSER_SUITES:
                continue
            if pre_browser_failed is not None:
                reason = f"上游测试组 {pre_browser_failed} 未通过；为避免共享运行时状态污染，后续测试组未执行"
                report["suites"][name] = {
                    "success": False,
                    "exit_code": 1,
                    "report": str(report_dir / f"{name}.json"),
                    "checks": [],
                    "stages": {},
                    "blocked_by": pre_browser_failed,
                    "error": reason,
                }
                report["failures"].append(f"测试组未执行({name})：{reason}")
                write_report(report_dir / "report.json", report)
                continue
            execute_suite(name)
            if report["suites"][name].get("success") is not True:
                pre_browser_failed = name
        browser_tmp = Path(tempfile.mkdtemp(prefix="ce-", dir=ROOT.parent))
        browser_env = {**env, "TMPDIR": str(browser_tmp),
                       "A4N_BROWSER_E2E_USERNAME": username, "A4N_BROWSER_E2E_PASSWORD": password,
                       "A4N_BROWSER_E2E_PROVIDER_URL": provider_url, "A4N_BROWSER_E2E_BASE_URL": server_url,
                       "A4N_BROWSER_E2E_ARTIFACT_DIR": str(report_dir / "browser"), "A4N_BROWSER_E2E_DOWNLOAD_DIR": str(data / "downloads"),
                       "A4N_CREATION_E2E_STAGES": ",".join(s for s in STAGES if s in stages)}
        wait_http(server_url, process=server, timeout=60)
        browser_runs = []
        browser_path = report_dir / "browser" / "stages.json"
        browser_checks = {}

        def run_browser(
            name: str,
            command: list[str],
            cwd: Path,
            flow_env: dict[str, str],
            log_path: Path,
        ) -> int:
            browser_process, browser_handle = start_process(
                command,
                cwd=cwd,
                env=flow_env,
                log_path=log_path,
            )
            processes.append((browser_process, browser_handle))
            try:
                browser_exit = browser_process.wait(timeout=1800)
            except subprocess.TimeoutExpired:
                stop_process(browser_process, browser_handle)
                browser_exit = 124
            browser_runs.append({"spec": name, "exit_code": browser_exit, "log": str(log_path)})
            if browser_exit != 0:
                report["failures"].append(
                    f"浏览器功能用例失败({name}, exit={browser_exit})：" + tail(log_path, 2000)
                )
            return browser_exit

        def block_browser_flow(name: str, reason: str) -> None:
            report["failures"].append(f"浏览器功能用例未执行({name})：{reason}")
            browser_runs.append({"spec": name, "exit_code": 1, "blocked_by": reason})

        if pre_browser_failed is not None:
            block_browser_flow(
                "generation-stages",
                f"上游测试组 {pre_browser_failed} 未通过；浏览器阶段未执行",
            )
        else:
            install_signed_frontend_fixture(data, binaries / "frontend-fixture")
            authorize_browser_mock_embedding(cli, provider_url)
            for index, spec in enumerate(browser_specs):
                name = Path(spec).stem
                browser_log_path = report_dir / ("browser.log" if index == 0 else f"browser-{name}.log")
                run_browser(
                    spec,
                    ["npm", "run", "test:browser-full-project", "--", "--spec", spec],
                    frontend,
                    browser_env,
                    browser_log_path,
                )
                if index == 0 and browser_path.exists():
                    browser_checks = json.loads(browser_path.read_text())

        additional_browser_flows = []

        if args.browser_feature_flows and "media_authoring" in suites:
            media_report = report["suites"].get("media_authoring", {})
            if media_report.get("success"):
                additional_browser_flows.append((
                    "media-authoring-workspaces",
                    [str(frontend / "node_modules/.bin/wdio"), "run", "e2e/media-authoring/wdio.real.conf.mjs"],
                    frontend,
                    {
                        **browser_env,
                        "A4N_MEDIA_AUTHORING_CLI_REPORT": str(report_dir / "media_authoring.json"),
                    },
                ))
            else:
                block_browser_flow("media-authoring-workspaces", "media_authoring CLI suite 未通过")

        if args.browser_feature_flows and "specialized_agent" in suites:
            specialized_report = report["suites"].get("specialized_agent", {})
            if specialized_report.get("success"):
                specialized_path = report_dir / "specialized_agent.json"
                specialized_data = json.loads(specialized_path.read_text(encoding="utf-8"))
                specialized_fixture = report_dir / "specialized-agent-browser-fixture.json"
                secure_json(specialized_fixture, {
                    "success": specialized_data["success"],
                    "project_id": specialized_data["project_id"],
                    "chapter_id": specialized_data["chapter_id"],
                    "thread_id": specialized_data["thread_id"],
                })
                additional_browser_flows.append((
                    "specialized-agent-workspace",
                    [
                        str(frontend / "node_modules/.bin/wdio"),
                        "run",
                        "e2e/full-project/wdio.conf.mjs",
                        "--spec",
                        "e2e/specialized-agent/specialized-agent.e2e.mjs",
                    ],
                    frontend,
                    {
                        **browser_env,
                        "A4N_SPECIALIZED_FIXTURE": str(specialized_fixture),
                        "A4N_SPECIALIZED_SERVER": server_url,
                        "A4N_CLI": str(binaries / "a4n"),
                    },
                ))
            else:
                block_browser_flow("specialized-agent-workspace", "specialized_agent CLI suite 未通过")

        if args.browser_feature_flows and "director" in suites:
            shot_sync_fixture = report_dir / "browser-fixture.json"
            if shot_sync_fixture.is_file():
                additional_browser_flows.append((
                    "shot-sync-workspace",
                    ["node", str(source / "frontend/e2e/shot-sync/check.mjs")],
                    source,
                    {
                        **browser_env,
                        "A4N_SHOT_SYNC_FIXTURE": str(shot_sync_fixture),
                        "A4N_SHOT_SYNC_ARTIFACTS": str(report_dir / "browser/shot-sync"),
                    },
                ))
            else:
                block_browser_flow("shot-sync-workspace", "导演 CLI suite 未生成 browser-fixture.json")

        for name, command, cwd, flow_env in additional_browser_flows:
            log_path = report_dir / f"browser-{name}.log"
            run_browser(
                name,
                command,
                cwd,
                flow_env,
                log_path,
            )
        report["browser"] = {
            "exit_code": 0 if all(run["exit_code"] == 0 for run in browser_runs) else 1,
            "runs": browser_runs,
            "report": str(browser_path),
        }
        for name in suites:
            if name in POST_BROWSER_SUITES:
                if pre_browser_failed is not None:
                    reason = f"上游测试组 {pre_browser_failed} 未通过；为避免共享运行时状态污染，后续测试组未执行"
                    report["suites"][name] = {
                        "success": False,
                        "exit_code": 1,
                        "report": str(report_dir / f"{name}.json"),
                        "checks": [],
                        "blocked_by": pre_browser_failed,
                        "error": reason,
                    }
                    report["failures"].append(f"测试组未执行({name})：{reason}")
                else:
                    execute_suite(name)
        report["stages"] = acceptance_result(stages, report["suites"], browser_checks)
        report["provider"] = provider_audit(request_log, required_paths={"/chat/completions"})
        if full_generation_run:
            report["generation_matrix"] = full_generation_matrix_report(report["suites"])
        report["success"] = acceptance_passed(report)
    except (Exception, KeyboardInterrupt) as error:
        report["failures"].append(f"{type(error).__name__}: {error}")
        for state in report["stages"].values():
            if state["status"] == "not_run":
                state.update(status="blocked", reason="上游或运行环境失败，未执行不能算通过")
    finally:
        def cleanup(label, action):
            try:
                action()
            except Exception as error:
                report["success"] = False
                report["failures"].append(f"清理 {label} 失败：{type(error).__name__}: {error}")

        for process, handle in reversed(processes):
            cleanup(f"进程 {process.pid}", lambda: stop_process(process, handle))
        if "binaries" in report:
            cleanup("Worker/Chromium", lambda: stop_owned_workers(
                Path(report["binaries"]), report_dir / "browser", installed_bundles=report_dir / "data/packages/bundles",
            ))
        if postgres_started:
            cleanup("PostgreSQL", lambda: stop_postgres(container, report_dir / "postgres.log"))
        if browser_tmp is not None:
            cleanup("Chromium 临时目录", lambda: shutil.rmtree(browser_tmp))
        if "source" in report:
            cleanup("源码版本核对", lambda: report["source"].update(
                matches_current_worktree=(
                    source_fingerprint(fixture_public_key=fixture_public_key) == source_fingerprint(source) == report["source"]["sha256"]
                    and frontend_fingerprint() == report["source"]["frontend_sha256"]
                )))
        write_report(report_dir / "report.json", report)
        print(json.dumps({"success": report["success"], "stages": report["stages"], "report": str(report_dir / "report.json")}, ensure_ascii=False), flush=True)
    return 0 if report["success"] else 1


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, raise_interrupted)
    raise SystemExit(main())
