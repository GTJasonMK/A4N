#!/usr/bin/env bash
# Check the Native Core layout in a release DMG.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "$SCRIPT_DIR/../lib/common.sh"

[[ $# -eq 1 && -f "$1" ]] || die "usage: $0 <macOS DMG installer>"
installer="$1"
tmp_root="$(make_target_temp_dir macos-tauri-installer)"
mount_point="$tmp_root/mounted"
mkdir "$mount_point"
attached=false
trap 'if $attached; then hdiutil detach "$mount_point" -quiet; fi; rmdir "$mount_point" "$tmp_root"' EXIT
hdiutil verify "$installer"
hdiutil attach "$installer" -nobrowse -readonly -mountpoint "$mount_point"
attached=true

app="$mount_point/A4N.app"
programs="$app/Contents/MacOS"
resources="$app/Contents/Resources"
expected="$(release_tool_binaries core --native-desktop)"$'\n'a4n-tauri
while IFS= read -r program; do
    [[ -f "$programs/$program" && -x "$programs/$program" ]] || die "DMG is missing executable $program"
done <<<"$expected"
for program in "$programs"/*; do
    grep -Fxq -- "${program##*/}" <<<"$expected" || die "DMG contains an unselected executable: $program"
done
[[ -f "$resources/liba4n_db.dylib" ]] || die "DMG is missing liba4n_db.dylib"
compgen -G "$resources/libstd-*.dylib" >/dev/null || die "DMG is missing the Rust shared standard library"
[[ ! -e "$resources/libonnxruntime.dylib" && ! -e "$resources/prompts" ]] || die "DMG contains unselected runtime resources"
external="$(release_external_binary_names full macos-aarch64)"
while IFS= read -r name; do
    [[ -z "$name" || ( ! -e "$resources/$name" && ! -e "$resources/licenses/$name.txt" ) ]] \
        || die "DMG contains an unselected external executable or license: $name"
done <<<"$external"

if [[ -n "${A4N_INSTALLER_OFFLINE_ASSETS:-}" ]]; then
    python3 "$PROJECT_ROOT/scripts/release_capabilities.py" --target aarch64-apple-darwin \
        verify-full-offline-files --directory "$resources/capabilities" \
        --assets "$A4N_INSTALLER_OFFLINE_ASSETS" --runtime-dir "$resources"
elif [[ -e "$resources/capabilities" ]]; then
    die "DMG contains unexpected offline capability archives"
fi

if [[ -n "${A4N_INSTALLER_SIZE_REPORT:-}" ]]; then
    python3 "$SCRIPT_DIR/package_size.py" --installed "$app" --archive "$installer" > "$A4N_INSTALLER_SIZE_REPORT"
fi
printf 'macOS DMG installer layout verified: %s\n' "$(basename "$installer")"
