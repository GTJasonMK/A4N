"""Disposable local stack using the repository's existing process/health helpers."""

from __future__ import annotations

import base64
import errno
import fcntl
import hashlib
import json
import os
import secrets
import shutil
import socket
import subprocess
import time
import uuid
from contextlib import ExitStack, contextmanager
from pathlib import Path
from urllib.parse import quote

from run_browser_full_project_e2e import configure_onnxruntime, start_process, stop_process, wait_http
from run_cli_contract_e2e import Cli, checked
from run_creation_e2e import build_cache_paths, stop_owned_workers

from .dataset import read_json, require
from .evidence import save_json


ROOT = Path(__file__).resolve().parents[3]


def evaluation_build_paths():
    if ROOT.name in ("debug", "integration") and not any(os.environ.get(key) for key in ("CARGO_TARGET_DIR", "A4N_E2E_CARGO_TARGET_DIR")):
        return ROOT / "target", ROOT.parent / f".{ROOT.name}-build.lock"
    return build_cache_paths()


@contextmanager
def isolated_ports(count):
    # Keep per-port locks until shutdown; avoid ports used automatically by outbound clients.
    ephemeral_start = int(Path("/proc/sys/net/ipv4/ip_local_port_range").read_text().split()[0])
    first, last = 10240, min(ephemeral_start, 32768)
    require(0 < count <= last - first, "隔离端口范围不足")
    directory = ROOT / "data/.novel-eval-ports"
    directory.mkdir(parents=True, exist_ok=True, mode=0o700)
    start = secrets.randbelow(last - first)
    with ExitStack() as leases:
        ports = []
        for offset in range(last - first):
            port = first + (start + offset) % (last - first)
            lock = (directory / str(port)).open("a")
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                with socket.socket() as probe:
                    probe.bind(("127.0.0.1", port))
            except OSError as error:
                lock.close()
                if error.errno not in (errno.EAGAIN, errno.EADDRINUSE):
                    raise
                continue
            leases.enter_context(lock)
            ports.append(port)
            if len(ports) == count:
                yield ports
                return
        raise ValueError("没有足够的空闲隔离端口")


def wait_qdrant_grpc(port, process, timeout=60):
    deadline = time.monotonic() + timeout
    while True:
        require(process.poll() is None, "Qdrant 在 gRPC 端口就绪前退出")
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=1):
                return
        except OSError:
            require(time.monotonic() < deadline, "Qdrant gRPC 端口未就绪，不能启动 Server")
            time.sleep(.1)


def copy_evaluation_environment(source, destination, image):
    require((source / "setup.json").is_file(), "缺少源隔离环境")
    require(not destination.exists(), "继续运行必须使用新的隔离目录")
    destination.mkdir(mode=0o700, parents=True)
    shutil.copy2(source / "setup.json", destination / "setup.json")
    for name in ("bin", "qdrant"):
        shutil.copytree(source / name, destination / name)
    (destination / "postgres").mkdir(mode=0o700)
    with (destination / "copy.log").open("w") as output:
        subprocess.run(["docker", "run", "--rm", "--user", "0", "--entrypoint", "cp",
            "--mount", f"type=bind,src={source / 'postgres'},dst=/source,readonly",
            "--mount", f"type=bind,src={destination / 'postgres'},dst=/destination",
            image, "-a", "/source/.", "/destination/"], stdout=output, stderr=subprocess.STDOUT, check=True, timeout=120)


class IsolatedEnvironment:
    def __init__(self, directory: Path, image="postgres:16", *, resume=False):
        self.directory = directory.resolve()
        require(self.directory.is_relative_to(ROOT / "data"), "隔离运行目录必须在当前工作树 data/ 内")
        require(not self.directory.exists() or resume, "隔离环境必须使用新目录，恢复须显式 --resume")
        self.directory.mkdir(parents=True, mode=0o700, exist_ok=resume)
        self.image = image
        settings_path = self.directory / "setup.json"
        if resume:
            self.settings = read_json(settings_path)
        else:
            self.settings = {"run_id": uuid.uuid4().hex[:12], "password": secrets.token_urlsafe(32),
                "jwt_secret": secrets.token_urlsafe(32), "credential_key": base64.b64encode(secrets.token_bytes(32)).decode()}
            save_json(settings_path, self.settings)
        self.run_id = self.settings["run_id"]
        # Copies retain the indexed collection identity but own separate containers.
        self.container = "a4n-novel-eval-" + hashlib.sha256(str(self.directory).encode()).hexdigest()[:12]
        self.processes = []
        self.postgres_started = False
        self.resources = ExitStack()

    def start(self, name, command):
        process, log = start_process(command, cwd=self.directory, env=self.env, log_path=self.directory / (name + ".log"))
        self.processes.append((process, log))
        return process

    def __enter__(self):
        try:
            password = self.settings["password"]
            self.env = {key: value for key, value in os.environ.items() if not key.startswith("A4N_")}
            # Each sandbox launches many workers; avoid one CPU-sized thread pool per process.
            self.env.setdefault("TOKIO_WORKER_THREADS", "2")
            save_json(self.directory / "runtime-settings.json", {"tokio_worker_threads": self.env["TOKIO_WORKER_THREADS"]})
            pg_env = {**self.env, "POSTGRES_PASSWORD": password}
            workers = json.loads((ROOT / "crates/process/a4n-process-catalog/worker-catalog.json").read_text())
            pg_port, api_port, qhttp, qgrpc, control_port, *worker_ports = self.resources.enter_context(isolated_ports(5 + len(workers)))
            pgdata = self.directory / "postgres"
            pgdata.mkdir(exist_ok=True, mode=0o700)
            with (self.directory / "postgres.log").open("w") as log:
                subprocess.run(["docker", "run", "-d", "--name", self.container, "--shm-size=256m", "-e", "POSTGRES_PASSWORD",
                    "-e", "POSTGRES_USER=a4n_eval", "-e", "POSTGRES_DB=novel_eval", "-p", f"127.0.0.1:{pg_port}:5432",
                    "--mount", f"type=bind,src={pgdata},dst=/var/lib/postgresql/data",
                    self.image], env=pg_env, stdout=log, stderr=subprocess.STDOUT, check=True, timeout=60)
                self.postgres_started = True
                for _ in range(100):
                    ready = subprocess.run(["docker", "exec", self.container, "pg_isready", "-h", "127.0.0.1", "-U", "a4n_eval", "-d", "novel_eval"],
                                           stdout=log, stderr=subprocess.STDOUT, timeout=5)
                    if ready.returncode == 0:
                        break
                    time.sleep(.2)
                else:
                    raise ValueError("隔离 PostgreSQL 未就绪")
            # Stop dotenv's parent search; no user database or public provider defaults enter this stack.
            (self.directory / ".env").write_text("# All test settings are supplied by the runner.\n")
            self.env.update({"A4N_DATABASE_URL": f"postgres://a4n_eval:{quote(password, safe='')}@127.0.0.1:{pg_port}/novel_eval",
                "A4N_TEST_DATABASE_URL": f"postgres://a4n_eval:{quote(password, safe='')}@127.0.0.1:{pg_port}/novel_eval",
                "A4N_JWT_SECRET": self.settings["jwt_secret"], "A4N_PROVIDER_CREDENTIAL_KEY": self.settings["credential_key"],
                "A4N_RUNTIME_PROFILE": "full", "A4N_MANAGED_SIDECARS": "0", "A4N_WEB_ADDR": f"127.0.0.1:{api_port}",
                "A4N_CONTROL_ADDR": f"127.0.0.1:{control_port}", "A4N_DATA_DIR": str(self.directory / "runtime"),
                "A4N_CACHE_DIR": str(self.directory / "cache"), "A4N_TEMP_DIR": str(self.directory / "tmp"),
                "A4N_LOG_DIR": str(self.directory / "logs"), "TMPDIR": str(self.directory / "tmp"),
                "A4N_QDRANT_URL": f"http://127.0.0.1:{qgrpc}", "A4N_QDRANT_COLLECTION": "novel_eval_" + self.run_id,
                "A4N_BOOTSTRAP_ADMIN_USERNAME": "novel-eval", "A4N_BOOTSTRAP_ADMIN_EMAIL": "novel-eval@example.invalid",
                "A4N_BOOTSTRAP_ADMIN_PASSWORD": password, "A4N_EVAL_PASSWORD": password,
                "A4N_PROMPT_SERVICE_PROMPTS_DIR": str(ROOT / "prompts"), "A4N_FRONTEND_DIST": str(ROOT / "frontend/dist"),
                "A4N_CONTROL_BINARY": str(self.directory / "bin/a4n-server"), "A4N_EDGE_BINARY": str(self.directory / "bin/a4n-server"),
                "RUST_LOG": "warn"})
            for name in ("runtime", "cache", "tmp", "logs"):
                (self.directory / name).mkdir(mode=0o700, exist_ok=True)
            (self.directory / "bin").mkdir(exist_ok=True)
            for binary in ("a4n-server", "a4n", "a4n-migration", "a4n-novel-planning-worker"):
                destination = self.directory / "bin" / binary
                if not destination.exists():
                    shutil.copy2(evaluation_build_paths()[0] / "debug" / binary, destination)
            existing = ROOT / "data/cache/embedding-models"
            if existing.is_dir() and not (self.directory / "cache/embedding-models").exists():
                shutil.copytree(existing, self.directory / "cache/embedding-models", symlinks=True)
            for worker, port in zip(workers, worker_ports, strict=True):
                self.env[worker["addr_env"]] = f"127.0.0.1:{port}"
                self.env[worker["addr_env"].removesuffix("_ADDR") + "_BINARY"] = str(self.directory / "bin" /
                    ("a4n-novel-planning-worker" if worker["binary"] == "a4n-novel-planning-worker" else "a4n-server"))
            configure_onnxruntime(self.env)
            save_json(self.directory / "qdrant.yaml", {"storage": {"storage_path": str(self.directory / "qdrant")},
                "service": {"host": "127.0.0.1", "http_port": qhttp, "grpc_port": qgrpc}, "telemetry_disabled": True})
            qdrant = self.start("qdrant", [str(ROOT / "tools/qdrant/bin/qdrant"), "--config-path", str(self.directory / "qdrant.yaml")])
            # Qdrant opens HTTP only after serial recovery of all copied project collections.
            wait_http(f"http://127.0.0.1:{qhttp}/healthz", process=qdrant, timeout=600)
            # HTTP health can succeed while restored collections still delay gRPC startup.
            wait_qdrant_grpc(qgrpc, qdrant)
            with (self.directory / "migration.log").open("w") as log:
                subprocess.run([str(self.directory / "bin/a4n-migration")], cwd=self.directory, env=self.env,
                               stdout=log, stderr=subprocess.STDOUT, check=True, timeout=60)
            server = self.start("server", [str(self.directory / "bin/a4n-server")])
            self.server_url = f"http://127.0.0.1:{api_port}"
            wait_http(self.server_url + "/api/health", process=server, timeout=90)
            self.cli = Cli(str(self.directory / "bin/a4n"), self.server_url, self.directory / "cli.json", self.directory / "context.json", 600, self.env)
            checked(self.cli, ["health"], "health")
            checked(self.cli, ["capabilities", "check"], "CLI/Server compatibility")
            checked(self.cli, ["auth", "login", "--username", "novel-eval", "--password-stdin"], "login", password + "\n")
            for package in ("ai-workflow", "vector-rag"):
                checked(self.cli, ["call", "start_package_lifecycle", "--args", "-", "--allow-destructive"], "enable " + package,
                    json.dumps({"input": {"package_id": package, "action": "enable", "operation_id": str(uuid.uuid4())}}))
            return self
        except BaseException:
            self.__exit__(None, None, None)
            raise

    def config(self, models):
        return {"isolated": True, "database_url": self.env["A4N_DATABASE_URL"], "server": self.server_url,
            "a4n": str(self.directory / "bin/a4n"), "username": "novel-eval", "password_env": "A4N_EVAL_PASSWORD", "user_id": 1,
            "models": models, "qdrant_url": self.env["A4N_QDRANT_URL"], "qdrant_collection": self.env["A4N_QDRANT_COLLECTION"],
            "embedding_cache": str(self.directory / "cache/embedding-models")}

    def __exit__(self, *_):
        errors = []
        for process, handle in reversed(self.processes):
            try:
                stop_process(process, handle)
            except Exception as error:
                errors.append(type(error).__name__)
        self.processes.clear()
        try:
            stop_owned_workers(self.directory / "bin")
        except Exception as error:
            errors.append(type(error).__name__)
        if self.postgres_started:
            try:
                result = subprocess.run(["docker", "rm", "--volumes", "--force", self.container], capture_output=True, timeout=30)
                if result.returncode:
                    errors.append("PostgreSQL cleanup failed")
            except (OSError, subprocess.SubprocessError) as error:
                errors.append(type(error).__name__)
            self.postgres_started = False
        self.resources.close()
        require(not errors, "隔离资源清理失败：" + ", ".join(errors))
