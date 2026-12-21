#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=scripts/lib/common.sh
source "$SCRIPT_DIR/../lib/common.sh"
cd "$PROJECT_ROOT"

for package in a4n-error a4n-worker-contract a4n-worker-runtime a4n-worker-client; do
    case "$package" in
        a4n-error|a4n-worker-contract) allowed="$package" ;;
        a4n-worker-runtime) allowed='a4n-error|a4n-worker-contract|a4n-worker-runtime' ;;
        a4n-worker-client) allowed='a4n-error|a4n-worker-contract|a4n-worker-client' ;;
    esac
    graph="$(cargo tree --locked -p "$package" --edges normal,build --prefix none)"
    forbidden="$(printf '%s\n' "$graph" |
        awk '$1 ~ /^a4n-/ {print $1}' | sort -u | rg -v "^($allowed)$" || true)"
    if [[ -n "$forbidden" ]]; then
        printf '%s transport graph contains business dependencies:\n%s\n' "$package" "$forbidden" >&2
        exit 1
    fi
done

for package in a4n-db a4n-api-contract a4n-service-protocol; do
    graph="$(cargo tree --locked -p "$package" --edges normal,build --prefix none)"
    if rg -q '^a4n-process-catalog v' <<<"$graph"; then
        printf '%s production graph depends on the process release catalog\n' "$package" >&2
        exit 1
    fi
    if [[ "$package" == a4n-db ]] && rg -q '^a4n-video-host-contract v' <<<"$graph"; then
        printf 'Shared database graph includes video workflow contracts\n' >&2
        exit 1
    fi
done

core_worker_rows="$(ruby scripts/release_manifest.rb worker-rows --package-set core)"
full_worker_rows="$(ruby scripts/release_manifest.rb worker-rows --package-set full)"
optional_workers="$(comm -13 \
    <(printf '%s\n' "$core_worker_rows" | cut -f2 | sort -u) \
    <(printf '%s\n' "$full_worker_rows" | cut -f2 | sort -u) | paste -sd '|' -)"
optional_implementation='a4n-(image-providers|video-providers|llm-(gateway|http)|embedding-(fastembed|providers)|rag-index|media-processing-core|export-core|import-core|import-review-core|galgame-core|manga-core|prompt-(engine|git|service)|agent-runtime|agent-application|migration)|tera|fastembed|hf-hub|lancedb|tantivy|arrow-array|arrow-schema|git2|libgit2-sys'
if [[ -n "$optional_workers" ]]; then
    optional_implementation+="|${optional_workers}"
fi

for package in a4n-server a4n-control a4n-tauri a4n-runtime a4n-orchestrator; do
    graph="$(cargo tree --locked -p "$package" --edges normal,build --prefix none --format '{p} [{f}]')"
    forbidden="$(printf '%s\n' "$graph" | rg "^($optional_implementation) v" || true)"
    if [[ -n "$forbidden" ]]; then
        printf '%s default graph contains process-owned implementation:\n%s\n' "$package" "$forbidden" >&2
        exit 1
    fi
    if rg -q '^a4n-db v.*\b(agent-storage|canvas-storage|galgame-storage|manga-storage|video-storage)\b' <<<"$graph"; then
        printf '%s default graph includes optional Worker storage\n' "$package" >&2
        exit 1
    fi
    if rg -q '^zip v2\..*\[[^]]*\b(aes-crypto|bzip2|deflate64|lzma|xz)\b' <<<"$graph"; then
        printf '%s default graph contains external ZIP decoders\n' "$package" >&2
        exit 1
    fi
    if [[ "$package" == a4n-tauri ]]; then
        reqwest_versions="$(awk '$1 == "reqwest" { print $2 }' <<<"$graph" | sort -u | wc -l)"
        if (( reqwest_versions > 1 )) || rg -q '^reqwest v.*\b(native-tls.*rustls|rustls.*native-tls)\b' <<<"$graph"; then
            printf 'Desktop updater and Host must share one reqwest version and TLS backend\n' >&2
            exit 1
        fi
    fi
done

worker_args=(-p a4n-migration)
while IFS= read -r package; do
    worker_args+=(-p "$package")
done <<<"$(cut -f2 <<<"$core_worker_rows")"
worker_graph="$(cargo tree --locked "${worker_args[@]}" \
    --features a4n-migration/desktop-shared-runtime --edges normal,build \
    --prefix none --format '{p} [{f}]')"
if rg -q '^a4n-db v.*\b(agent-storage|canvas-storage|galgame-storage|manga-storage|project-family-transfer|video-storage)\b' <<<"$worker_graph"; then
    printf 'Shared Release database graph includes storage outside the Core worker closure\n' >&2
    exit 1
fi
if rg -q '^reqwest v' <<<"$worker_graph"; then
    printf 'Database Workers pull provider HTTP features into the shared database build\n' >&2
    exit 1
fi
external_zip_features='^zip v.*\[[^]]*\b(aes-crypto|bzip2|deflate64|lzma|xz|zstd)\b'
if rg -q "$external_zip_features" <<<"$worker_graph"; then
    printf 'Database Workers include external ZIP decoder features\n' >&2
    exit 1
fi

service_args=()
while IFS= read -r package; do
    [[ "$package" == a4n-import-service ]] && continue
    service_args+=(-p "$package")
done < <(sidecar_catalog_binaries)
service_graph="$(cargo tree --locked "${service_args[@]}" --edges normal,build --prefix none --format '{p} [{f}]')"
import_graph="$(cargo tree --locked -p a4n-import-service --edges normal,build --prefix none --format '{p} [{f}]')"
if rg -q '^a4n-db v' <<<"$service_graph"$'\n'"$import_graph"; then
    printf 'Separately built Services link the shared database\n' >&2
    exit 1
fi
if rg -q "$external_zip_features" <<<"$service_graph"; then
    printf 'Service build includes Import-specific ZIP decoder features\n' >&2
    exit 1
fi
if rg -q '^zip v.*\[[^]]*\baes-crypto\b' <<<"$import_graph"; then
    printf 'Import Service includes unused encrypted ZIP support\n' >&2
    exit 1
fi

printf 'Core Host graph excludes optional execution and migration implementation\n'
