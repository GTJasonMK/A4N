#!/usr/bin/env bash
# Verify a Tauri installer layout and its packaged ELF dependencies.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=scripts/lib/common.sh
source "$SCRIPT_DIR/../lib/common.sh"

package="${1:-}"
package_set="${2:-core}"
layout=(--native-desktop)
[[ "${3:-}" == --with-local-server ]] && layout=()
[[ "$#" -le 3 && -n "$package" && -f "$package" && ( -z "${3:-}" || "${3:-}" == --with-local-server ) ]] || {
    printf 'usage: %s <linux .deb or .rpm installer> [package set, default: core] [--with-local-server]\n' "$0" >&2
    exit 2
}
tool_binaries="$(release_tool_binaries "$package_set" "${layout[@]}")"
requires_onnx=false
if package_set_requires_onnx "$package_set"; then
    requires_onnx=true
fi

tmp_root="$(make_target_temp_dir linux-tauri-installer-check)"
trap 'rm -rf "$tmp_root"' EXIT
case "$package" in
    *.deb)
        require_command dpkg-deb
        architecture="$(dpkg-deb --field "$package" Architecture)"
        [[ "$architecture" == "amd64" ]] || die "unexpected Linux installer architecture: $architecture"
        dpkg-deb --extract "$package" "$tmp_root"
        ;;
    *.rpm)
        require_command bsdtar
        bsdtar -xf "$package" -C "$tmp_root"
        ;;
    *) die "unsupported Linux installer format: $package" ;;
esac

find_file() {
    local name="$1"
    find "$tmp_root" -type f -name "$name" -print -quit
}

host="$(find_file a4n-tauri)"
[[ -n "$host" && -x "$host" ]] || {
    printf 'Linux installer is missing executable a4n-tauri\n' >&2
    exit 1
}
reference=()
if [[ -n "${A4N_INSTALLER_UNBUNDLED_BINARY:-}" ]]; then
    reference=(--reference "$A4N_INSTALLER_UNBUNDLED_BINARY")
fi
python3 "$SCRIPT_DIR/../lib/linux_tauri_bundle_type.py" "$host" --expect "${package##*.}" "${reference[@]}"

while IFS= read -r package_name; do
    [[ -n "$package_name" ]] || continue
    binary="$(find_file "$package_name")"
    [[ -n "$binary" && -x "$binary" ]] || {
        printf 'Linux installer is missing executable sidecar: %s\n' "$package_name" >&2
        exit 1
    }
done < <(sidecar_catalog_binaries "$package_set")

programs=()
while IFS= read -r binary_name; do
    [[ -n "$binary_name" ]] || continue
    binary="$(find_file "$binary_name")"
    [[ -n "$binary" && -x "$binary" ]] || {
        printf 'Linux installer is missing executable release tool: %s\n' "$binary_name" >&2
        exit 1
    }
    programs+=("$binary")
done <<<"$tool_binaries"

while IFS= read -r binary_name; do
    if ! rg -Fxq -- "$binary_name" <<<"$tool_binaries" && [[ -n "$(find_file "$binary_name")" ]]; then
        printf 'Linux installer contains an unselected tool: %s\n' "$binary_name" >&2
        exit 1
    fi
done < <(release_tool_binaries)

onnx_file="$(find_file libonnxruntime.so.1)"
if $requires_onnx && [[ -z "$onnx_file" ]]; then
    printf 'Linux installer is missing libonnxruntime.so.1 required by embedding\n' >&2
    exit 1
fi
if ! $requires_onnx && [[ -n "$onnx_file" ]]; then
    printf 'Linux installer contains ONNX Runtime without embedding\n' >&2
    exit 1
fi
external="$(release_external_binary_names "$package_set" linux-x86_64)"
while IFS= read -r name; do
    [[ -n "$name" ]] || continue
    binary="$(find_file "$name")"
    license="$(find_file "$name.txt")"
    if rg -Fxq -- "$name" <<<"$external"; then
        [[ -n "$binary" && -x "$binary" && -n "$license" ]] \
            || die "Linux installer is missing external executable or license: $name"
    elif [[ -n "$binary" || -n "$license" ]]; then
        die "Linux installer contains an unselected external executable or license: $name"
    fi
done < <(release_external_binary_names full linux-x86_64)
database="$(find_file liba4n_db.so)"
[[ -n "$database" ]] || {
    printf 'Linux installer is missing liba4n_db.so\n' >&2
    exit 1
}
find "$tmp_root" -type f -name 'libstd-*.so' -print -quit | rg -q . || {
    printf 'Linux installer is missing the Rust shared standard library\n' >&2
    exit 1
}
prompt_registry="$(find_file _registry.yaml)"
if package_set_requires_prompts "$package_set"; then
    [[ -n "$prompt_registry" ]] || { printf 'Linux installer is missing prompts/_registry.yaml\n' >&2; exit 1; }
elif [[ -n "$prompt_registry" ]]; then
    printf 'Linux installer contains prompts without the prompt capability\n' >&2
    exit 1
fi

python3 "$PROJECT_ROOT/scripts/release_capabilities.py" --target x86_64-unknown-linux-gnu \
    verify-linux-desktop-runtime --runtime-dir "$(dirname "$database")" \
    --host "$host" "${programs[@]}"

if [[ -n "${A4N_INSTALLER_OFFLINE_ASSETS:-}" ]]; then
    python3 "$PROJECT_ROOT/scripts/release_capabilities.py" --target x86_64-unknown-linux-gnu \
        verify-full-offline-files --directory "$(dirname "$database")/capabilities" \
        --assets "$A4N_INSTALLER_OFFLINE_ASSETS" --runtime-dir "$(dirname "$database")"
elif [[ -e "$(dirname "$database")/capabilities" ]]; then
    die "Linux installer contains unexpected offline capability archives"
fi

if [[ -n "${A4N_INSTALLER_SIZE_REPORT:-}" ]]; then
    python3 "$PROJECT_ROOT/scripts/checks/package_size.py" --installed "$tmp_root" --archive "$package" \
        > "$A4N_INSTALLER_SIZE_REPORT"
fi
printf 'Linux installer layout and shared runtime verified: %s\n' "$(basename "$package")"
