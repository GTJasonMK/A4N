#!/usr/bin/env bash
#=============================================================================
# Prepare Tauri externalBin binaries.
#
# Usage:
#   ./scripts/dev/prepare-tauri-external-bin.sh
#   ./scripts/dev/prepare-tauri-external-bin.sh --target x86_64-unknown-linux-gnu
#   ./scripts/dev/prepare-tauri-external-bin.sh --debug
#   ./scripts/dev/prepare-tauri-external-bin.sh --no-build
#   ./scripts/dev/prepare-tauri-external-bin.sh --package-set core
#   ./scripts/dev/prepare-tauri-external-bin.sh --with-local-server
#   ./scripts/dev/prepare-tauri-external-bin.sh --dry-run
#
# Tauri appends "-<target-triple>{.exe}" to every bundle.externalBin entry.
# This script builds each bundled binary and copies it to target/tauri-sidecars with
# the exact suffixed filename Tauri expects.
#=============================================================================

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=scripts/lib/common.sh
source "$SCRIPT_DIR/../lib/common.sh"

BUILD_MODE="release"
TARGET_TRIPLE=""
SKIP_BUILD=false
DRY_RUN=false
PACKAGE_SET=""
TOOL_LAYOUT=(--native-desktop)
REQUIRES_ONNX=false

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
            shift 2
            ;;
        --debug)
            BUILD_MODE="debug"
            shift
            ;;
        --release)
            BUILD_MODE="release"
            shift
            ;;
        --no-build)
            SKIP_BUILD=true
            shift
            ;;
        --package-set)
            if [[ $# -lt 2 || -z "${2:-}" ]]; then
                die "--package-set 需要提供能力包集合"
            fi
            PACKAGE_SET="$2"
            shift 2
            ;;
        --native-desktop)
            TOOL_LAYOUT=(--native-desktop)
            shift
            ;;
        --with-local-server)
            TOOL_LAYOUT=()
            shift
            ;;
        --dry-run)
            DRY_RUN=true
            shift
            ;;
        --help|-h)
            print_script_usage "$0" 14
            exit 0
            ;;
        *)
            die "未知参数: $1；使用 --help 查看用法"
            ;;
    esac
done

if [[ -z "$PACKAGE_SET" ]]; then
    PACKAGE_SET="core"
fi

tool_rows="$(release_tool_rows "$PACKAGE_SET" ${TOOL_LAYOUT[@]+"${TOOL_LAYOUT[@]}"})"
TOOL_SPECS=()
while IFS=$'\t' read -r package binary; do
    TOOL_SPECS+=("$package:$binary")
done <<<"$tool_rows"
if package_set_requires_onnx "$PACKAGE_SET"; then
    REQUIRES_ONNX=true
fi

host_target_triple() {
    rustc -vV | sed -n 's/^host: //p'
}

cargo_profile_dir() {
    local root="$1"
    if [[ -n "$TARGET_TRIPLE" ]]; then
        printf '%s/%s/%s\n' "$root" "$TARGET_TRIPLE" "$BUILD_MODE"
    else
        printf '%s/%s\n' "$root" "$BUILD_MODE"
    fi
}

binary_extension() {
    if [[ "$TARGET_TRIPLE" == *windows* ]]; then
        printf '%s\n' ".exe"
    fi
}

if [[ -z "$TARGET_TRIPLE" ]]; then
    TARGET_TRIPLE="$(host_target_triple)"
fi
[[ -n "$TARGET_TRIPLE" ]] || die "无法确定 Rust target triple"
SHARED_MIGRATOR=false
if [[ "$BUILD_MODE" == release && "$TARGET_TRIPLE" == *-linux-gnu ]]; then
    SHARED_MIGRATOR=true
fi

TARGET_ROOT="$CARGO_TARGET_DIR"
PROFILE_DIR="$(cargo_profile_dir "$TARGET_ROOT")"
EXTERNAL_BIN_DIR="$TARGET_ROOT/tauri-sidecars"
BINARY_EXT="$(binary_extension)"

case "$TARGET_TRIPLE" in
    *-apple-darwin)
        RUNTIME_NAME="libonnxruntime.dylib"
        ;;
    *-windows-*)
        RUNTIME_NAME="onnxruntime.dll"
        ;;
    *-linux-*)
        RUNTIME_NAME="libonnxruntime.so.1"
        ;;
    *)
        die "不支持的 Tauri bundle target: $TARGET_TRIPLE"
        ;;
esac

if ! $DRY_RUN; then
    mkdir -p "$EXTERNAL_BIN_DIR"
fi

if $DRY_RUN; then
    log_section "准备 Tauri externalBin dry-run"
else
    log_section "准备 Tauri externalBin"
fi
log_info "target: $TARGET_TRIPLE"
log_info "profile: $BUILD_MODE"
log_info "output: $EXTERNAL_BIN_DIR"

if ! $DRY_RUN && $REQUIRES_ONNX; then
    require_onnxruntime
fi

build_external_binaries() {
    local spec package groups group
    local -a cargo_base=(cargo build --locked)
    [[ "$BUILD_MODE" == "release" ]] && cargo_base+=(--release)
    [[ -n "$TARGET_TRIPLE" ]] && cargo_base+=(--target "$TARGET_TRIPLE")
    local -a packages=() all_args=() host_args=() worker_args=() core_service_args=() service_args=() import_args=()
    for spec in "${TOOL_SPECS[@]}"; do
        package="${spec%%:*}"
        packages+=("$package")
        all_args+=(-p "$package")
    done

    if $SKIP_BUILD; then
        $DRY_RUN && log_info "build externalBin: skipped (--no-build)"
        return 0
    fi

    if [[ "$BUILD_MODE" == "release" ]]; then
        groups="$(release_build_group_rows "$SHARED_MIGRATOR" "${packages[@]}")"
        while IFS=$'\t' read -r group package; do
            case "$group" in
                host) host_args+=(-p "$package") ;;
                worker) worker_args+=(-p "$package") ;;
                core-service) core_service_args+=(-p "$package") ;;
                service) service_args+=(-p "$package") ;;
                import) import_args+=(-p "$package") ;;
            esac
        done <<<"$groups"
        if $SHARED_MIGRATOR; then
            worker_args+=(--features a4n-migration/desktop-shared-runtime)
        fi
    fi
    local -a dynamic_build=("${cargo_base[@]}" --config 'profile.release.lto="off"')
    if $DRY_RUN; then
        log_info "build externalBin:"
        if [[ "$BUILD_MODE" == "release" ]]; then
            if (( ${#host_args[@]} )); then
                print_command "${cargo_base[@]}" "${host_args[@]}"
            fi
            log_info "Host retains fat LTO; Core Services, optional Services and database Workers build separately"
            if (( ${#import_args[@]} )); then
                print_command "${dynamic_build[@]}" "${import_args[@]}"
            fi
            if (( ${#core_service_args[@]} )); then
                print_command "${dynamic_build[@]}" "${core_service_args[@]}"
            fi
            if (( ${#service_args[@]} )); then
                print_command "${dynamic_build[@]}" "${service_args[@]}"
            fi
            print_command "${dynamic_build[@]}" "${worker_args[@]}"
        else
            print_command "${cargo_base[@]}" "${all_args[@]}"
        fi
    else
        (
            cd "$PROJECT_ROOT"
            if [[ "$BUILD_MODE" != "release" ]]; then
                "${cargo_base[@]}" "${all_args[@]}"
            else
                if (( ${#host_args[@]} )); then
                    "${cargo_base[@]}" "${host_args[@]}"
                fi
                export CARGO_ENCODED_RUSTFLAGS="$(runtime_component_encoded_rustflags "$TARGET_TRIPLE" tauri)"
                if (( ${#import_args[@]} )); then
                    "${dynamic_build[@]}" "${import_args[@]}"
                fi
                if (( ${#core_service_args[@]} )); then
                    "${dynamic_build[@]}" "${core_service_args[@]}"
                fi
                if (( ${#service_args[@]} )); then
                    "${dynamic_build[@]}" "${service_args[@]}"
                fi
                "${dynamic_build[@]}" "${worker_args[@]}"
            fi
        )
    fi
}

prepare_external_binary() {
    local package="$1"
    local binary_name="$2"
    local source_binary target_binary

    source_binary="$PROFILE_DIR/${binary_name}${BINARY_EXT}"
    target_binary="$EXTERNAL_BIN_DIR/${binary_name}-${TARGET_TRIPLE}${BINARY_EXT}"
    if $DRY_RUN; then
        log_info "copy $package:"
        print_command cp "$source_binary" "$target_binary"
        log_ok "$(basename "$target_binary")"
    else
        [[ -f "$source_binary" ]] || die "缺少 externalBin 二进制: $source_binary"
        if $SHARED_MIGRATOR && [[ "$package" == a4n-migration ]]; then
            require_command readelf
            readelf -d "$source_binary" | rg -q 'NEEDED.*\[liba4n_db\.so\]' \
                || die "Linux 桌面迁移器未链接同批 Core 数据库库，请重建发布组件"
        fi
        cp "$source_binary" "$target_binary"
        if [[ "$TARGET_TRIPLE" != *-windows-* ]]; then
            chmod +x "$target_binary"
        fi
        log_ok "$(basename "$target_binary")"
    fi
}

build_external_binaries
for spec in "${TOOL_SPECS[@]}"; do
    prepare_external_binary "${spec%%:*}" "${spec#*:}"
done

external_binary_names="$(release_external_binary_names "$PACKAGE_SET" "$TARGET_TRIPLE")"
while IFS= read -r name; do
    [[ -n "$name" ]] || continue
    command=("$SCRIPT_DIR/setup-${name%.exe}.sh" --target "$TARGET_TRIPLE" --output "$EXTERNAL_BIN_DIR/$name")
    if [[ "$BUILD_MODE" == release ]]; then
        command+=(--release)
    fi
    if $DRY_RUN; then
        print_command "${command[@]}"
    else
        "${command[@]}"
        mkdir -p "$EXTERNAL_BIN_DIR/licenses"
        cp "$PROJECT_ROOT/tools/${name%.exe}/LICENSE" "$EXTERNAL_BIN_DIR/licenses/${name%.exe}.txt"
    fi
done <<<"$external_binary_names"

if $REQUIRES_ONNX; then
    runtime_source="$(onnxruntime_root)/lib/$RUNTIME_NAME"
    runtime_target="$EXTERNAL_BIN_DIR/$RUNTIME_NAME"
    if $DRY_RUN; then
        log_info "copy ONNX Runtime:"
        print_command cp "$runtime_source" "$runtime_target"
    else
        [[ -f "$runtime_source" ]] || die "缺少 ONNX Runtime 动态库: $runtime_source"
        rm -f \
            "$EXTERNAL_BIN_DIR/libonnxruntime.dylib" \
            "$EXTERNAL_BIN_DIR/libonnxruntime.so.1" \
            "$EXTERNAL_BIN_DIR/onnxruntime.dll"
        cp "$runtime_source" "$runtime_target"
        log_ok "$RUNTIME_NAME"
    fi
else
    if ! $DRY_RUN; then
        rm -f "$EXTERNAL_BIN_DIR/libonnxruntime.dylib" "$EXTERNAL_BIN_DIR/libonnxruntime.so.1" "$EXTERNAL_BIN_DIR/onnxruntime.dll"
    fi
    log_info "skip ONNX Runtime: selected packages have no local embedding service"
fi

copy_shared_rust_runtime() {
    $DRY_RUN && { log_info "copy shared Rust runtime: $EXTERNAL_BIN_DIR"; return 0; }
    [[ "$BUILD_MODE" == "release" ]] || return 0
    local source pattern rust_std_dir db_library_name copied_std=false
    rust_std_dir="$(rustc --target "$TARGET_TRIPLE" --print target-libdir)"
    local -a patterns=()
    case "$TARGET_TRIPLE" in
        *-apple-darwin) db_library_name="liba4n_db.dylib"; patterns=("libstd-"*.dylib) ;;
        *-windows-*) db_library_name="a4n_db.dll"; patterns=("std-"*.dll "libstd-"*.dll) ;;
        *) db_library_name="liba4n_db.so"; patterns=("libstd-"*.so) ;;
    esac
    source="$PROFILE_DIR/deps/$db_library_name"
    [[ -f "$source" ]] || die "缺少共享数据库动态库: $source"
    copy_release_runtime_library "$source" "$EXTERNAL_BIN_DIR/$db_library_name" "$TARGET_TRIPLE"
    for pattern in "${patterns[@]}"; do
        for source in "$PROFILE_DIR"/$pattern; do
            [[ -f "$source" ]] || continue
            copy_release_runtime_library "$source" "$EXTERNAL_BIN_DIR/$(basename "$source")" "$TARGET_TRIPLE"
            copied_std=true
        done
    done
    for pattern in "${patterns[@]}"; do
        for source in "$rust_std_dir"/$pattern; do
            [[ -f "$source" ]] || continue
            copy_release_runtime_library "$source" "$EXTERNAL_BIN_DIR/$(basename "$source")" "$TARGET_TRIPLE"
            copied_std=true
        done
    done
    $copied_std || die "缺少 Rust 共享标准库: $rust_std_dir"
}

copy_shared_rust_runtime
