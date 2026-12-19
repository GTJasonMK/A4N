verify_required_processes() {
    local app="$1"
    shift
    local paths relative binary executable pid
    local -a candidates=() running=()
    paths="$(python3 - "$app/release-manifest.json" "$@" <<'PY'
import json
import re
import sys
from pathlib import Path

manifest = json.loads(Path(sys.argv[1]).read_text())
by_role = {entry["service"]: entry["path"] for entry in manifest["binaries"]}
for role in sys.argv[2:]:
    relative = by_role.get(role, "")
    if not re.fullmatch(r"bin/[a-z0-9-]+", relative):
        raise SystemExit(f"missing or invalid Core process: {role}")
    print(relative)
PY
)"
    while IFS= read -r relative; do
        [[ -n "$relative" ]] || continue
        test -x "$app/$relative"
        binary="${relative#bin/}"
        executable="$(readlink -f "$app/$relative")"
        for _ in {1..30}; do
            running=()
            mapfile -t candidates < <(pgrep -f -- "(^|/)${binary}([[:space:]]|$)" || true)
            for pid in "${candidates[@]}"; do
                if [[ "$(readlink "/proc/$pid/exe" 2>/dev/null)" == "$executable" ]]; then
                    running+=("$pid")
                fi
            done
            (("${#running[@]}" == 1)) && break
            sleep 1
        done
        if (("${#running[@]}" != 1)); then
            echo "Core 组件未以独立进程运行: $binary" >&2
            return 1
        fi
    done <<<"$paths"
}

remote_release_script() {
    local argument
    local -a quoted=()
    for argument in "$@"; do
        quoted+=("$(remote_shell_quote "$argument")")
    done
    { declare -f verify_required_processes; cat; } |
        ssh "${SSH_OPTS[@]}" "$REMOTE" 'bash -s --' "${quoted[@]}"
}

replace_remote_delta() {
    log_section "远端增量替换（组件文件原子更新）"
    remote_release_script "$REMOTE_DIR" "$REMOTE_PACKAGE" "$REMOTE_SERVICE" "${REQUIRED_PROCESSES[@]}" <<'REMOTE' || return $?
set -euo pipefail
app="$1"
package_path="$2"
service="$3"
shift 3
stage="$app/.deploy-delta"
state="$app/.deploy-state/current.json"
rm -rf "$stage"
mkdir -p "$stage"
cleanup_delta_stage() {
    rm -rf "$stage"
}
trap cleanup_delta_stage EXIT
tar -xzf "$package_path" -C "$stage"
test -f "$stage/delta-manifest.json"
test -f "$stage/release-manifest.json"
test -f "$stage/release-manifest.sha256"

changed_files="$stage/.changed-files"
python3 - "$stage/delta-manifest.json" "$stage" "$state" > "$changed_files" <<'PY'
import hashlib
import json
import pathlib
import sys

manifest_path = pathlib.Path(sys.argv[1]).resolve()
root = manifest_path.parent
delta = json.loads(manifest_path.read_text())
state_path = pathlib.Path(sys.argv[3])
state = json.loads(state_path.read_text())
if delta.get("schema_version") != 1 or delta.get("mode") != "delta":
    raise SystemExit("invalid delta manifest")
if state.get("release_id") != delta.get("base_release_id"):
    raise SystemExit(42)
release_manifest = root / "release-manifest.json"
release_id = hashlib.sha256(release_manifest.read_bytes()).hexdigest()
if release_id != delta.get("target_release_id"):
    raise SystemExit("delta target release does not match release manifest")
seen = set()
for entry in delta.get("files", []):
    relative = entry.get("path")
    kind = entry.get("kind")
    if not isinstance(relative, str) or relative in seen:
        raise SystemExit("delta file list is invalid")
    seen.add(relative)
    candidate = pathlib.PurePosixPath(relative)
    if candidate.is_absolute() or any(part in {"", ".", ".."} for part in candidate.parts):
        raise SystemExit(f"unsafe delta path: {relative}")
    if kind == "directory":
        if relative not in {"static", "prompts"}:
            raise SystemExit(f"unsupported delta directory: {relative}")
        if not (root / relative).is_dir():
            raise SystemExit(f"missing delta directory: {relative}")
    elif kind == "file":
        if (not relative.startswith("bin/") or not (root / pathlib.Path(*candidate.parts)).is_file()):
            raise SystemExit(f"missing or unsafe delta file: {relative}")
        if relative.startswith("bin/services/"):
            expected = {
                entry.get("path")
                for entry in json.loads(release_manifest.read_text()).get("runtime_files", [])
            }
            if relative not in expected:
                raise SystemExit(f"unlisted shared runtime file: {relative}")
    else:
        raise SystemExit(f"invalid delta file kind: {relative}")
    print(f"{kind}\t{relative}")
PY

current_manifest_id="$(sha256sum "$app/release-manifest.json" | cut -d' ' -f1)"
base_release_id="$(python3 - "$state" <<'PY'
import json
import sys
print(json.loads(open(sys.argv[1]).read()).get("release_id", ""))
PY
)"
expected_base_id="$(python3 - "$stage/delta-manifest.json" <<'PY'
import json
import sys
print(json.loads(open(sys.argv[1]).read()).get("base_release_id", ""))
PY
)"
if [[ -z "$base_release_id" || "$current_manifest_id" != "$base_release_id" || "$base_release_id" != "$expected_base_id" ]]; then
    echo "远端 release 基线不一致，需要全量部署" >&2
    rm -rf "$stage"
    exit 42
fi

restart_host_required=false
host_managed_paths="$(python3 - "$stage/release-manifest.json" "$@" <<'PY'
import json
import sys
from pathlib import Path

manifest = json.loads(Path(sys.argv[1]).read_text())
# Server watches the Core Workers. Optional Workers and Services start in Control.
roles = {"host", *manifest["services"], *(set(manifest["workers"]) - set(sys.argv[2:]))}
for entry in manifest.get("binaries", []):
    if entry.get("service") in roles:
        print(entry["path"])
PY
)"
while IFS=$'\t' read -r kind relative; do
    if [[ "$kind" == file ]] && { [[ "$relative" == bin/services/* ]] || grep -Fxq -- "$relative" <<< "$host_managed_paths"; }; then
        restart_host_required=true
    fi
done < "$changed_files"

mkdir -p "$app/backups"
backup="$(mktemp -d "$app/backups/deploy-$(date +%Y%m%d%H%M%S)-XXXXXX")"
applied=false
service_stopped=false

restore_delta() {
    local status=$?
    if [[ "$applied" == true && "$status" -ne 0 ]]; then
        if [[ "$restart_host_required" == true ]]; then
            service_stopped=true
            sudo systemctl stop "$service" >/dev/null 2>&1 || true
        fi
        while IFS=$'\t' read -r kind relative; do
            [[ -n "$relative" ]] || continue
            if [[ "$kind" == directory ]]; then
                rm -rf "$app/$relative"
                [[ -d "$backup/$relative" ]] && cp -a "$backup/$relative" "$app/$relative"
            elif [[ -f "$backup/$relative" ]]; then
                install -m 755 "$backup/$relative" "$app/$relative"
            else
                rm -f "$app/$relative"
            fi
        done < "$changed_files"
        if [[ -f "$backup/release-manifest.json" ]]; then
            install -m 644 "$backup/release-manifest.json" "$app/release-manifest.json"
        else
            rm -f "$app/release-manifest.json"
        fi
        if [[ -f "$backup/release-manifest.sha256" ]]; then
            install -m 644 "$backup/release-manifest.sha256" "$app/release-manifest.sha256"
        else
            rm -f "$app/release-manifest.sha256"
        fi
    fi
    if [[ "$service_stopped" == true ]]; then
        sudo systemctl start "$service" >/dev/null 2>&1 || true
    fi
    rm -rf "$stage"
    exit "$status"
}
trap restore_delta EXIT

cp -a "$app/release-manifest.json" "$backup/release-manifest.json"
cp -a "$app/release-manifest.sha256" "$backup/release-manifest.sha256"
while IFS=$'\t' read -r kind relative; do
    [[ -n "$relative" ]] || continue
    if [[ "$kind" == directory ]]; then
        [[ -d "$app/$relative" ]] && cp -a "$app/$relative" "$backup/$relative"
    elif [[ -f "$app/$relative" ]]; then
        mkdir -p "$backup/$(dirname "$relative")"
        cp -a "$app/$relative" "$backup/$relative"
    fi
done < "$changed_files"

if [[ "$restart_host_required" == true ]]; then
    service_stopped=true
    sudo systemctl stop "$service"
    if systemctl is-active --quiet "$service"; then
        echo "服务停止失败: $service" >&2
        exit 1
    fi
fi
applied=true
while IFS=$'\t' read -r kind relative; do
    [[ -n "$relative" ]] || continue
    if [[ "$kind" == directory ]]; then
        rm -rf "$app/$relative.new"
        cp -a "$stage/$relative" "$app/$relative.new"
        rm -rf "$app/$relative"
        mv "$app/$relative.new" "$app/$relative"
    else
        destination="$app/$relative"
        mkdir -p "$(dirname "$destination")"
        install -m 755 "$stage/$relative" "$destination.new"
        mv "$destination.new" "$destination"
    fi
done < "$changed_files"

install -m 644 "$stage/release-manifest.json" "$app/release-manifest.json.new"
mv "$app/release-manifest.json.new" "$app/release-manifest.json"
install -m 644 "$stage/release-manifest.sha256" "$app/release-manifest.sha256.new"
mv "$app/release-manifest.sha256.new" "$app/release-manifest.sha256"

python3 - "$app" "$app/release-manifest.json" <<'PY'
import hashlib
import json
import pathlib
import sys

root = pathlib.Path(sys.argv[1]).resolve()
manifest = json.loads(pathlib.Path(sys.argv[2]).read_text())
for entry in manifest["binaries"] + manifest["tools"] + manifest["runtime_files"]:
    relative = entry["path"]
    candidate = pathlib.PurePosixPath(relative)
    if candidate.is_absolute() or not relative.startswith("bin/") or any(part in {"", ".", ".."} for part in candidate.parts):
        raise SystemExit(f"unsafe release path: {relative}")
    path = (root / pathlib.Path(*candidate.parts)).resolve()
    if root not in path.parents or not path.is_file():
        raise SystemExit(f"missing release path: {relative}")
    actual = hashlib.sha256(path.read_bytes()).hexdigest()
    if actual.lower() != entry["sha256"].lower():
        raise SystemExit(f"release checksum mismatch: {relative}")
PY
(cd "$app" && sha256sum -c release-manifest.sha256 >/dev/null)
if [[ "$restart_host_required" == true ]]; then
    sudo systemctl start "$service"
    service_stopped=false
fi
health=""
for _ in {1..60}; do
    if systemctl is-active --quiet "$service" \
        && health="$(curl -fsS --connect-timeout 1 --max-time 1 http://127.0.0.1:8080/api/health 2>/dev/null)" \
        && [[ "$health" == "ok" ]]; then
        break
    fi
    health=""
    sleep 1
done
[[ "$health" == "ok" ]] || { echo "增量替换后 Host health 异常" >&2; exit 1; }
verify_required_processes "$app" "$@"
echo "backup=$backup"
echo "release_id=$(sha256sum "$app/release-manifest.json" | cut -d' ' -f1)"
echo "health=$health"
trap - EXIT
rm -rf "$stage"
REMOTE
    log_ok "远端增量替换与 Host health 校验完成"
}
prepare_active_state() {
    ruby "$DEPLOY_PLAN_TOOL" record \
        --plan "$DEPLOY_PLAN_PATH" \
        --manifest "$PACKAGE_DIR/release-manifest.json" \
        --output "$DEPLOY_STATE_JSON_PATH" \
        --status active \
        --deployment-id "$DEPLOY_ID" \
        --started-at "$DEPLOY_STARTED_AT" \
        --remote "$REMOTE" \
        --remote-dir "$REMOTE_DIR" \
        --service "$REMOTE_SERVICE" \
        --public-app-url "$PUBLIC_APP_URL" \
        --public-base-path "$PUBLIC_BASE_PATH" \
        --api-base-url "$API_BASE_URL"
}

sync_remote_state() {
    log_section "更新远端部署状态"
    ssh "${SSH_OPTS[@]}" "$REMOTE" 'bash -s' -- "$REMOTE_DIR" <<'REMOTE'
set -euo pipefail
app="$1"
mkdir -p "$app/.deploy-state"
REMOTE
    scp "${SSH_OPTS[@]}" "$DEPLOY_STATE_JSON_PATH" "$REMOTE:$REMOTE_STATE_PATH.tmp"
    ssh "${SSH_OPTS[@]}" "$REMOTE" 'bash -s' -- "$REMOTE_DIR" <<'REMOTE'
set -euo pipefail
app="$1"
mv "$app/.deploy-state/current.json.tmp" "$app/.deploy-state/current.json"
REMOTE
    log_ok "远端部署状态已原子更新"
}

replace_remote_app() {
    log_section "远端预校验、停服、替换与迁移"
    remote_release_script "$REMOTE_DIR" "$REMOTE_PACKAGE" "$REMOTE_SERVICE" "${REQUIRED_PROCESSES[@]}" <<'REMOTE'
set -euo pipefail
app="$1"
package_path="$2"
service="$3"
shift 3
database_url="$(python3 - "$app/.env" <<'PY'
import pathlib
import sys

for raw_line in pathlib.Path(sys.argv[1]).read_text().splitlines():
    line = raw_line.strip()
    if not line or line.startswith("#") or "=" not in line:
        continue
    key, value = line.split("=", 1)
    if key.strip() != "A4N_DATABASE_URL":
        continue
    value = value.strip()
    if len(value) >= 2 and value[0] == value[-1] and value[0] in {"'", '"'}:
        value = value[1:-1]
    if not value:
        raise SystemExit("A4N_DATABASE_URL is empty")
    print(value)
    break
else:
    raise SystemExit("A4N_DATABASE_URL is missing")
PY
)"
case "$database_url" in
    postgres://*|postgresql://*) ;;
    *) echo "A4N_DATABASE_URL 必须使用 postgres:// 或 postgresql://" >&2; exit 1 ;;
esac

rm -rf "$app/.deploy-new" "$app/.deploy-delta"
mkdir -p "$app/.deploy-new"
tar -xzf "$package_path" -C "$app/.deploy-new"
test -f "$app/.deploy-new/release-manifest.json"
test -f "$app/.deploy-new/release-manifest.sha256"
test -f "$app/.deploy-new/static/index.html"
(cd "$app/.deploy-new" && sha256sum -c release-manifest.sha256 >/dev/null)

managed_files="$app/.deploy-new/.managed-files"
python3 - "$app/.deploy-new/release-manifest.json" "$app/release-manifest.json" > "$managed_files" <<'PY'
import json
import re
import sys
from pathlib import Path

managed = set()
for index, path in enumerate(map(Path, sys.argv[1:])):
    if index > 0 and not path.exists():
        continue
    root = path.parent.resolve()
    manifest = json.loads(path.read_text())
    hashes = {}
    for entry in manifest["binaries"] + manifest["tools"] + manifest["runtime_files"]:
        relative = entry["path"]
        if not re.fullmatch(r"bin/(?:services/)?[a-zA-Z0-9._-]+", relative):
            raise SystemExit(f"unsafe release manifest path: {relative}")
        if hashes.setdefault(relative, entry["sha256"]) != entry["sha256"]:
            raise SystemExit(f"inconsistent release hashes: {relative}")
        candidate = (root / relative).resolve()
        if root not in candidate.parents or (index == 0 and not candidate.is_file()):
            raise SystemExit(f"missing or unsafe release manifest file: {relative}")
        managed.add(relative)
    for entry in manifest["runtime_files"]:
        name = entry["name"]
        # Linux external executables use catalog IDs without an extension.
        if re.fullmatch(r"[a-z0-9][a-z0-9-]*", name) and entry["path"] == f"bin/services/{name}":
            relative = f"licenses/{name}.txt"
            license_path = (root / relative).resolve()
            if root not in license_path.parents or (index == 0 and not license_path.is_file()):
                raise SystemExit(f"missing or unsafe license for {name}")
            managed.add(relative)
    if "prompt" in manifest["services"]:
        if index == 0 and not (root / "prompts/_registry.yaml").is_file():
            raise SystemExit("release is missing the prompt registry")
        managed.add("prompts")
print("\n".join(sorted(managed)))
PY
mapfile -t managed_files < "$managed_files"
((${#managed_files[@]} > 0))
managed_files+=(static)

service_stopped=false
deployment_applied=false
restart_after_failure() {
    local status=$?
    if [[ "$status" -ne 0 && "$deployment_applied" == true ]]; then
        if [[ "$service_stopped" != true ]]; then
            service_stopped=true
            sudo systemctl stop "$service" >/dev/null 2>&1 || true
        fi
        for relative in "${managed_files[@]}"; do
            destination="$app/$relative"
            if [[ "$relative" == static || "$relative" == prompts ]]; then
                rm -rf "$destination" "$destination.new"
                if [[ -d "$backup/$relative" ]]; then cp -a "$backup/$relative" "$destination"; fi
            elif [[ -f "$backup/$relative" ]]; then
                mkdir -p "$(dirname "$destination")"
                rm -f "$destination.new"
                cp -a "$backup/$relative" "$destination.new"
                mv "$destination.new" "$destination"
            else
                rm -f "$destination" "$destination.new"
            fi
        done
        for relative in release-manifest.json release-manifest.sha256; do
            if [[ -f "$backup/$relative" ]]; then
                cp -a "$backup/$relative" "$app/$relative.restore"
                mv "$app/$relative.restore" "$app/$relative"
            else
                rm -f "$app/$relative"
            fi
        done
        rm -rf "$app/.deploy-new"
    fi
    if [[ "$service_stopped" == true ]]; then
        sudo systemctl start "$service" || true
    fi
    exit "$status"
}
trap restart_after_failure EXIT

service_stopped=true
sudo systemctl stop "$service"
if systemctl is-active --quiet "$service"; then
    echo "服务停止失败: $service" >&2
    exit 1
fi
mkdir -p "$app/backups" "$app/bin"
backup="$(mktemp -d "$app/backups/deploy-$(date +%Y%m%d%H%M%S)-XXXXXX")"
for relative in "${managed_files[@]}"; do
    if [[ -e "$app/$relative" || -L "$app/$relative" ]]; then
        mkdir -p "$backup/$(dirname "$relative")"
        cp -a "$app/$relative" "$backup/$relative"
    fi
done
for relative in release-manifest.json release-manifest.sha256; do
    if [[ -f "$app/$relative" ]]; then cp -a "$app/$relative" "$backup/$relative"; fi
done
deployment_applied=true

for relative in "${managed_files[@]}"; do
    destination="$app/$relative"
    staged="$app/.deploy-new/$relative"
    if [[ "$relative" == static || "$relative" == prompts ]]; then
        rm -rf "$destination.new"
        if [[ -d "$staged" ]]; then cp -a "$staged" "$destination.new"; fi
        rm -rf "$destination"
        if [[ -d "$destination.new" ]]; then mv "$destination.new" "$destination"; fi
    elif [[ -f "$staged" ]]; then
        mkdir -p "$(dirname "$destination")"
        mode=755
        [[ "$relative" != licenses/* ]] || mode=644
        install -m "$mode" "$staged" "$destination.new"
        mv "$destination.new" "$destination"
    else
        rm -f "$destination"
    fi
done

for relative in release-manifest.json release-manifest.sha256; do
    install -m 644 "$app/.deploy-new/$relative" "$app/$relative.new"
    mv "$app/$relative.new" "$app/$relative"
done

A4N_DATABASE_URL="$database_url" "$app/bin/a4n-migration"
sudo systemctl start "$service"
service_stopped=false
health=""
for _ in {1..60}; do
    if systemctl is-active --quiet "$service" \
        && health="$(curl -fsS --connect-timeout 1 --max-time 1 http://127.0.0.1:8080/api/health 2>/dev/null)" \
        && [[ "$health" == "ok" ]]; then
        break
    fi
    health=""
    sleep 1
done
[[ "$health" == "ok" ]] || {
    echo "全量部署后 Host health 未就绪" >&2
    systemctl status "$service" --no-pager --lines=80 >&2 || true
    journalctl -u "$service" --since "2 minutes ago" --no-pager | tail -n 120 >&2 || true
    exit 1
}
verify_required_processes "$app" "$@"
rm -rf "$app/.deploy-new"

echo "backup=$backup"
ls -lh "$app/bin/a4n-server" "$app/bin/a4n-control" "$app/bin/a4n-migration"
find "$app/static" -maxdepth 2 -type f | wc -l
du -sh "$app/static"
trap - EXIT
REMOTE
    log_ok "远端文件替换与数据库迁移完成"
}

update_remote_public_app_env() {
    log_section "更新远端公网入口"
    ssh "${SSH_OPTS[@]}" "$REMOTE" 'bash -s' -- "$REMOTE_DIR" "$PUBLIC_APP_URL" <<'REMOTE'
set -euo pipefail
app="$1"
public_app_url="$2"
env_file="$app/.env"
test -f "$env_file"
python3 - "$env_file" "$public_app_url" <<'PY'
import pathlib
import sys

env_path = pathlib.Path(sys.argv[1])
public_app_url = sys.argv[2].strip().rstrip("/")
lines = env_path.read_text().splitlines()
key = "A4N_PUBLIC_APP_URL"
written = False
out = []
for line in lines:
    if "=" in line and not line.lstrip().startswith("#"):
        current_key, _ = line.split("=", 1)
        if current_key == key:
            out.append(f"{key}={public_app_url}")
            written = True
            continue
    out.append(line)

if not written:
    out.append(f"{key}={public_app_url}")

env_path.write_text("\n".join(out) + "\n")
PY
grep '^A4N_PUBLIC_APP_URL=' "$env_file"
REMOTE
    log_ok "远端 A4N_PUBLIC_APP_URL 已更新"
}

verify_remote_runtime() {
    log_section "远端运行时校验"
    remote_release_script "$REMOTE_DIR" "$REMOTE_SERVICE" "${REQUIRED_PROCESSES[@]}" <<'REMOTE'
set -euo pipefail
app="$1"
service="$2"
shift 2
systemctl is-active --quiet "$service"
test -x "$app/bin/a4n-server"
verify_required_processes "$app" "$@"
health=""
for _ in {1..60}; do
    if health="$(curl -fsS --connect-timeout 1 --max-time 1 http://127.0.0.1:8080/api/health 2>/dev/null)" \
        && [[ "$health" == "ok" ]]; then
        break
    fi
    health=""
    sleep 1
done
if [[ "$health" != "ok" ]]; then
    echo "内部 health 未在 60 秒内就绪: ${health:-连接失败}" >&2
    systemctl status "$service" --no-pager --lines=80 >&2 || true
    journalctl -u "$service" --since "2 minutes ago" --no-pager | tail -n 120 >&2 || true
    exit 1
fi
echo "service=$service"
echo "core_processes=$#"
echo "health=$health"
REMOTE
    log_ok "Core 组件均以独立进程运行，内部 health=ok"
}
