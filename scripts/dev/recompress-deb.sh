#!/usr/bin/env bash
set -euo pipefail

full_offline=false
if [[ "${1:-}" == --full-offline ]]; then
    full_offline=true
    shift
fi
if [[ $# -ne 2 || ! -f "$1" ]]; then
    printf 'Usage: %s [--full-offline] <Tauri .deb> <output .deb>\n' "$0" >&2
    exit 2
fi

source_package="$(realpath -- "$1")"
output_package="$(realpath -m -- "$2")"
members="$(ar t "$source_package")"
if [[ "$members" != $'debian-binary\ncontrol.tar.gz\ndata.tar.gz' ]]; then
    printf 'Expected a Tauri Debian archive with gzip-compressed members: %s\n' "$source_package" >&2
    exit 1
fi

data_compression=(--lzma2=preset=9)
if $full_offline; then
    data_compression=(--lzma2=preset=9,dict=128MiB)
fi
architecture="$(ar p "$source_package" control.tar.gz |
    tar -xOzf - --wildcards '*control' |
    awk '$1 == "Architecture:" { print $2 }')"
case "$architecture" in
    amd64|i386)
        # Normalize x86 branch offsets before compressing the bundled executables.
        data_compression=(--x86 "${data_compression[@]}")
        ;;
esac

work="$(mktemp -d "$(dirname -- "$output_package")/.a4n-deb.XXXXXX")"
trap 'rm -rf -- "$work"' EXIT
(
    cd "$work"
    ar p "$source_package" debian-binary > debian-binary
    for member in control data; do
        compression=(-9)
        if [[ "$member" == data ]]; then
            compression=("${data_compression[@]}")
        fi
        ar p "$source_package" "$member.tar.gz" |
            gzip -dc |
            xz --threads=1 "${compression[@]}" > "$member.tar.xz"
    done
    ar crD output.deb debian-binary control.tar.xz data.tar.xz
)
mv -fT -- "$work/output.deb" "$output_package"
