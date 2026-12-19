#!/usr/bin/env bash

if [[ -n "${A4N_SCRIPT_COMMON_SOURCED:-}" ]]; then
    return 0
fi
A4N_SCRIPT_COMMON_SOURCED=1

SCRIPT_LIB_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd "$SCRIPT_LIB_DIR/../.." && pwd)"

# 所有入口共用一套主缓存，避免同一依赖图被编进多个 target 目录。
# 调用者可为并行 agent 显式提供隔离 target；未设置时保留历史默认值。
if [[ -z "${CARGO_TARGET_DIR:-}" ]]; then
    export CARGO_TARGET_DIR="$PROJECT_ROOT/target"
fi

make_target_temp_dir() {
    local temp_root="$CARGO_TARGET_DIR/tmp"
    mkdir -p "$temp_root"
    mktemp -d "$temp_root/$1.XXXXXX"
}

ensure_frontend_dependencies() {
    local frontend_dir="$PROJECT_ROOT/frontend"
    [[ -d "$frontend_dir/node_modules" ]] && return
    log_warn "前端依赖未安装，执行 npm ci"
    (cd "$frontend_dir" && npm ci --silent)
    log_ok "前端依赖安装完成"
}

RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[0;33m'
CYAN='\033[0;36m'
MAGENTA='\033[0;35m'
BOLD='\033[1m'
NC='\033[0m'

log_section() {
    echo -e "${CYAN}━━━ $* ━━━${NC}"
}

log_ok() {
    echo -e "  ${GREEN}✓${NC} $*"
}

log_info() {
    echo -e "  ${CYAN}→${NC} $*"
}

log_warn() {
    echo -e "  ${YELLOW}⚠${NC} $*"
}

die() {
    echo -e "${RED}✗ $*${NC}" >&2
    exit 1
}

require_command() {
    command -v "$1" >/dev/null 2>&1 || die "未找到命令: $1"
}

stateful_worker_packages() {
    require_command node
    node -e '
      const entries = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8"));
      for (const binary of new Set(entries.map((entry) => entry.binary))) console.log(binary);
    ' "$PROJECT_ROOT/crates/process/a4n-process-catalog/worker-catalog.json"
}

OPTIONAL_COMPONENT_RELEASE_CONFIG='profile.release.opt-level="z"'

release_build_group_rows() {
    local shared_migrator="$1" workers core_workers services core_services package group
    shift
    workers="$(stateful_worker_packages)" || return
    core_workers="$(ruby "$PROJECT_ROOT/scripts/release_manifest.rb" worker-rows --package-set core | cut -f2)" || return
    services="$(sidecar_catalog_binaries)" || return
    core_services="$(sidecar_catalog_binaries core)" || return
    for package in "$@"; do
        if [[ "$package" == a4n-import-service ]]; then
            # Isolate the external ZIP decoders from ZIP writers.
            group=import
        elif [[ $'\n'$core_workers$'\n' == *$'\n'"$package"$'\n'* || ( "$package" == a4n-migration && "$shared_migrator" == true ) ]]; then
            group=worker
        elif [[ $'\n'$workers$'\n' == *$'\n'"$package"$'\n'* ]]; then
            group=optional-worker
        elif [[ $'\n'$core_services$'\n' == *$'\n'"$package"$'\n'* ]]; then
            group=core-service
        elif [[ $'\n'$services$'\n' == *$'\n'"$package"$'\n'* ]]; then
            group=service
        else
            group=host
        fi
        printf '%s\t%s\n' "$group" "$package"
    done
}

runtime_component_encoded_rustflags() {
    local target="$1" layout="$2" separator=$'\x1f' flags="${CARGO_ENCODED_RUSTFLAGS-}"
    local -a extra=(-C prefer-dynamic)
    if [[ -z "${CARGO_ENCODED_RUSTFLAGS+x}" ]]; then
        local -a inherited=()
        IFS=' ' read -r -a inherited <<< "${RUSTFLAGS:-}"
        flags="$(IFS=$separator; printf '%s' "${inherited[*]-}")"
    fi
    case "$target:$layout" in
        *linux*)
            # Rust dylib metadata embeds the build directory and changes the release file hash.
            extra+=("--remap-path-prefix=$PROJECT_ROOT=/a4n")
            ;;
        *apple-darwin:portable|macos-*:portable)
            extra+=(-C link-arg=-Wl,-rpath,@executable_path/services)
            ;;
        *apple-darwin:tauri)
            extra+=(-C link-arg=-Wl,-rpath,@executable_path/../Resources -C link-arg=-Wl,-rpath,@executable_path/services)
            ;;
    esac
    (IFS=$separator; printf '%s%s\n' "${flags:+$flags$separator}" "${extra[*]}")
}

copy_release_runtime_library() {
    local source="$1" destination="$2" target="$3"
    [[ ! "$source" -ef "$destination" ]] || die "发布运行库不能覆盖编译输入: $source"
    cp -L "$source" "$destination"
    case "$target" in
        *linux*)
            require_command objcopy
            # Rust dylib metadata is needed when linking, never when loading the installed copy.
            objcopy --remove-section=.rustc --strip-debug "$destination"
            ;;
    esac
}

worker_client_packages() {
    require_command node
    (cd "$PROJECT_ROOT" && cargo metadata --locked --no-deps --format-version 1) |
        node -e '
          const packages = JSON.parse(require("fs").readFileSync(0, "utf8")).packages;
          packages
            .map(({ name }) => name)
            .filter((name) => name.endsWith("-worker-client") || name === "a4n-artifact-media-client")
            .sort()
            .forEach((name) => console.log(name));
        '
}

sha256_file() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{print $1}'
    else
        die "未找到 SHA-256 工具: sha256sum 或 shasum"
    fi
}

qdrant_release_metadata() {
    local platform="$1"
    local version_file="$PROJECT_ROOT/tools/qdrant/VERSION"
    local releases_file="$PROJECT_ROOT/tools/qdrant/releases.tsv"
    local asset_pattern='^qdrant-[A-Za-z0-9._-]+\.(tar\.gz|zip)$'
    local version matches asset sha256 extra

    [[ -r "$version_file" ]] || die "缺少 Qdrant 版本文件: $version_file"
    [[ -r "$releases_file" ]] || die "缺少 Qdrant release 清单: $releases_file"
    version="$(tr -d '[:space:]' < "$version_file")"
    [[ "$version" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "无效 Qdrant 版本: $version"
    matches="$(awk -F '\t' -v platform="$platform" '$0 !~ /^#/ && $1 == platform { print $2 "\t" $3 }' "$releases_file")"
    [[ -n "$matches" && "$matches" != *$'\n'* ]] || die "Qdrant release 清单必须包含唯一平台: $platform"
    IFS=$'\t' read -r asset sha256 extra <<<"$matches"
    [[ "$asset" =~ $asset_pattern && "$sha256" =~ ^[0-9a-f]{64}$ && -z "$extra" ]] \
        || die "Qdrant release 清单条目无效: $platform"
    printf '%s\t%s\t%s\n' "$version" "$asset" "$sha256"
}

wait_for_qdrant() {
    local pid="$1"
    local log="$2"
    for _ in {1..300}; do
        if curl -fsS --max-time 1 http://127.0.0.1:6333/readyz >/dev/null 2>&1 \
            && (exec 3<>/dev/tcp/127.0.0.1/6334) 2>/dev/null; then
            return
        fi
        if ! kill -0 "$pid" 2>/dev/null; then
            tail -n 200 "$log" >&2
            die "Qdrant 在就绪前退出"
        fi
        sleep 0.1
    done
    tail -n 200 "$log" >&2
    die "Qdrant 启动超时"
}

onnxruntime_version() {
    local version_file="$PROJECT_ROOT/tools/onnxruntime/VERSION"
    local version
    [[ -r "$version_file" ]] || die "缺少 ONNX Runtime 版本文件: $version_file"
    version="$(tr -d '[:space:]' < "$version_file")"
    [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "无效 ONNX Runtime 版本: $version"
    printf '%s\n' "$version"
}

onnxruntime_root() {
    local data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
    local version
    version="$(onnxruntime_version)"
    printf '%s\n' "${A4N_ONNXRUNTIME_ROOT:-$data_home/a4n/onnxruntime/$version}"
}

configure_onnxruntime() {
    local root version_file version expected_version lib_dir library runtime_path_var toolchain_lib_dir
    root="$(onnxruntime_root)"
    expected_version="$(onnxruntime_version)"
    version_file="$root/VERSION_NUMBER"
    lib_dir="$root/lib"

    case "$(uname -s)" in
        Linux)
            library="$lib_dir/libonnxruntime.so"
            runtime_path_var="LD_LIBRARY_PATH"
            ;;
        Darwin)
            library="$lib_dir/libonnxruntime.dylib"
            runtime_path_var="DYLD_LIBRARY_PATH"
            ;;
        MINGW*|MSYS*|CYGWIN*)
            library="$lib_dir/onnxruntime.dll"
            runtime_path_var="PATH"
            ;;
        *) return 1 ;;
    esac

    [[ -r "$version_file" ]] || return 1
    version="$(tr -d '[:space:]' < "$version_file")"
    [[ "$version" == "$expected_version" ]] || return 1
    [[ -r "$library" ]] || return 1

    export A4N_ONNXRUNTIME_ROOT="$root"
    toolchain_lib_dir="$lib_dir"
    if [[ "$runtime_path_var" == "PATH" ]] && command -v cygpath >/dev/null 2>&1; then
        toolchain_lib_dir="$(cygpath -w "$lib_dir")"
    fi
    export ORT_LIB_PATH="$toolchain_lib_dir"
    export ORT_PREFER_DYNAMIC_LINK=1
    local runtime_path="${!runtime_path_var:-}"
    case ":$runtime_path:" in
        *":$lib_dir:"*) ;;
        *) export "$runtime_path_var=$lib_dir${runtime_path:+:$runtime_path}" ;;
    esac
}

require_onnxruntime() {
    if configure_onnxruntime; then
        return 0
    fi

    local root version
    root="$(onnxruntime_root)"
    version="$(onnxruntime_version)"
    die "缺少 ONNX Runtime $version 动态库: $root；请先运行 ./scripts/dev/setup-onnxruntime.sh"
}

require_tauri_system_libraries() {
    [[ "$(uname -s)" == "Linux" ]] || return 0
    require_command pkg-config

    local missing=()
    local package
    for package in webkit2gtk-4.1 gtk+-3.0 javascriptcoregtk-4.1; do
        pkg-config --exists "$package" || missing+=("$package")
    done
    if ! pkg-config --exists appindicator3-0.1 \
        && ! pkg-config --exists ayatana-appindicator3-0.1; then
        missing+=("appindicator3-0.1 或 ayatana-appindicator3-0.1")
    fi
    ((${#missing[@]} == 0)) \
        || die "缺少 Tauri Linux 系统库: ${missing[*]}；请安装 WebKitGTK、GTK3 和 AppIndicator 开发包"
}

cargo_graph_uses_onnxruntime() {
    local edge_kinds=$1
    shift
    local dependency_tree
    if ! dependency_tree=$(cd "$PROJECT_ROOT" && cargo tree -e "$edge_kinds" --prefix none "$@"); then
        die "无法解析 Cargo 依赖图，不能判断当前命令是否需要 ONNX Runtime"
    fi
    grep -Fq 'a4n-embedding-fastembed v' <<<"$dependency_tree"
}

cargo_package_dir() {
    local package="$1"
    [[ "$package" =~ ^[a-zA-Z0-9_-]+$ ]] || return 1
    local manifests=("$PROJECT_ROOT"/crates/*/"$package"/Cargo.toml)
    [[ ${#manifests[@]} == 1 && -f "${manifests[0]}" ]] || {
        printf '无法唯一定位 Cargo package: %s\n' "$package" >&2
        return 1
    }
    printf '%s\n' "${manifests[0]%/Cargo.toml}"
}

sidecar_catalog_rows() {
    local package_set="${1:-}"
    require_command ruby
    if [[ -n "$package_set" ]]; then
        ruby "$PROJECT_ROOT/scripts/release_manifest.rb" service-rows --package-set "$package_set"
    else
        ruby "$PROJECT_ROOT/scripts/release_manifest.rb" service-rows
    fi
}

sidecar_catalog_binaries() {
    sidecar_catalog_rows "${1:-}" | cut -f2 | sort -u
}

package_set_requires_service() {
    local required_service="$1" rows service
    rows="$(sidecar_catalog_rows "${2:-}")" || die "无法解析能力包 Service 闭包"
    while IFS=$'\t' read -r service _; do
        [[ "$service" != "$required_service" ]] || return 0
    done <<<"$rows"
    return 1
}

package_set_requires_onnx() {
    package_set_requires_service embedding-local "${1:-}"
}

release_external_binary_names() {
    [[ -n "$1" ]] || return 0
    ruby "$PROJECT_ROOT/scripts/release_manifest.rb" external-binary-names --package-set "$1" --target "$2"
}

package_set_requires_prompts() {
    package_set_requires_service prompt "${1:-}"
}

release_tool_rows() {
    local package_set="${1:-}"
    if [[ $# -gt 0 ]]; then
        shift
    fi
    require_command ruby
    local args=(tool-rows)
    if [[ -n "$package_set" ]]; then
        args+=(--package-set "$package_set")
    fi
    ruby "$PROJECT_ROOT/scripts/release_manifest.rb" "${args[@]}" "$@"
}

release_tool_binaries() {
    release_tool_rows "$@" | cut -f2
}

release_tool_binary_for_package() {
    local requested_package="$1" rows package binary
    rows="$(release_tool_rows)" || return
    while IFS=$'\t' read -r package binary; do
        if [[ "$package" == "$requested_package" ]]; then
            printf '%s\n' "$binary"
            return
        fi
    done <<<"$rows"
    die "release tool catalog 缺少 package: $requested_package"
}

release_manifest_schema_version() {
    require_command ruby
    ruby "$PROJECT_ROOT/scripts/release_manifest.rb" schema-version
}

load_dotenv() {
    local env_file="${1:-$PROJECT_ROOT/.env}"
    if [[ -f "$env_file" ]]; then
        local -A existing_env=()
        local name value
        while IFS='=' read -r name value; do
            existing_env["$name"]="$value"
        done < <(env)

        set -a
        # shellcheck disable=SC1090
        source "$env_file"
        set +a

        for name in "${!existing_env[@]}"; do
            export "$name=${existing_env[$name]}"
        done
    fi
}

resolve_project_path() {
    local path="$1"
    case "$path" in
        /*) printf '%s\n' "$path" ;;
        *) printf '%s/%s\n' "$PROJECT_ROOT" "$path" ;;
    esac
}

print_script_usage() {
    local script="$1"
    local end_line="${2:-40}"
    sed -n "3,${end_line}s/^# \\{0,1\\}//p" "$script"
}
