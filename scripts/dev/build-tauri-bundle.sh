#!/usr/bin/env bash
#=============================================================================
# Build native Tauri bundle with release externalBin enabled.
#
# Usage:
#   ./scripts/dev/build-tauri-bundle.sh
#   ./scripts/dev/build-tauri-bundle.sh --target x86_64-unknown-linux-gnu
#   ./scripts/dev/build-tauri-bundle.sh --debug --no-bundle
#   ./scripts/dev/build-tauri-bundle.sh --no-build-sidecars
#   ./scripts/dev/build-tauri-bundle.sh --bundle-only --offline-capabilities DIR
#   ./scripts/dev/build-tauri-bundle.sh --package-set core
#   ./scripts/dev/build-tauri-bundle.sh --offline-capabilities DIR
#   ./scripts/dev/build-tauri-bundle.sh --full
#   ./scripts/dev/build-tauri-bundle.sh --dry-run
#
# This wrapper keeps the default tauri.conf.json friendly to cargo check, then
# merges tauri.sidecars.conf.json only for native bundle builds.
#=============================================================================

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=scripts/lib/common.sh
source "$SCRIPT_DIR/../lib/common.sh"

TAURI_SIDECAR_CONFIG="$PROJECT_ROOT/crates/host/a4n-tauri/tauri.sidecars.conf.json"
PREPARE_ARGS=()
TAURI_ARGS=()
CARGO_BUILD_ARGS=()
FULL_HOST=false
BUNDLE_DEBUG=false
DRY_RUN=false
RELEASE_BUILD=false
REUSE_SIDECARS=false
BUNDLE_ONLY=false
PACKAGE_SET=""
OFFLINE_CAPABILITIES=""
OFFLINE_SELECTION=()
OFFLINE_RESOURCES=""
TARGET_TRIPLE=""
TOOL_LAYOUT=(--native-desktop)
REQUIRES_ONNX=false
REQUIRES_PROMPTS=false

print_command() {
    local arg
    printf '  '
    for arg in "$@"; do
        printf '%q ' "$arg"
    done
    printf '\n'
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --target)
            if [[ $# -lt 2 || -z "${2:-}" ]]; then
                die "--target 需要提供 Rust target triple"
            fi
            TARGET_TRIPLE="$2"
            PREPARE_ARGS+=(--target "$2")
            TAURI_ARGS+=(--target "$2")
            shift 2
            ;;
        --debug)
            BUNDLE_DEBUG=true
            PREPARE_ARGS+=(--debug)
            TAURI_ARGS+=(--debug)
            shift
            ;;
        --release)
            PREPARE_ARGS+=(--release)
            RELEASE_BUILD=true
            shift
            ;;
        --full)
            FULL_HOST=true
            shift
            ;;
        --dry-run)
            DRY_RUN=true
            shift
            ;;
        --no-build-sidecars)
            REUSE_SIDECARS=true
            shift
            ;;
        --bundle-only)
            BUNDLE_ONLY=true
            REUSE_SIDECARS=true
            shift
            ;;
        --package-set)
            if [[ $# -lt 2 || -z "${2:-}" ]]; then
                die "--package-set 需要提供能力包集合"
            fi
            PACKAGE_SET="$2"
            PREPARE_ARGS+=(--package-set "$2")
            shift 2
            ;;
        --with-local-server)
            PREPARE_ARGS+=(--with-local-server)
            TOOL_LAYOUT=()
            shift
            ;;
        --offline-capabilities)
            [[ $# -ge 2 && -n "$2" ]] || die "--offline-capabilities 缺少目录"
            OFFLINE_CAPABILITIES="$2"
            shift 2
            ;;
        --offline-package-set)
            [[ $# -ge 2 && -n "$2" ]] || die "--offline-package-set 缺少能力包集合"
            OFFLINE_SELECTION=(--package-set "$2")
            shift 2
            ;;
        --help|-h)
            print_script_usage "$0" 14
            cat <<'EOF'

默认行为:
  build-tauri-bundle.sh 默认构建带启动迁移的 minimal host，并合并发布
  externalBin 配置。生成的 minimal Tauri host 未显式设置 A4N_RUNTIME_PROFILE
  时会以 sidecar + managed sidecars 启动。

  如需构建 embedded/full host，追加 --full。
  调试本机 HTTP Server 和 CLI 时，可追加 --with-local-server 将这些程序装入同一个包。
  --no-build-sidecars 复用 prepare-tauri-external-bin.sh 已准备的程序和运行库。
  --bundle-only 将已构建的同一目标、配置及能力集合封装成安装器，复用桌面程序与组件。
  --offline-capabilities DIR 将已签名索引和能力归档附在 Core 安装器中。
  --offline-package-set IDS 只附带所选离线能力及其依赖，需同时指定索引目录。
EOF
            exit 0
            ;;
        *)
            TAURI_ARGS+=("$1")
            shift
            ;;
    esac
done

# 未指定集合时，桌面安装器只交付 Core；完整集合必须显式使用 --package-set full。
if [[ -z "$PACKAGE_SET" ]]; then
    PACKAGE_SET="core"
    PREPARE_ARGS+=(--package-set "$PACKAGE_SET")
fi
bundle_output_dir="$CARGO_TARGET_DIR${TARGET_TRIPLE:+/$TARGET_TRIPLE}"
if [[ -z "$TARGET_TRIPLE" ]]; then
    TARGET_TRIPLE="$(rustc -vV | sed -n 's/^host: //p')"
fi
if ! $BUNDLE_DEBUG && ! $BUNDLE_ONLY && [[ "$TARGET_TRIPLE" == x86_64-unknown-linux-gnu ]] \
    && [[ -z "${CARGO_PROFILE_RELEASE_OPT_LEVEL:-}" ]]; then
    CARGO_BUILD_ARGS+=(--config 'profile.release.opt-level="z"')
fi
if [[ -n "$OFFLINE_CAPABILITIES" && "$PACKAGE_SET" != core ]]; then
    die "--offline-capabilities 需要 --package-set core，以免重复交付能力程序"
fi
if [[ ${#OFFLINE_SELECTION[@]} -ne 0 && -z "$OFFLINE_CAPABILITIES" ]]; then
    die "--offline-package-set 需要 --offline-capabilities"
fi

if $FULL_HOST; then
    CARGO_BUILD_ARGS+=(--features embedded-capabilities)
fi

prepare_command=("$SCRIPT_DIR/prepare-tauri-external-bin.sh" "${PREPARE_ARGS[@]}" ${TOOL_LAYOUT[@]+"${TOOL_LAYOUT[@]}"})
tool_binary_lines="$(release_tool_binaries "$PACKAGE_SET" ${TOOL_LAYOUT[@]+"${TOOL_LAYOUT[@]}"})"
BUNDLE_BINARIES=()
while IFS= read -r binary; do
    BUNDLE_BINARIES+=("$binary")
done <<<"$tool_binary_lines"
if package_set_requires_onnx "$PACKAGE_SET"; then
    REQUIRES_ONNX=true
fi
if $FULL_HOST || package_set_requires_prompts "$PACKAGE_SET"; then
    REQUIRES_PROMPTS=true
fi
if ! $DRY_RUN; then
    if $RELEASE_BUILD; then
        [[ -n "${TAURI_SIGNING_PRIVATE_KEY:-}" ]] || die "正式更新包构建必须设置 TAURI_SIGNING_PRIVATE_KEY"
        [[ -n "${TAURI_UPDATER_PUBLIC_KEY:-}" ]] || die "正式更新包构建必须设置 TAURI_UPDATER_PUBLIC_KEY"
    fi
    export VITE_A4N_PACKAGE_SET="$PACKAGE_SET"
    # Keep the staged programs and the Rust library from their own component build together.
    if ! $REUSE_SIDECARS; then
        "${prepare_command[@]}"
    fi
fi

if [[ -n "$OFFLINE_CAPABILITIES" ]]; then
    if $DRY_RUN; then
        OFFLINE_RESOURCES="$OFFLINE_CAPABILITIES"
    else
        offline_work="$(mktemp -d "$CARGO_TARGET_DIR/tauri-offline.XXXXXX")"
        trap 'rm -rf -- "$offline_work"' EXIT
        python_command=python3
        case "$OSTYPE" in msys*|cygwin*) python_command=python ;; esac
        "$python_command" "$PROJECT_ROOT/scripts/release_capabilities.py" --target "$TARGET_TRIPLE" embed-offline \
            --assets "$OFFLINE_CAPABILITIES" --desktop-resources "$offline_work" \
            --binaries-dir "$CARGO_TARGET_DIR/tauri-sidecars" ${OFFLINE_SELECTION[@]+"${OFFLINE_SELECTION[@]}"}
        OFFLINE_RESOURCES="$offline_work/capabilities"
    fi
fi

stdlib_dir=""
if ! $BUNDLE_DEBUG; then
    stdlib_dir="$(rustc --target "$TARGET_TRIPLE" --print target-libdir)"
fi
tauri_config="$(ruby -rjson -e '
  config = JSON.parse(File.read(ARGV.fetch(0)))
  external_dir = File.join(File.expand_path(ARGV.fetch(1)), "tauri-sidecars")
  target, stdlib_dir, dry_run = ARGV[6, 3]
  offline = ARGV.fetch(9)
  external = ARGV.fetch(10).split("\n")
  binaries = ARGV.drop(11)
  abort "release externalBin entries are duplicated" unless binaries.uniq.length == binaries.length
  bundle = config.fetch("bundle")
  bundle.fetch("resources")[File.expand_path(offline)] = "capabilities" unless offline.empty?
  unless ARGV.fetch(5) == "true"
    bundle.fetch("resources").delete_if { |_source, destination| destination == "prompts" }
  end
  release_build = ARGV.fetch(3) == "true"
  if release_build
    public_key = ENV.fetch("TAURI_UPDATER_PUBLIC_KEY")
    abort "TAURI_UPDATER_PUBLIC_KEY 不能为空" if public_key.strip.empty?
    bundle["createUpdaterArtifacts"] = true
    config["plugins"] ||= {}
    config["plugins"]["updater"] ||= {}
    config["plugins"]["updater"]["pubkey"] = public_key
  end
  extension = target.include?("-windows-") ? ".exe" : ""
  bundle["externalBin"] = binaries.map do |binary|
    source = File.join(external_dir, "#{binary}-#{target}#{extension}")
    abort "missing prepared external binary: #{source}" unless dry_run == "true" || File.file?(source)
    File.join(external_dir, binary)
  end
  onnx, database, std_patterns = case target
  when /-apple-darwin$/ then ["libonnxruntime.dylib", "liba4n_db.dylib", ["libstd-*.dylib"]]
  when /-windows-/ then ["onnxruntime.dll", "a4n_db.dll", ["std-*.dll", "libstd-*.dll"]]
  when /-linux-/ then ["libonnxruntime.so.1", "liba4n_db.so", ["libstd-*.so"]]
  else abort "unsupported Tauri target: #{target}"
  end
  runtime_files = external.dup
  if ARGV.fetch(4) == "true"
    runtime_files << onnx
  end
  unless ARGV.fetch(2) == "true"
    stdlib_dir = File.expand_path(stdlib_dir)
    standard_libraries = std_patterns.flat_map { |pattern| Dir.glob(File.join(stdlib_dir, pattern)) }.map { |path| File.basename(path) }
    abort "Rust shared standard library is missing: #{stdlib_dir}" if standard_libraries.empty? && dry_run != "true"
    runtime_files.concat([database, *standard_libraries])
    windows = JSON.parse(File.read(File.join(File.dirname(ARGV.fetch(0)), "tauri.conf.json"))).fetch("app").fetch("windows")
    config["app"] = { "windows" => windows.map { |window| window.merge("devtools" => false) } }
  end
  runtime_files.each do |name|
    source = File.join(external_dir, name)
    abort "missing bundled runtime: #{source}" unless dry_run == "true" || File.file?(source)
    bundle.fetch("resources")[source] = name
  end
  external.each do |name|
    license = "licenses/#{name.delete_suffix(".exe")}.txt"
    source = File.join(external_dir, license)
    abort "missing bundled license: #{source}" unless dry_run == "true" || File.file?(source)
    bundle.fetch("resources")[source] = license
  end
  print JSON.generate(config)
' "$TAURI_SIDECAR_CONFIG" "$CARGO_TARGET_DIR" "$BUNDLE_DEBUG" "$RELEASE_BUILD" "$REQUIRES_ONNX" "$REQUIRES_PROMPTS" "$TARGET_TRIPLE" "$stdlib_dir" "$DRY_RUN" "$OFFLINE_RESOURCES" "$(release_external_binary_names "$PACKAGE_SET" "$TARGET_TRIPLE")" "${BUNDLE_BINARIES[@]}")"
if $BUNDLE_ONLY; then
    tauri_command=(cargo tauri bundle --config "$tauri_config" ${TAURI_ARGS[@]+"${TAURI_ARGS[@]}"} ${CARGO_BUILD_ARGS[@]+"${CARGO_BUILD_ARGS[@]}"})
else
    tauri_command=(cargo tauri build --config "$tauri_config" ${TAURI_ARGS[@]+"${TAURI_ARGS[@]}"})
    if [[ ${#CARGO_BUILD_ARGS[@]} -gt 0 ]]; then
        tauri_command+=(-- "${CARGO_BUILD_ARGS[@]}")
    fi
fi

if $DRY_RUN; then
    log_section "Tauri sidecar bundle dry-run"
    if $REUSE_SIDECARS; then
        log_info "reuse prepared sidecars: $CARGO_TARGET_DIR/tauri-sidecars"
    else
        log_info "prepare sidecars:"
        print_command "${prepare_command[@]}"
    fi
    log_info "build tauri:"
    log_info "config: tauri.sidecars.conf.json + process-catalog/service-catalog.json + release-tools.json"
    print_command "${tauri_command[@]}"
    exit 0
fi

if ! $REQUIRES_ONNX; then
    log_info "selected package set has no embedding provider; ONNX Runtime is omitted"
fi

log_section "构建 Tauri 原生包"
(
    cd "$PROJECT_ROOT"
    if $BUNDLE_ONLY && ! $BUNDLE_DEBUG && [[ "$TARGET_TRIPLE" == *-linux-* ]]; then
        host_program="$bundle_output_dir/release/a4n-tauri"
        bundle_type_check="$SCRIPT_DIR/../lib/linux_tauri_bundle_type.py"
        # Tauri consumes the UNK marker in the input program when bundling.
        marker_offset="$(python3 "$bundle_type_check" "$host_program")"
        trap 'python3 "$bundle_type_check" "$host_program" --offset "$marker_offset" >/dev/null' EXIT
    fi
    "${tauri_command[@]}"
)
