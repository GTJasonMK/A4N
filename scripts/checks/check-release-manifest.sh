#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=scripts/lib/common.sh
source "$SCRIPT_DIR/../lib/common.sh"
cd "$PROJECT_ROOT"

sidecar_binaries="$(sidecar_catalog_binaries)"
first_sidecar_binary="${sidecar_binaries%%$'\n'*}"
[[ -n "$first_sidecar_binary" && "$first_sidecar_binary" != "a4n-component-host" ]] || {
    echo "service catalog must use independent service binaries" >&2
    exit 1
}
tool_binaries="$(release_tool_binaries)"
first_tool_binary="${tool_binaries%%$'\n'*}"
export_sidecar_binary=""
first_unselected_binary=""
while IFS=$'\t' read -r service binary _; do
    if [[ "$service" == "export" ]]; then
        export_sidecar_binary="$binary"
    elif [[ -z "$first_unselected_binary" ]]; then
        first_unselected_binary="$binary"
    fi
done < <(sidecar_catalog_rows)
[[ -n "$export_sidecar_binary" && -n "$first_unselected_binary" ]] || {
    echo "release manifest check requires export and another catalog service" >&2
    exit 1
}

tmp_dir="$(make_target_temp_dir release-manifest-check)"
cleanup() { rm -rf "$tmp_dir"; }
trap cleanup EXIT

mkdir -p "$tmp_dir/bin/services"
printf 'host-binary\n' > "$tmp_dir/bin/a4n-tauri"
while IFS= read -r tool; do
    printf '%s\n' "$tool" > "$tmp_dir/bin/$tool"
done <<<"$tool_binaries"
printf 'shared-database-runtime\n' > "$tmp_dir/bin/services/liba4n_db.so"
printf 'rust-std-runtime\n' > "$tmp_dir/bin/services/libstd-d1237ef7159db0a2.so"
printf 'onnx-runtime\n' > "$tmp_dir/bin/services/libonnxruntime.so.1"

ruby scripts/release_manifest.rb generate \
    --package-root "$tmp_dir" \
    --target linux-x86_64 \
    --package a4n-tauri \
    --runtime-files libstd-d1237ef7159db0a2.so,liba4n_db.so \
    --output "$tmp_dir/release-manifest.json"
ruby scripts/release_manifest.rb verify \
    --package-root "$tmp_dir" \
    --manifest "$tmp_dir/release-manifest.json"
for invalid_services in missing unknown duplicate; do
    ruby -rjson -e '
      manifest = JSON.parse(File.read(ARGV.fetch(0)))
      case ARGV.fetch(2)
      when "missing" then manifest.delete("services")
      when "empty" then manifest["services"] = []
      when "unknown" then manifest["services"] = ["unknown-service"]
      when "duplicate" then manifest["services"] = ["export", "export"]
      end
      File.write(ARGV.fetch(1), JSON.generate(manifest))
    ' "$tmp_dir/release-manifest.json" "$tmp_dir/invalid-services.json" "$invalid_services"
    if ruby scripts/release_manifest.rb verify \
        --package-root "$tmp_dir" \
        --manifest "$tmp_dir/invalid-services.json" >"$tmp_dir/invalid-services.log" 2>&1; then
        echo "invalid service selection unexpectedly passed: $invalid_services" >&2
        exit 1
    fi
    rg -q 'manifest services|--services' "$tmp_dir/invalid-services.log"
done
core_manifest="$tmp_dir/release-manifest-core.json"
ruby scripts/release_manifest.rb generate \
    --package-root "$tmp_dir" \
    --target linux-x86_64 \
    --package a4n-tauri \
    --package-set core \
    --output "$core_manifest"
ruby scripts/release_manifest.rb verify \
    --package-root "$tmp_dir" \
    --manifest "$core_manifest"
ruby -rjson -e '
  data = JSON.parse(File.read(ARGV.fetch(0)))
  abort "core package closure is not explicit" unless data.fetch("capability_packages").sort == ["export", "novel-management", "platform", "export-render"].sort
  abort "core frontend closure is not explicit" unless data.fetch("frontend").sort == ["export", "novel"].sort
  abort "core package does not select only the export service" unless data.fetch("services") == ["export"]
  abort "core package does not select the platform and novel worker closure" unless data.fetch("workers").length == 24
  abort "core package did not reduce tool set" unless data.fetch("tools").length == 30
  abort "core package unexpectedly ships ONNX Runtime" if data.fetch("runtime_files").any? { |entry| entry.fetch("name").include?("onnxruntime") }
' "$core_manifest"
for package_set in vector-rag vector-rag,embedding-api vector-rag,embedding-local; do
    selected_manifest="$tmp_dir/release-manifest-$package_set.json"
    ruby scripts/release_manifest.rb generate \
        --package-root "$tmp_dir" --target linux-x86_64 --package a4n-tauri \
        --package-set "$package_set" --output "$selected_manifest"
    ruby scripts/release_manifest.rb verify --package-root "$tmp_dir" --manifest "$selected_manifest"
    ruby -rjson -e '
      manifest = JSON.parse(File.read(ARGV.fetch(0)))
      abort "wrong ONNX closure" unless manifest.fetch("runtime_files").any? { |entry| entry.fetch("name") == "libonnxruntime.so.1" } == ARGV.fetch(1).end_with?("embedding-local")
    ' "$selected_manifest" "$package_set"
done
printf 'fixture Qdrant\n' > "$tmp_dir/bin/services/qdrant"
external_manifest="$tmp_dir/release-manifest-external-qdrant.json"
managed_manifest="$tmp_dir/release-manifest-local-qdrant.json"
ruby scripts/release_manifest.rb generate \
    --package-root "$tmp_dir" --target linux-x86_64 --package a4n-tauri \
    --package-set vector-rag --output "$external_manifest"
ruby scripts/release_manifest.rb generate \
    --package-root "$tmp_dir" --target linux-x86_64 --package a4n-tauri \
    --package-set vector-rag,qdrant-local --output "$managed_manifest"
ruby scripts/release_manifest.rb verify --package-root "$tmp_dir" --manifest "$managed_manifest"
ruby -rjson -e '
  external, local = ARGV.map { |path| JSON.parse(File.read(path)) }
  abort "external storage profile ships Qdrant" if external.fetch("runtime_files").any? { |file| file.fetch("name") == "qdrant" }
  abort "local storage profile omits Qdrant" unless local.fetch("runtime_files").count { |file| file.fetch("name") == "qdrant" } == 1
  abort "program was registered as a shared library" if local.fetch("shared_libraries").include?("qdrant")
  local.fetch("capability_packages").delete("qdrant-local")
  File.write(ARGV.last, JSON.generate(local))
' "$external_manifest" "$managed_manifest"
if ruby scripts/release_manifest.rb verify --package-root "$tmp_dir" --manifest "$managed_manifest" >"$tmp_dir/unowned-qdrant.log" 2>&1; then
    die "unowned Qdrant passed manifest verification"
fi
rg -q 'external binaries' "$tmp_dir/unowned-qdrant.log"
rm "$tmp_dir/bin/services/qdrant"
local_manifest="$tmp_dir/release-manifest-vector-rag,embedding-local.json"
for invalid_runtime in core-extra local-missing; do
    ruby -rjson -e '
      core, local = ARGV.take(2).map { |path| JSON.parse(File.read(path)) }
      runtime = local.fetch("runtime_files").find { |entry| entry.fetch("name") == "libonnxruntime.so.1" }
      abort "local embedding manifest omits ONNX Runtime" unless runtime
      if ARGV.fetch(3) == "core-extra"
        core.fetch("runtime_files") << runtime
        manifest = core
      else
        local.fetch("runtime_files").delete(runtime)
        manifest = local
      end
      File.write(ARGV.fetch(2), JSON.generate(manifest))
    ' "$core_manifest" "$local_manifest" "$tmp_dir/invalid-runtime.json" "$invalid_runtime"
    if ruby scripts/release_manifest.rb verify --package-root "$tmp_dir" \
        --manifest "$tmp_dir/invalid-runtime.json" >"$tmp_dir/invalid-runtime.log" 2>&1; then
        die "invalid runtime closure unexpectedly passed: $invalid_runtime"
    fi
    rg -q 'ONNX Runtime' "$tmp_dir/invalid-runtime.log"
done
mv "$tmp_dir/bin/services/libonnxruntime.so.1" "$tmp_dir/runtime.backup"
if ruby scripts/release_manifest.rb generate \
    --package-root "$tmp_dir" --target linux-x86_64 --package a4n-tauri \
    --package-set embedding-local --output "$local_manifest" >"$tmp_dir/missing-runtime.log" 2>&1; then
    die "local embedding package without ONNX Runtime unexpectedly generated"
fi
rg -q 'missing libonnxruntime.so.1' "$tmp_dir/missing-runtime.log"
mv "$tmp_dir/runtime.backup" "$tmp_dir/bin/services/libonnxruntime.so.1"
ruby -rjson -e '
  manifest, catalog = ARGV.map { |path| JSON.parse(File.read(path)) }
  abort "release manifest does not declare the catalog workers" unless
    manifest.fetch("workers").sort == catalog.map { |worker| worker.fetch("name") }.sort
' "$tmp_dir/release-manifest.json" crates/process/a4n-process-catalog/worker-catalog.json
ruby -rjson -e '
  libraries = JSON.parse(File.read(ARGV.fetch(0))).fetch("shared_libraries")
  expected = %w[liba4n_db.so libstd-d1237ef7159db0a2.so]
  abort "release manifest does not declare the shared runtime set" unless libraries.sort == expected.sort
' "$tmp_dir/release-manifest.json"
(cd "$tmp_dir" && sha256sum -c release-manifest.sha256 >/dev/null)
rg -q '^[0-9a-fA-F]{64}  release-manifest\.json$' "$tmp_dir/release-manifest.sha256"

server_tmp="$tmp_dir/server-package"
mkdir -p "$server_tmp"
cp -a "$tmp_dir/bin" "$server_tmp/"
printf 'server-host\n' > "$server_tmp/bin/a4n-server"
ruby scripts/release_manifest.rb generate \
    --package-root "$server_tmp" \
    --target linux-x86_64 \
    --package a4n-server \
    --output "$server_tmp/release-manifest.json"
ruby scripts/release_manifest.rb verify \
    --package-root "$server_tmp" \
    --manifest "$server_tmp/release-manifest.json"
(cd "$server_tmp" && sha256sum -c release-manifest.sha256 >/dev/null)
ruby scripts/release_manifest.rb generate \
    --package-root "$server_tmp" --target linux-x86_64 --package a4n-server \
    --package-set core --output "$server_tmp/release-manifest-core.json"
ruby scripts/release_manifest.rb verify \
    --package-root "$server_tmp" --manifest "$server_tmp/release-manifest-core.json"
ruby -rjson -e '
  manifest = JSON.parse(File.read(ARGV.fetch(0)))
  abort "Core Server is duplicated as a tool" if manifest.fetch("tools").any? { |entry| entry.fetch("name") == "a4n-server" }
  abort "Core Server carries ONNX Runtime" if manifest.fetch("runtime_files").any? { |entry| entry.fetch("name").include?("onnxruntime") }
' "$server_tmp/release-manifest-core.json"

printf 'tampered\n' >> "$tmp_dir/bin/$export_sidecar_binary"
if (cd "$tmp_dir" && sha256sum -c release-manifest.sha256 >/dev/null 2>&1); then
    echo "tampered independent service unexpectedly passed checksum verification" >&2
    exit 1
fi
printf '%s\n' "$export_sidecar_binary" > "$tmp_dir/bin/$export_sidecar_binary"

ruby scripts/release_manifest.rb generate \
    --package-root "$tmp_dir" \
    --target linux-x86_64 \
    --package a4n-tauri \
    --services export \
    --output "$tmp_dir/release-manifest-export.json"
ruby -rjson -e '
  data = JSON.parse(File.read(ARGV.fetch(0)))
  abort "selected service manifest includes unselected roles" unless data.fetch("services") == ["export"]
  expected = ["export", "host"] + data.fetch("workers")
  abort "selected service manifest is missing independent process entries" unless data.fetch("binaries").map { |entry| entry.fetch("service") }.sort == expected.sort
' "$tmp_dir/release-manifest-export.json"
ruby scripts/release_manifest.rb verify \
    --package-root "$tmp_dir" \
    --manifest "$tmp_dir/release-manifest-export.json"

mv "$tmp_dir/bin/$export_sidecar_binary" "$tmp_dir/bin/$export_sidecar_binary.missing"
if ruby scripts/release_manifest.rb verify \
    --package-root "$tmp_dir" \
    --manifest "$tmp_dir/release-manifest-export.json" >/dev/null 2>&1; then
    echo "selected service missing unexpectedly passed manifest verification" >&2
    exit 1
fi
mv "$tmp_dir/bin/$export_sidecar_binary.missing" "$tmp_dir/bin/$export_sidecar_binary"

printf 'host-binary\n' > "$tmp_dir/bin/a4n-tauri.exe"
while IFS= read -r tool; do
    printf '%s\n' "$tool" > "$tmp_dir/bin/$tool.exe"
done <<<"$tool_binaries"
printf 'onnx-runtime\n' > "$tmp_dir/bin/services/onnxruntime.dll"
ruby scripts/release_manifest.rb generate \
    --package-root "$tmp_dir" \
    --target windows-x86_64 \
    --package a4n-tauri \
    --output "$tmp_dir/release-manifest-windows.json"
ruby scripts/release_manifest.rb verify \
    --package-root "$tmp_dir" \
    --manifest "$tmp_dir/release-manifest-windows.json"

tauri_package_root="$tmp_dir/macos-bundle"
tauri_app="$tauri_package_root/A4N.app"
mkdir -p "$tauri_app/Contents/MacOS" "$tauri_app/Contents/Resources"
printf 'signed-host\n' > "$tauri_app/Contents/MacOS/a4n-tauri"
while IFS= read -r tool; do
    printf '%s-signed\n' "$tool" > "$tauri_app/Contents/MacOS/$tool"
done <<<"$tool_binaries"
printf 'signed-runtime\n' > "$tauri_app/Contents/Resources/libonnxruntime.dylib"
printf 'signed-rust-std\n' > "$tauri_app/Contents/Resources/libstd-fixture.dylib"
printf 'signed-database-runtime\n' > "$tauri_app/Contents/Resources/liba4n_db.dylib"
tauri_metadata="$tmp_dir/macos-metadata"
mkdir -p "$tauri_metadata"
ruby scripts/release_manifest.rb generate \
    --package-root "$tauri_package_root" \
    --target aarch64-apple-darwin \
    --package a4n-tauri \
    --tauri-app "$tauri_app" \
    --output "$tauri_metadata/release-manifest-tauri.json"
ruby scripts/release_manifest.rb verify \
    --package-root "$tauri_package_root" \
    --manifest "$tauri_metadata/release-manifest-tauri.json"
ruby -rjson -e '
  libraries = JSON.parse(File.read(ARGV.fetch(0))).fetch("shared_libraries")
  expected = %w[liba4n_db.dylib libstd-fixture.dylib]
  abort "Tauri manifest omits shared component runtimes" unless libraries.sort == expected.sort
' "$tauri_metadata/release-manifest-tauri.json"
printf 'tampered\n' >> "$tauri_app/Contents/MacOS/$export_sidecar_binary"
if ruby scripts/release_manifest.rb verify --package-root "$tauri_package_root" --manifest "$tauri_metadata/release-manifest-tauri.json" >/dev/null 2>&1; then
    echo "tampered Tauri sidecar unexpectedly passed manifest verification" >&2
    exit 1
fi

cp "$tmp_dir/release-manifest.json" "$tmp_dir/release-manifest.valid.json"
ruby -rjson -e '
  path = ARGV.fetch(0)
  data = JSON.parse(File.read(path))
  data.fetch("binaries").fetch(1)["path"] = "bin/../escape"
  File.write(path, JSON.pretty_generate(data) + "\n")
' "$tmp_dir/release-manifest.json"
if ruby scripts/release_manifest.rb verify --package-root "$tmp_dir" --manifest "$tmp_dir/release-manifest.json" >/dev/null 2>&1; then
    echo "manifest traversal unexpectedly passed verification" >&2
    exit 1
fi
mv "$tmp_dir/release-manifest.valid.json" "$tmp_dir/release-manifest.json"

cp "$tmp_dir/release-manifest.json" "$tmp_dir/release-manifest.valid.json"
ruby -rjson -e '
  path = ARGV.fetch(0)
  data = JSON.parse(File.read(path))
  data["version"] = "different-version"
  File.write(path, JSON.pretty_generate(data) + "\n")
' "$tmp_dir/release-manifest.json"
if ruby scripts/release_manifest.rb verify --package-root "$tmp_dir" --manifest "$tmp_dir/release-manifest.json" >/dev/null 2>&1; then
    echo "manifest/host version mismatch unexpectedly passed verification" >&2
    exit 1
fi
mv "$tmp_dir/release-manifest.valid.json" "$tmp_dir/release-manifest.json"

cp "$tmp_dir/release-manifest.json" "$tmp_dir/release-manifest.valid.json"
ruby -rjson -e '
  path = ARGV.fetch(0)
  data = JSON.parse(File.read(path))
  data["protocol_version"] += 1
  data.fetch("binaries").each { |entry| entry["protocol_version"] = data["protocol_version"] }
  File.write(path, JSON.pretty_generate(data) + "\n")
' "$tmp_dir/release-manifest.json"
if ruby scripts/release_manifest.rb verify --package-root "$tmp_dir" --manifest "$tmp_dir/release-manifest.json" >/dev/null 2>&1; then
    echo "manifest protocol mismatch unexpectedly passed verification" >&2
    exit 1
fi
mv "$tmp_dir/release-manifest.valid.json" "$tmp_dir/release-manifest.json"

printf 'tampered\n' >> "$tmp_dir/bin/$first_tool_binary"
if ruby scripts/release_manifest.rb verify --package-root "$tmp_dir" --manifest "$tmp_dir/release-manifest.json" >/dev/null 2>&1; then
    echo "tampered release tool unexpectedly passed manifest verification" >&2
    exit 1
fi
printf '%s\n' "$first_tool_binary" > "$tmp_dir/bin/$first_tool_binary"

printf 'tampered\n' >> "$tmp_dir/bin/services/liba4n_db.so"
if ruby scripts/release_manifest.rb verify --package-root "$tmp_dir" --manifest "$tmp_dir/release-manifest.json" >/dev/null 2>&1; then
    echo "tampered shared runtime unexpectedly passed manifest verification" >&2
    exit 1
fi
printf 'shared-database-runtime\n' > "$tmp_dir/bin/services/liba4n_db.so"

printf 'tampered\n' >> "$tmp_dir/bin/$export_sidecar_binary"
if ruby scripts/release_manifest.rb verify --package-root "$tmp_dir" --manifest "$tmp_dir/release-manifest.json" >/dev/null 2>&1; then
    echo "tampered independent service unexpectedly passed manifest verification" >&2
    exit 1
fi

echo "release manifest generation and tamper check passed"
