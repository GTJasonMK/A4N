#!/usr/bin/env ruby

require "digest"
require "json"
require "optparse"
require "pathname"
require "uri"
require_relative "lib/release-tools"

CAPABILITY_CATALOG_PATH = "crates/process/a4n-capability-catalog/capability-package-catalog.json"

def fail_with(message)
  warn "release manifest: #{message}"
  exit 1
end

def options_for(argv)
  options = {}
  parser = OptionParser.new do |opts|
    opts.on("--package-root PATH", String) { |value| options[:package_root] = value }
    opts.on("--target TARGET", String) { |value| options[:target] = value }
    opts.on("--package NAME", String) { |value| options[:package] = value }
    opts.on("--package-set IDS", String) { |value| options[:package_set] = value }
    opts.on("--capability-only") { options[:capability_only] = true }
    opts.on("--owned-package ID", String) { |value| options[:owned_package] = value }
    opts.on("--require-frontend-modules") { options[:require_frontend_modules] = true }
    opts.on("--version VERSION", String) { |value| options[:version] = value }
    opts.on("--services NAMES", String) { |value| options[:services] = value }
    opts.on("--workers NAMES", String) { |value| options[:workers] = value }
    opts.on("--tools NAMES", String) { |value| options[:tools] = value }
    opts.on("--native-desktop") { options[:native_desktop] = true }
    opts.on("--runtime-files NAMES", String) { |value| options[:runtime_files] = value }
    opts.on("--required-core-libraries PATH", String) { |value| options[:required_core_libraries] = value }
    opts.on("--tauri-app PATH", String) { |value| options[:tauri_app] = value }
    opts.on("--manifest PATH", String) { |value| options[:manifest] = value }
    opts.on("--base-index PATH", String) { |value| options[:base_index] = value }
    opts.on("--output PATH", String) { |value| options[:output] = value }
    opts.on("--generated-at UNIX_SECONDS", Integer) { |value| options[:generated_at] = value }
    opts.on("--expires-at UNIX_SECONDS", Integer) { |value| options[:expires_at] = value }
  end
  parser.parse!(argv)
  options
rescue OptionParser::ParseError => error
  fail_with(error.message)
end

def selected_service_catalog(catalog, raw)
  return catalog if raw.nil?

  names = raw.split(",").map(&:strip).reject(&:empty?)
  fail_with("--services contains duplicate service") unless names.uniq.length == names.length
  unknown = names - catalog.map { |entry| entry.fetch("name") }
  fail_with("--services contains unknown service: #{unknown.join(", ")}") unless unknown.empty?
  names.map do |name|
    catalog.find { |entry| entry.fetch("name") == name }
  end
end

def selected_worker_catalog(catalog, raw)
  return catalog if raw.nil?

  names = raw.split(",").map(&:strip).reject(&:empty?)
  fail_with("--workers contains duplicate worker") unless names.uniq.length == names.length
  unknown = names - catalog.map { |entry| entry.fetch("name") }
  fail_with("--workers contains unknown worker: #{unknown.join(", ")}") unless unknown.empty?
  names.map { |name| catalog.find { |entry| entry.fetch("name") == name } }
end

def selected_tool_catalog(catalog, raw)
  return catalog if raw.nil?

  names = raw.split(",").map(&:strip).reject(&:empty?)
  fail_with("--tools contains duplicate tool") unless names.uniq.length == names.length
  unknown = names - catalog.map { |entry| entry.fetch("binary") }
  fail_with("--tools contains unknown tool: #{unknown.join(", ")}") unless unknown.empty?
  names.map { |name| catalog.find { |entry| entry.fetch("binary") == name } }
end

def selected_manifest_service_catalog(catalog, manifest)
  raw = manifest["services"]
  fail_with("manifest services must be an array") unless raw.is_a?(Array)
  fail_with("manifest services contain duplicate service") unless raw.uniq.length == raw.length
  selected_service_catalog(catalog, raw.join(","))
end

def sha256(path)
  Digest::SHA256.file(path).hexdigest
end

def cargo_version(root, crate)
  fail_with("invalid Cargo package: #{crate}") unless crate.match?(/\A[a-zA-Z0-9_-]+\z/)
  paths = Dir.glob(root.join("crates", "*", crate, "Cargo.toml").to_s)
  fail_with("expected one Cargo.toml for #{crate}, found #{paths.length}") unless paths.length == 1
  content = File.read(paths.fetch(0))
  match = content.match(/^version\s*=\s*"([^"]+)"/)
  fail_with("missing version for #{crate}") unless match
  match[1]
rescue Errno::ENOENT
  fail_with("missing Cargo.toml for #{crate}")
end

def protocol_version(root)
  content = File.read(root.join("crates", "process", "a4n-service-protocol", "src", "registry.rs"))
  match = content.match(/PROTOCOL_VERSION:\s*u32\s*=\s*(\d+)/)
  fail_with("missing protocol version") unless match
  Integer(match[1])
end

def catalog_schema_version(root, source, constant)
  content = File.read(root.join("crates", "process", "a4n-process-catalog", "src", source))
  match = content.match(/#{constant}:\s*u32\s*=\s*(\d+)/)
  fail_with("missing #{constant}") unless match
  Integer(match[1])
end

def release_manifest_schema_version(root)
  catalog_schema_version(root, "release.rs", "RELEASE_MANIFEST_SCHEMA_VERSION")
end

def sidecar_health_path(root)
  content = File.read(root.join("crates", "process", "a4n-service-protocol", "src", "lib.rs"))
  match = content.match(/SIDECAR_HEALTH_PATH:\s*&str\s*=\s*"([^"]+)"/)
  fail_with("missing sidecar health path") unless match
  match[1]
end

def required_option(options, key)
  value = options[key]
  flag = "--#{key.to_s.tr("_", "-")}"
  fail_with("#{flag} is required") unless value.is_a?(String) && !value.strip.empty?
  value
end

def required_identifier_option(options, key)
  value = required_option(options, key)
  fail_with("--#{key.to_s.tr("_", "-")} is invalid") unless value.match?(/\A[a-z0-9][a-z0-9_-]*\z/)
  value
end

def load_inventory(path, label, required_fields:, identifier_fields:, unique_fields:)
  entries = JSON.parse(File.read(path))
  fail_with("#{label} must be a non-empty array") unless entries.is_a?(Array) && !entries.empty?
  entries.each do |entry|
    valid = entry.is_a?(Hash) && required_fields.all? do |field|
      value = entry[field]
      value.is_a?(String) && !value.strip.empty?
    end
    fail_with("#{label} entry is incomplete") unless valid
    identifier_fields.each do |field|
      fail_with("#{label} #{field} is invalid") unless entry.fetch(field).match?(/\A[a-z0-9][a-z0-9_-]*\z/)
    end
  end
  unique_fields.each do |field|
    values = entries.map { |entry| entry.fetch(field) }
    fail_with("#{label} #{field} values are duplicated") unless values.uniq.length == values.length
  end
  entries
rescue JSON::ParserError => error
  fail_with("#{label} JSON is invalid: #{error.message}")
rescue Errno::ENOENT => error
  fail_with("#{label} is unavailable: #{error.message}")
end

def load_service_catalog(root)
  catalog = load_inventory(
    root.join("crates/process/a4n-process-catalog/service-catalog.json"),
    "service catalog",
    required_fields: %w[name binary launcher capability_version addr_env url_env default_addr],
    identifier_fields: %w[name binary launcher],
    unique_fields: %w[name binary addr_env url_env]
  )
  catalog.each do |entry|
    fail_with("service catalog environment is invalid") unless %w[addr_env url_env].all? do |field|
      entry.fetch(field).match?(/\AA4N_[A-Z0-9_]+\z/)
    end
  end
  catalog
end

def load_worker_catalog(root)
  load_inventory(
    root.join("crates/process/a4n-process-catalog/worker-catalog.json"),
    "worker catalog",
    required_fields: %w[name binary launcher],
    identifier_fields: %w[name binary launcher],
    unique_fields: %w[name binary]
  )
end

def load_tool_catalog(root)
  load_inventory(
    root.join("crates/process/a4n-process-catalog/release-tools.json"),
    "release tool catalog",
    required_fields: %w[package binary],
    identifier_fields: %w[package binary],
    unique_fields: %w[package binary]
  )
end

def load_capability_package_catalog(root)
  document = JSON.parse(File.read(root.join(CAPABILITY_CATALOG_PATH)))
  fail_with("capability package catalog schema is incompatible") unless document.fetch("schema_version") == 3
  entries = document.fetch("packages")
  fail_with("capability package catalog must be a non-empty array") unless entries.is_a?(Array) && !entries.empty?
  ids = entries.map { |entry| entry.fetch("id") }
  fail_with("capability package ids are duplicated") unless ids.uniq.length == ids.length
  entries.each do |entry|
    fail_with("capability package entry is invalid") unless entry.is_a?(Hash) && entry.fetch("id").match?(/\A[a-z0-9][a-z0-9-]*\z/)
    fail_with("capability package kind is invalid") unless %w[user runtime].include?(entry.fetch("kind"))
    %w[dependencies services workers tools frontend].each do |field|
      fail_with("capability package #{entry.fetch("id")} #{field} must be an array") unless entry.fetch(field).is_a?(Array)
    end
    entry["external_binaries"] ||= []
    fail_with("capability package external_binaries must have valid names") unless
      entry["external_binaries"].is_a?(Array) && entry["external_binaries"].all? { |name| name.is_a?(String) && name.match?(/\A[a-z0-9][a-z0-9-]*\z/) }
  end
  external = entries.flat_map { |entry| entry.fetch("external_binaries") }
  fail_with("external binaries must have one owner") unless external.uniq == external
  load_frontend_module_catalog(root, entries)
  entries
rescue JSON::ParserError, KeyError, TypeError => error
  fail_with("capability package catalog is invalid: #{error.message}")
rescue Errno::ENOENT => error
  fail_with("capability package catalog is unavailable: #{error.message}")
end

def load_frontend_module_catalog(root, packages = nil)
  document = JSON.parse(File.read(root.join(CAPABILITY_CATALOG_PATH)))
  modules = document.fetch("frontend_modules")
  fail_with("capability frontend modules must be an array") unless modules.is_a?(Array)
  ids = modules.map { |entry| entry.fetch("id") }
  fail_with("capability frontend module IDs are duplicated") unless ids.uniq.length == ids.length
  packages ||= document.fetch("packages")
  settings_tabs = modules.filter_map { |entry| entry["settings_tab"] }
  fail_with("capability settings tabs are duplicated") unless settings_tabs.uniq.length == settings_tabs.length
  modules.each do |entry|
    owner = packages.find { |package| package.fetch("id") == entry.fetch("package_id") }
    source = entry.fetch("source")
    routes = entry.fetch("routes")
    valid_source = source.is_a?(String) && source.match?(%r{\Asrc/pages/[A-Za-z0-9_./-]+\.tsx?\z}) &&
                   !source.split("/").any? { |part| %w[. ..].include?(part) }
    valid_id = entry.fetch("id").is_a?(String) && entry.fetch("id").match?(/\A[a-z0-9][a-z0-9-]*\z/)
    tab = entry["settings_tab"]
    valid_tab = tab.nil? || (tab.is_a?(String) && tab.match?(/\A[a-z][a-z0-9-]*\z/))
    valid_routes = routes.is_a?(Array) && (!routes.empty? || !tab.nil?) && routes.all? do |route|
      route.is_a?(String) && route.start_with?("/") && !route.include?("..") && route.length < 256
    end
    fail_with("capability frontend module declaration is invalid") unless valid_id && owner && owner.fetch("frontend").include?(entry.fetch("id")) &&
      valid_source && entry.fetch("export_name").is_a?(String) && entry.fetch("export_name").match?(/\A[A-Za-z_$][\w$]*\z/) &&
      valid_routes && valid_tab
  end
  routes = modules.flat_map { |entry| entry.fetch("routes") }
  fail_with("capability frontend routes are duplicated") unless routes.uniq.length == routes.length
  modules
rescue JSON::ParserError, KeyError, TypeError => error
  fail_with("capability frontend catalog is invalid: #{error.message}")
end

def capability_package_selection(root, raw, service_catalog, worker_catalog, tool_catalog)
  return nil if raw.nil?

  aliases = {
    "core" => ["platform"],
    "novel" => ["novel-management"],
    "media" => ["manga", "video", "galgame"],
    "full" => nil
  }
  catalog = load_capability_package_catalog(root)
  by_id = catalog.to_h { |entry| [entry.fetch("id"), entry] }
  requested = raw.split(",", -1).map(&:strip)
  fail_with("--package-set contains an empty package") if requested.any?(&:empty?)
  fail_with("--package-set contains duplicate package") unless requested.uniq.length == requested.length
  requested = catalog.map { |entry| entry.fetch("id") } if requested.include?("full")
  requested = requested.flat_map { |id| aliases.fetch(id, [id]) }
  selected = {}
  visiting = {}
  visit = lambda do |id|
    fail_with("--package-set contains unknown package: #{id}") unless by_id.key?(id)
    return if selected.key?(id)
    fail_with("capability package dependency cycle includes #{id}") if visiting[id]
    visiting[id] = true
    by_id.fetch(id).fetch("dependencies").each { |dependency| visit.call(dependency) }
    visiting.delete(id)
    selected[id] = true
  end
  catalog.select { |entry| entry.fetch("required") }.each { |entry| visit.call(entry.fetch("id")) }
  requested.each { |id| visit.call(id) }
  selected_entries = catalog.select { |entry| selected.key?(entry.fetch("id")) }
  service_names = selected_entries.flat_map { |entry| entry.fetch("services") }.uniq
  worker_names = selected_entries.flat_map { |entry| entry.fetch("workers") }.uniq
  tool_names = selected_entries.flat_map { |entry| entry.fetch("tools") }.uniq
  service_names.each do |name|
    fail_with("package catalog references unknown service: #{name}") unless service_catalog.any? { |entry| entry.fetch("name") == name }
  end
  worker_names.each do |name|
    fail_with("package catalog references unknown worker: #{name}") unless worker_catalog.any? { |entry| entry.fetch("name") == name }
  end
  required_tools = service_names.map do |name|
    service_catalog.find { |entry| entry.fetch("name") == name }.fetch("binary")
  end
  required_tools.concat(selected_entries.flat_map { |entry| entry.fetch("workers") }.map do |name|
    worker_catalog.find { |entry| entry.fetch("name") == name }.fetch("binary")
  end)
  tool_names.concat(required_tools).uniq!
  known_tools = tool_catalog.map { |entry| entry.fetch("binary") }
  unknown_tools = tool_names - known_tools
  fail_with("package catalog references unknown tool: #{unknown_tools.join(", ")}") unless unknown_tools.empty?
  external = selected_entries.flat_map { |entry| entry.fetch("external_binaries") }
  fail_with("external binaries must have distinct tool names") unless (external & known_tools).empty?
  {
    packages: selected_entries.map { |entry| entry.fetch("id") },
    services: service_names,
    workers: worker_names,
    tools: tool_names,
    external_binaries: external,
    frontend: selected_entries.flat_map { |entry| entry.fetch("frontend") }.uniq
  }
end

def tool_catalog_for_package(tool_catalog, package)
  tool_catalog.reject { |entry| entry.fetch("package") == package }
end

def load_release_inventories(root)
  service_catalog = load_service_catalog(root)
  worker_catalog = load_worker_catalog(root)
  tool_catalog = release_tools_for_processes(load_tool_catalog(root), service_catalog, worker_catalog)
  tool_binaries = tool_catalog.map { |entry| entry.fetch("binary") }.to_h { |binary| [binary, true] }
  fail_with("combined release tool inventory contains duplicate names") unless
    tool_binaries.length == tool_catalog.length && tool_catalog.map { |entry| entry.fetch("package") }.uniq.length == tool_catalog.length
  missing_launchers = (service_catalog + worker_catalog).map { |entry| entry.fetch("launcher") }.uniq.reject do |launcher|
    tool_binaries[launcher]
  end
  fail_with("service catalog references unreleased launchers: #{missing_launchers.join(", ")}") unless missing_launchers.empty?
  [service_catalog, worker_catalog, tool_catalog]
end

def print_service_rows(root, package_set)
  health_path = sidecar_health_path(root)
  service_catalog, worker_catalog, tool_catalog = load_release_inventories(root)
  selection = capability_package_selection(root, package_set, service_catalog, worker_catalog, tool_catalog)
  names = selection&.fetch(:services)
  catalog = names ? service_catalog.select { |entry| names.include?(entry.fetch("name")) } : service_catalog
  catalog.each do |entry|
    puts (%w[name launcher addr_env url_env].map { |field| entry.fetch(field) } + [health_path]).join("\t")
  end
end

def print_worker_rows(root, package_set)
  services, workers, tools = load_release_inventories(root)
  selection = capability_package_selection(root, package_set, services, workers, tools)
  workers.select { |entry| selection.nil? || selection.fetch(:workers).include?(entry.fetch("name")) }.each do |entry|
    puts %w[name launcher].map { |field| entry.fetch(field) }.join("\t")
  end
end

def print_tool_rows(root, options)
  service_catalog, worker_catalog, tool_catalog = load_release_inventories(root)
  selection = capability_package_selection(root, options[:package_set], service_catalog, worker_catalog, tool_catalog)
  names = selection&.fetch(:tools)
  tool_catalog = tool_catalog.select { |entry| names.include?(entry.fetch("binary")) } if names
  tool_catalog = tool_catalog.reject { |entry| entry.fetch("http_only", false) } if options[:native_desktop]
  tool_catalog.each do |entry|
    puts %w[package binary].map { |field| entry.fetch(field) }.join("\t")
  end
end

def binary_extension(target)
  target.include?("windows") ? ".exe" : ""
end

def runtime_file_name(target)
  return "onnxruntime.dll" if target.include?("windows")
  return "libonnxruntime.dylib" if target.include?("darwin") || target.include?("macos")

  "libonnxruntime.so.1"
end

def runtime_directory(package_root, tauri_app)
  tauri_app ? package_root.join(tauri_app.fetch(:root), "Contents", "Resources") : package_root.join("bin", "services")
end

def external_binary_filenames(binaries, target)
  binaries.map { |binary| "#{binary}#{binary_extension(target)}" }
end

def known_external_binary_filenames(root, target)
  binaries = load_capability_package_catalog(root).flat_map { |entry| entry.fetch("external_binaries") }
  external_binary_filenames(binaries, target)
end

def runtime_file_entries(package_root, tauri_app, selected_names, required_names, optional_names)
  runtime_root = runtime_directory(package_root, tauri_app)
  names = Dir[runtime_root.join("*").to_s]
    .select { |path| File.file?(path) }
    .map { |path| File.basename(path) }
    .sort
  required_names.each { |name| fail_with("missing #{name}") unless names.include?(name) }
  names -= optional_names - required_names
  unless selected_names.nil?
    unknown = selected_names - names
    fail_with("--runtime-files contains missing file: #{unknown.join(", ")}") unless unknown.empty?
    names = (required_names + selected_names).uniq
  end
  names.map do |name|
    path = runtime_root.join(name)
    relative = if tauri_app
                 "#{tauri_app.fetch(:root)}/Contents/Resources/#{name}"
               else
                 "bin/services/#{name}"
               end
    {
      "name" => name,
      "path" => relative,
      "sha256" => sha256(path)
    }
  end
end

def safe_package_path(root, relative)
  relative = validate_relative_manifest_path(relative)
  path = root.join(relative).cleanpath
  root_path = root.cleanpath
  fail_with("manifest path escapes package root") unless path.to_s.start_with?(root_path.to_s + File::SEPARATOR)
  if path.exist? || File.symlink?(path.to_s)
    begin
      resolved_root = root.realpath
      resolved_path = path.realpath
      fail_with("manifest path resolves outside package root") unless resolved_path.to_s.start_with?(resolved_root.to_s + File::SEPARATOR)
    rescue SystemCallError
      fail_with("manifest path cannot be resolved")
    end
  end
  path
end

def validate_relative_manifest_path(relative)
  fail_with("manifest path must be a string") unless relative.is_a?(String)
  value = relative
  fail_with("manifest path is empty") if value.empty?
  fail_with("manifest path contains NUL") if value.include?("\0")
  fail_with("manifest path must be relative") if Pathname.new(value).absolute? || value.match?(/\A[A-Za-z]:[\\\/]/)
  fail_with("manifest path must use forward slashes") if value.include?("\\")
  fail_with("manifest path contains an empty or current component") if value.split("/").any? { |part| part.empty? || part == "." }
  fail_with("manifest path contains traversal") if value.split("/").include?("..")
  value
end

def sha256_value?(value)
  value.is_a?(String) && value.match?(/\A[0-9a-fA-F]{64}\z/)
end

def manifest_file_name(path)
  path.to_s.split(/[\\\/]/).last
end

def manifest_checksum_path(package_root, output)
  relative = output.relative_path_from(package_root).to_s
  relative = output.basename.to_s if relative.split(/[\\\/]/).include?("..")
  validate_relative_manifest_path(relative)
end

def tauri_app_layout(options, package_root, target)
  return unless options[:tauri_app]
  fail_with("--tauri-app requires a macOS target") unless target.include?("darwin") || target.include?("macos")

  app = Pathname(options[:tauri_app]).expand_path
  relative = app.relative_path_from(package_root).to_s
  validate_relative_manifest_path(relative)
  fail_with("Tauri app must be a direct child of package root") if relative.include?(File::SEPARATOR)
  fail_with("Tauri app must have an .app suffix") unless relative.end_with?(".app")
  fail_with("missing Tauri app: #{relative}") unless app.directory?

  { root: relative }
rescue ArgumentError
  fail_with("Tauri app must be inside package root")
end

def manifest_layout(binaries, target)
  host = binaries.find { |entry| entry.fetch("service") == "host" }
  fail_with("manifest must contain one host") unless host && binaries.count { |entry| entry.fetch("service") == "host" } == 1
  match = host.fetch("path").match(%r{\A([^/]+\.app)/Contents/MacOS/[^/]+\z})
  return { type: :portable } unless match

  fail_with("Tauri app layout requires a macOS target") unless target.include?("darwin") || target.include?("macos")
  app_root = match[1]
  { type: :tauri_macos, root: app_root }
end

def generate(options)
  root = Pathname(__dir__).parent
  package_root = Pathname(required_option(options, :package_root)).expand_path
  target = required_option(options, :target)
  package = required_identifier_option(options, :package)
  output = Pathname(required_option(options, :output)).expand_path
  catalog, worker_catalog, all_tool_catalog = load_release_inventories(root)
  package_selection = capability_package_selection(root, options[:package_set], catalog, worker_catalog, all_tool_catalog)
  selected_catalog = selected_service_catalog(
    catalog,
    package_selection ? package_selection.fetch(:services).join(",") : options[:services]
  )
  selected_workers = selected_worker_catalog(
    worker_catalog,
    package_selection ? package_selection.fetch(:workers).join(",") : options[:workers]
  )
  tool_catalog = tool_catalog_for_package(all_tool_catalog, package)
  selected_tool_names = package_selection ? (package_selection.fetch(:tools) & tool_catalog.map { |entry| entry.fetch("binary") }).join(",") : options[:tools]
  tool_catalog = selected_tool_catalog(tool_catalog, selected_tool_names)
  selected_process_binaries = tool_catalog.map { |tool| tool.fetch("binary") }
  required_process_binaries = selected_catalog.map { |entry| entry.fetch("binary") } + selected_workers.map { |entry| entry.fetch("binary") }
  missing_process_binaries = required_process_binaries - selected_process_binaries
  fail_with("selected tools omit process launchers: #{missing_process_binaries.uniq.join(", ")}") unless missing_process_binaries.empty?
  extension = binary_extension(target)
  protocol = protocol_version(root)
  schema_version = release_manifest_schema_version(root)
  binaries = []
  tauri_app = tauri_app_layout(options, package_root, target)

  host_name = "#{package}#{extension}"
  host_relative = if tauri_app
                    "#{tauri_app.fetch(:root)}/Contents/MacOS/#{host_name}"
                  else
                    "bin/#{host_name}"
                  end
  host_path = safe_package_path(package_root, host_relative)
  fail_with("missing #{host_relative}") unless host_path.file?
  binaries << {
    "name" => host_name,
    "service" => "host",
    "path" => host_relative,
    "version" => cargo_version(root, package),
    "target" => target,
    "sha256" => sha256(host_path),
    "protocol_version" => protocol,
    "capability_version" => nil
  }

  selected_catalog.each do |entry|
    binary = "#{entry.fetch("binary")}#{extension}"
    relative = if tauri_app
                 "#{tauri_app.fetch(:root)}/Contents/MacOS/#{binary}"
               else
                 "bin/#{binary}"
               end
    path = safe_package_path(package_root, relative)
    fail_with("missing #{relative}") unless path.file?
    binaries << {
      "name" => binary,
      "service" => entry.fetch("name"),
      "path" => relative,
      "version" => cargo_version(root, entry.fetch("binary")),
      "target" => target,
      "sha256" => sha256(path),
      "protocol_version" => protocol,
      "capability_version" => entry.fetch("capability_version")
    }
  end

  selected_workers.each do |entry|
    binary = "#{entry.fetch("binary")}#{extension}"
    relative = if tauri_app
                 "#{tauri_app.fetch(:root)}/Contents/MacOS/#{binary}"
               else
                 "bin/#{binary}"
               end
    path = safe_package_path(package_root, relative)
    fail_with("missing #{relative}") unless path.file?
    binaries << {
      "name" => binary,
      "service" => entry.fetch("name"),
      "path" => relative,
      "version" => cargo_version(root, entry.fetch("binary")),
      "target" => target,
      "sha256" => sha256(path),
      "protocol_version" => protocol,
      "capability_version" => entry.fetch("capability_version")
    }
  end

  tools = tool_catalog.map do |entry|
    crate = entry.fetch("package")
    tool = entry.fetch("binary")
    name = "#{tool}#{extension}"
    relative = if tauri_app
                 "#{tauri_app.fetch(:root)}/Contents/MacOS/#{name}"
               else
                 "bin/#{name}"
               end
    path = safe_package_path(package_root, relative)
    fail_with("missing #{relative}") unless path.file?
    {
      "name" => name,
      "path" => relative,
      "version" => cargo_version(root, crate),
      "target" => target,
      "sha256" => sha256(path)
    }
  end

  selected_runtime_names = if options[:runtime_files]
                             names = options[:runtime_files].split(",").map(&:strip)
                             fail_with("--runtime-files contains an empty or duplicated name") if names.empty? || names.any?(&:empty?) || names.uniq.length != names.length
                             names
                           end
  capability_packages = if package_selection
                          package_selection.fetch(:packages)
                        else
                          load_capability_package_catalog(root).filter_map do |entry|
                            closure = capability_package_selection(root, entry.fetch("id"), catalog, worker_catalog, all_tool_catalog)
                            entry.fetch("id") if (closure.fetch(:workers) - selected_workers.map { |worker| worker.fetch("name") }).empty? &&
                                                (closure.fetch(:services) - selected_catalog.map { |service| service.fetch("name") }).empty? &&
                                                external_binary_filenames(closure.fetch(:external_binaries), target).all? { |name| runtime_directory(package_root, tauri_app).join(name).file? }
                          end
                        end
  selection = package_selection || capability_package_selection(root, capability_packages.join(","), catalog, worker_catalog, all_tool_catalog)
  external = external_binary_filenames(selection.fetch(:external_binaries), target)
  known_external = known_external_binary_filenames(root, target)
  onnx = runtime_file_name(target)
  required = external.dup
  required << onnx if selected_catalog.any? { |entry| entry.fetch("name") == "embedding-local" }
  runtime_files = runtime_file_entries(package_root, tauri_app, selected_runtime_names, required, known_external + [onnx])

  manifest = {
    "schema_version" => schema_version,
    "package" => package,
    "version" => binaries.first.fetch("version"),
    "target" => target,
    "protocol_version" => protocol,
    "capability_packages" => capability_packages,
    "frontend" => selection.fetch(:frontend),
    "workers" => selected_workers.map { |entry| entry.fetch("name") },
    "services" => selected_catalog.map { |entry| entry.fetch("name") },
    "shared_libraries" => runtime_files.map { |entry| entry.fetch("name") } - external - [onnx],
    "binaries" => binaries,
    "tools" => tools,
    "runtime_files" => runtime_files
  }
  manifest_relative = manifest_checksum_path(package_root, output)
  File.write(output, JSON.pretty_generate(manifest) + "\n")
  checksum = output.sub_ext(".sha256")
  files = (binaries + tools + runtime_files).uniq { |entry| entry.fetch("path") }
  checksum_entries = files.map { |entry| "#{entry.fetch("sha256")}  #{entry.fetch("path")}" }
  checksum_entries << "#{sha256(output)}  #{manifest_relative}"
  File.write(checksum, checksum_entries.join("\n") + "\n")
  puts "generated #{output} (#{binaries.length} binaries, #{tools.length} tools, #{runtime_files.length} runtime file)"
end

def verify(options)
  root = Pathname(__dir__).parent
  package_root = Pathname(required_option(options, :package_root)).expand_path
  path = Pathname(required_option(options, :manifest)).expand_path
  catalog, worker_catalog, all_tool_catalog = load_release_inventories(root)
  schema_version = release_manifest_schema_version(root)
  manifest = JSON.parse(File.read(path))
  fail_with("manifest schema version is unsupported") unless manifest.fetch("schema_version") == schema_version
  package = manifest.fetch("package")
  tool_catalog = tool_catalog_for_package(all_tool_catalog, package)
  version = manifest.fetch("version")
  target = manifest.fetch("target")
  protocol = manifest.fetch("protocol_version")
  fail_with("manifest package is invalid") unless package.is_a?(String) && package.match?(/\A[a-z0-9][a-z0-9_-]*\z/)
  fail_with("manifest version is empty") unless version.is_a?(String) && !version.strip.empty?
  fail_with("manifest target is empty") unless target.is_a?(String) && !target.strip.empty?
  fail_with("manifest protocol version is invalid") unless protocol.is_a?(Integer)
  fail_with("manifest protocol version does not match release") unless protocol == protocol_version(root)
  workers = manifest.fetch("workers")
  fail_with("manifest workers must be an array") unless workers.is_a?(Array)
  fail_with("manifest workers contain duplicates") unless workers.uniq.length == workers.length
  unknown_workers = workers - worker_catalog.map { |entry| entry.fetch("name") }
  fail_with("manifest workers contain unknown worker: #{unknown_workers.join(", ")}") unless unknown_workers.empty?
  selected_workers = worker_catalog.select { |entry| workers.include?(entry.fetch("name")) }
  binaries = manifest.fetch("binaries")
  fail_with("manifest binaries must be an array") unless binaries.is_a?(Array)
  selected_catalog = selected_manifest_service_catalog(catalog, manifest)
  packages = manifest.fetch("capability_packages")
  fail_with("manifest capability_packages must be a unique non-empty array") unless packages.is_a?(Array) && !packages.empty? && packages.uniq.length == packages.length
  closure = capability_package_selection(root, packages.join(","), catalog, worker_catalog, all_tool_catalog)
  fail_with("manifest capability package dependencies are incomplete") unless (closure.fetch(:packages) - packages).empty? &&
    (closure.fetch(:workers) - workers).empty? &&
    (closure.fetch(:services) - selected_catalog.map { |entry| entry.fetch("name") }).empty?
  frontend = manifest.fetch("frontend")
  fail_with("manifest frontend must be an array") unless frontend.is_a?(Array) && frontend.uniq.length == frontend.length
  fail_with("manifest frontend closure is incomplete") unless (closure.fetch(:frontend) - frontend).empty?
  binary_services = binaries.map { |entry| entry.fetch("service") }
  expected_services = ["host"] + selected_catalog.map { |entry| entry.fetch("name") } + selected_workers.map { |entry| entry.fetch("name") }
  services_match = binary_services.length == expected_services.length &&
                   (binary_services - expected_services).empty? &&
                   (expected_services - binary_services).empty?
  fail_with("manifest binaries do not match process catalogs") unless services_match
  duplicate_names = binaries.group_by { |entry| entry.fetch("name") }
    .values.any? { |entries| entries.map { |entry| [entry.fetch("path"), entry.fetch("sha256")] }.uniq.length > 1 }
  fail_with("manifest binary names reference different artifacts") if duplicate_names
  binaries.each do |entry|
    name = entry.fetch("name")
    entry_target = entry.fetch("target")
    entry_protocol = entry.fetch("protocol_version")
    fail_with("manifest binary entry is incomplete") unless entry_target == target && entry_protocol == protocol
    fail_with("manifest binary version is empty") unless entry.fetch("version").is_a?(String) && !entry.fetch("version").strip.empty?
    fail_with("manifest binary SHA-256 is invalid") unless sha256_value?(entry.fetch("sha256"))
    fail_with("manifest binary name does not match path") unless manifest_file_name(entry.fetch("path")) == name
    actual_path = safe_package_path(package_root, entry.fetch("path"))
    fail_with("missing #{entry.fetch("path")}") unless actual_path.file?
    actual = sha256(actual_path)
    fail_with("SHA-256 mismatch for #{entry.fetch("service")}") unless actual.casecmp?(entry.fetch("sha256"))
  end
  extension = binary_extension(target)
  layout = manifest_layout(binaries, target)
  host = binaries.find { |entry| entry.fetch("service") == "host" }
  expected_host_name = "#{package}#{extension}"
  fail_with("manifest Host name does not match package") unless host.fetch("name") == expected_host_name
  fail_with("manifest version does not match package") unless version == cargo_version(root, package)
  fail_with("manifest version does not match host") unless host.fetch("version") == version
  expected_host_path = if layout.fetch(:type) == :tauri_macos
                         "#{layout.fetch(:root)}/Contents/MacOS/#{expected_host_name}"
                       else
                         "bin/#{expected_host_name}"
                       end
  fail_with("manifest host path is invalid") unless host.fetch("path") == expected_host_path
  tools = manifest.fetch("tools")
  fail_with("manifest tools must be an array") unless tools.is_a?(Array)
  tool_catalog = tool_catalog.reject { |entry| entry.fetch("package") == package }
  known_tool_names = tool_catalog.map { |entry| "#{entry.fetch("binary")}#{extension}" }
  tool_names = tools.map { |entry| entry.fetch("name") }
  fail_with("manifest tools contain duplicates") unless tool_names.uniq.length == tool_names.length
  unknown_tools = tool_names - known_tool_names
  fail_with("manifest tools contain unknown tool: #{unknown_tools.join(", ")}") unless unknown_tools.empty?
  required_tool_names = selected_catalog.map { |entry| "#{entry.fetch("binary")}#{extension}" } + selected_workers.map { |entry| "#{entry.fetch("binary")}#{extension}" }
  fail_with("manifest tools omit a selected process launcher") unless (required_tool_names - tool_names).empty?
  tool_catalog.each do |tool_spec|
    crate = tool_spec.fetch("package")
    name = "#{tool_spec.fetch("binary")}#{extension}"
    next unless tool_names.include?(name)
    entry = tools.find { |candidate| candidate.fetch("name") == name }
    expected_path = if layout.fetch(:type) == :tauri_macos
                      "#{layout.fetch(:root)}/Contents/MacOS/#{name}"
                    else
                      "bin/#{name}"
                    end
    fail_with("manifest tool target is invalid") unless entry.fetch("target") == target
    fail_with("manifest tool version is invalid") unless entry.fetch("version") == cargo_version(root, crate)
    fail_with("manifest tool SHA-256 is invalid") unless sha256_value?(entry.fetch("sha256"))
    fail_with("manifest tool name does not match path") unless manifest_file_name(entry.fetch("path")) == name
    fail_with("manifest tool path does not match layout") unless entry.fetch("path") == expected_path
    actual_path = safe_package_path(package_root, entry.fetch("path"))
    fail_with("missing #{entry.fetch("path")}") unless actual_path.file?
    fail_with("SHA-256 mismatch for #{name}") unless sha256(actual_path).casecmp?(entry.fetch("sha256"))
  end
  runtime_files = manifest.fetch("runtime_files")
  fail_with("manifest must contain runtime files") unless runtime_files.is_a?(Array) && !runtime_files.empty?
  shared_libraries = manifest.fetch("shared_libraries")
  fail_with("manifest shared_libraries must be an array") unless shared_libraries.is_a?(Array)
  fail_with("manifest shared libraries are duplicated") unless shared_libraries.uniq.length == shared_libraries.length
  expected_runtime_name = runtime_file_name(target)
  requires_onnx = manifest.fetch("services").include?("embedding-local")
  onnx_count = runtime_files.count { |entry| entry.fetch("name") == expected_runtime_name }
  fail_with("manifest must contain one ONNX Runtime file") if requires_onnx && onnx_count != 1
  fail_with("manifest must omit ONNX Runtime when embedding-local is not selected") if !requires_onnx && onnx_count != 0
  external = external_binary_filenames(closure.fetch(:external_binaries), target)
  runtime_names = runtime_files.map { |entry| entry.fetch("name") }
  known_external = known_external_binary_filenames(root, target)
  if runtime_names.select { |name| known_external.include?(name) }.sort != external.sort
    fail_with("manifest external binaries do not match the package selection")
  end
  actual_shared_libraries = runtime_names - external - [expected_runtime_name]
  fail_with("manifest shared libraries do not match runtime files") unless shared_libraries.sort == actual_shared_libraries.sort
  runtime_files.each do |entry|
    name = entry.fetch("name")
    fail_with("manifest runtime file name is invalid") unless name.match?(/\A[a-zA-Z0-9._-]+\z/)
    fail_with("manifest runtime file SHA-256 is invalid") unless sha256_value?(entry.fetch("sha256"))
    fail_with("manifest runtime file name does not match path") unless manifest_file_name(entry.fetch("path")) == entry.fetch("name")
    expected_runtime_path = if layout.fetch(:type) == :tauri_macos
                              "#{layout.fetch(:root)}/Contents/Resources/#{name}"
                            else
                              "bin/services/#{name}"
                            end
    fail_with("manifest runtime file path is invalid") unless entry.fetch("path") == expected_runtime_path
    actual_path = safe_package_path(package_root, entry.fetch("path"))
    fail_with("missing #{entry.fetch("path")}") unless actual_path.file?
    actual = sha256(actual_path)
    fail_with("SHA-256 mismatch for #{entry.fetch("name")}") unless actual.casecmp?(entry.fetch("sha256"))
  end
  selected_catalog.each do |catalog_entry|
    manifest_entry = binaries.find { |entry| entry.fetch("service") == catalog_entry.fetch("name") }
    fail_with("manifest capability version does not match service catalog") unless manifest_entry.fetch("capability_version") == catalog_entry.fetch("capability_version")
    fail_with("manifest service version does not match package") unless manifest_entry.fetch("version") == cargo_version(root, catalog_entry.fetch("binary"))
    binary_name = "#{catalog_entry.fetch("binary")}#{binary_extension(target)}"
    expected_path = if layout.fetch(:type) == :tauri_macos
                      "#{layout.fetch(:root)}/Contents/MacOS/#{binary_name}"
                    else
                      "bin/#{binary_name}"
                    end
    fail_with("manifest service path does not match layout") unless manifest_entry.fetch("name") == binary_name && manifest_entry.fetch("path") == expected_path
  end
  selected_workers.each do |catalog_entry|
    manifest_entry = binaries.find { |entry| entry.fetch("service") == catalog_entry.fetch("name") }
    fail_with("manifest worker version does not match catalog") unless manifest_entry.fetch("version") == cargo_version(root, catalog_entry.fetch("binary"))
    fail_with("manifest worker capability version does not match catalog") unless manifest_entry.fetch("capability_version") == catalog_entry.fetch("capability_version")
    binary_name = "#{catalog_entry.fetch("binary")}#{binary_extension(target)}"
    expected_path = if layout.fetch(:type) == :tauri_macos
                      "#{layout.fetch(:root)}/Contents/MacOS/#{binary_name}"
                    else
                      "bin/#{binary_name}"
                    end
    fail_with("manifest worker path does not match layout") unless manifest_entry.fetch("name") == binary_name && manifest_entry.fetch("path") == expected_path
  end
  duplicate_paths = (binaries + tools + runtime_files)
    .group_by { |entry| entry.fetch("path") }
    .select { |_path, entries| entries.map { |entry| entry.fetch("sha256") }.uniq.length > 1 }
  fail_with("shared manifest paths have inconsistent hashes") unless duplicate_paths.empty?
  if options[:package_set]
    selection = capability_package_selection(root, options[:package_set], catalog, worker_catalog, all_tool_catalog)
    expected_tools = (selection.fetch(:tools) & tool_catalog.map { |entry| entry.fetch("binary") }).map { |name| "#{name}#{extension}" }
    expected = [selection.fetch(:packages), selection.fetch(:workers), selection.fetch(:services), selection.fetch(:frontend), expected_tools]
    actual = [packages, workers, manifest.fetch("services"), frontend, tool_names]
    fail_with("manifest does not match the selected package set") unless actual.zip(expected).all? { |entries, selected| entries.sort == selected.sort }

    binary_root = layout.fetch(:type) == :tauri_macos ? "#{layout.fetch(:root)}/Contents/MacOS" : "bin"
    declared_paths = (binaries + tools + runtime_files).map { |entry| entry.fetch("path") }
    Dir.glob("**/*", File::FNM_DOTMATCH, base: package_root.join(binary_root)).each do |relative|
      candidate = package_root.join(binary_root, relative)
      next if candidate.directory? && !candidate.symlink?
      fail_with("undeclared release file: #{binary_root}/#{relative}") unless candidate.file? && !candidate.symlink? && declared_paths.include?("#{binary_root}/#{relative}")
    end
  end
  puts "verified #{path} (#{binaries.length} binaries, #{tools.length} tools, #{runtime_files.length} runtime file)"
rescue JSON::ParserError, KeyError, TypeError => error
  fail_with("manifest JSON is invalid: #{error.message}")
end

def generate_installation_lock(options)
  root = Pathname(__dir__).parent
  manifest_path = Pathname(required_option(options, :manifest)).expand_path
  output = Pathname(required_option(options, :output)).expand_path
  manifest = JSON.parse(File.read(manifest_path))
  package_ids = manifest["capability_packages"] || manifest["package_ids"]
  fail_with("manifest capability_packages must be a unique non-empty array") unless package_ids.is_a?(Array) && !package_ids.empty? && package_ids.uniq.length == package_ids.length
  service_catalog, worker_catalog, tool_catalog = load_release_inventories(root)
  selection = capability_package_selection(root, package_ids.join(","), service_catalog, worker_catalog, tool_catalog)
  fail_with("manifest capability package dependencies are incomplete") unless (selection.fetch(:packages) - package_ids).empty?
  version = manifest.fetch("version")
  checksum = sha256(manifest_path)
  lock = {
    "schema_version" => 1,
    "packages" => selection.fetch(:packages).map do |package_id|
      {
        "id" => package_id,
        "version" => version,
        "root" => "bundles/#{version}",
        "manifest_sha256" => checksum
      }
    end
  }
  output.dirname.mkpath
  File.write(output, JSON.pretty_generate(lock) + "\n")
  puts "generated #{output} (#{lock.fetch("packages").length} packages)"
rescue JSON::ParserError, KeyError, TypeError => error
  fail_with("installation lock input is invalid: #{error.message}")
end

def capability_bundle_plan(root, options)
  target = required_option(options, :target)
  services, workers, tools = load_release_inventories(root)
  selection = capability_package_selection(root, required_option(options, :package_set), services, workers, tools)
  core = capability_package_selection(root, "core", services, workers, tools)
  owners = selection.fetch(:packages) - core.fetch(:packages)
  modules = load_frontend_module_catalog(root)
  packages = load_capability_package_catalog(root).select { |entry| owners.include?(entry.fetch("id")) }.to_h do |entry|
    service_names = entry.fetch("services")
    service_tools = services.filter_map { |service| service.fetch("binary") if service_names.include?(service.fetch("name")) }
    worker_tools = workers.filter_map { |worker| worker.fetch("binary") if entry.fetch("workers").include?(worker.fetch("name")) }
    binaries = (entry.fetch("tools") + service_tools + worker_tools).uniq
    frontend = modules.select { |module_entry| module_entry.fetch("package_id") == entry.fetch("id") }.map { |module_entry| module_entry.fetch("id") }
    [entry.fetch("id"), {
      binaries: binaries,
      external_binaries: entry.fetch("external_binaries"),
      frontend: frontend,
      prompts: service_names.include?("prompt"),
      runtime_files: service_names.include?("embedding-local") ? [runtime_file_name(target)] : []
    }]
  end
  {version: cargo_version(root, "a4n-tauri"), protocol_version: protocol_version(root),
   binary_extension: binary_extension(target), packages: packages}
end

def generate_bundle_manifest(options)
  root = Pathname(__dir__).parent
  package_root = Pathname(required_option(options, :package_root)).expand_path
  output = Pathname(required_option(options, :output)).expand_path
  version = required_option(options, :version)
  fail_with("invalid bundle version") unless version.match?(/\A[a-zA-Z0-9][a-zA-Z0-9._-]*\z/)
  service_catalog, worker_catalog, tool_catalog = load_release_inventories(root)
  selection = capability_package_selection(root, required_option(options, :package_set), service_catalog, worker_catalog, tool_catalog)
  package_ids = selection.fetch(:packages)
  if options[:capability_only]
    core = capability_package_selection(root, "core", service_catalog, worker_catalog, tool_catalog)
    package_ids -= core.fetch(:packages)
    fail_with("capability bundle has no optional packages") if package_ids.empty?
  end
  if options[:owned_package]
    fail_with("--owned-package is outside the selected closure") unless package_ids.include?(options[:owned_package])
    package_ids = [options[:owned_package]]
  end
  package_catalog = load_capability_package_catalog(root)
  target = options[:target] || (Gem.win_platform? ? "windows" : "native")
  known_external_binary_filenames(root, target).each do |name|
    owners = package_catalog.select { |entry| external_binary_filenames(entry.fetch("external_binaries"), target).include?(name) }
    declared = owners.any? { |entry| package_ids.include?(entry.fetch("id")) }
    present = package_root.join("bin", "services", name).file?
    fail_with("bundle external binary #{name} does not match package ownership") if declared != present
  end
  frontend_module_catalog = load_frontend_module_catalog(root, package_catalog)
  declared_frontend = package_ids.flat_map do |package_id|
    frontend_module_catalog.select { |entry| entry.fetch("package_id") == package_id }.map { |entry| entry.fetch("id") }
  end.uniq
  frontend_root = package_root.join("frontend")
  frontend_modules = Dir.glob(frontend_root.join("*", "module.js").to_s).filter_map do |path|
    file = Pathname(path)
    file.dirname.basename.to_s
  end.uniq
  unknown_frontend = frontend_modules - declared_frontend
  fail_with("bundle contains frontend module outside package ownership: #{unknown_frontend.join(", ")}") unless unknown_frontend.empty?
  if options[:require_frontend_modules]
    missing_frontend = declared_frontend - frontend_modules
    fail_with("bundle is missing frontend modules: #{missing_frontend.join(", ")}") unless missing_frontend.empty?
  end
  fail_with("bundle manifest output must be inside package root") unless output.to_s.start_with?(package_root.to_s + File::SEPARATOR)
  files = Dir.glob(package_root.join("**", "*").to_s).select do |path|
    file = Pathname(path)
    file.file? && !file.symlink? && file != output && file.basename.to_s != "package-manifest.json.sig"
  end.map do |path|
    file = Pathname(path)
    relative = file.relative_path_from(package_root).to_s.tr(File::SEPARATOR, "/")
    {
      "path" => relative,
      "sha256" => sha256(file)
    }
  end.sort_by { |entry| entry.fetch("path") }
  if options[:capability_only]
    core = capability_package_selection(root, "core", service_catalog, worker_catalog, tool_catalog)
    extension = binary_extension(target)
    core_process_paths = core.fetch(:tools).map { |binary| "bin/#{binary}#{extension}" }
    core_runtime = %r{\Abin/services/(?:liba4n_db\.(?:so|dylib)|a4n_db\.dll|(?:lib)?std-[0-9a-f]+\.(?:so|dylib|dll))\z}i
    duplicated_core = files.filter_map do |entry|
      path = entry.fetch("path")
      path if core_process_paths.include?(path) || path.match?(core_runtime)
    end
    fail_with("capability bundle contains Core artifacts: #{duplicated_core.join(", ")}") unless duplicated_core.empty?
  end
  manifest = {
    "schema_version" => catalog_schema_version(root, "installation.rs", "PACKAGE_BUNDLE_MANIFEST_SCHEMA_VERSION"),
    "package_ids" => package_ids,
    "version" => version,
    "required_core_libraries" => options[:required_core_libraries] ? JSON.parse(File.read(options[:required_core_libraries])) : {},
    "files" => files
  }
  output.dirname.mkpath
  File.write(output, JSON.pretty_generate(manifest) + "\n")
  puts "generated #{output} (#{files.length} files, #{package_ids.length} packages)"
rescue ArgumentError, KeyError, TypeError, JSON::ParserError, Errno::ENOENT => error
  fail_with("bundle manifest input is invalid: #{error.message}")
end

def generate_capability_index(options)
  root = Pathname(__dir__).parent
  receipt_path = Pathname(required_option(options, :manifest)).expand_path
  receipt = JSON.parse(File.read(receipt_path))
  fail_with("capability index receipts must be a non-empty array") unless receipt.is_a?(Array) && !receipt.empty?
  generated_at = options.fetch(:generated_at, Time.now.to_i)
  expires_at = options[:expires_at]
  fail_with("--expires-at must be later than generated-at") unless expires_at.is_a?(Integer) && expires_at > generated_at && generated_at >= 0
  catalog = JSON.parse(File.read(root.join(CAPABILITY_CATALOG_PATH))).fetch("packages")
  services, workers, tools = load_release_inventories(root)
  core = capability_package_selection(root, "core", services, workers, tools).fetch(:packages)
  bundle_schema = catalog_schema_version(root, "installation.rs", "PACKAGE_BUNDLE_MANIFEST_SCHEMA_VERSION")
  packages = receipt.map do |entry|
    manifest_path = receipt_path.dirname.join(entry.fetch("manifest")).cleanpath
    archive_path = receipt_path.dirname.join(entry.fetch("archive")).cleanpath
    manifest = JSON.parse(File.read(manifest_path))
    fail_with("registry bundle manifest schema is unsupported") unless manifest.fetch("schema_version") == bundle_schema
    ids = manifest.fetch("package_ids")
    fail_with("registry archives must own exactly one optional package") unless ids.is_a?(Array) && ids.length == 1 && !core.include?(ids.first)
    definition = catalog.find { |package| package.fetch("id") == ids.first }
    fail_with("registry archive has unknown package") unless definition
    url = URI.parse(entry.fetch("url"))
    fail_with("registry archives require HTTPS URLs without credentials or fragments") unless url.is_a?(URI::HTTPS) && url.host && !url.userinfo && !url.fragment
    signature = File.read(archive_path.to_s + ".sig")
    fail_with("archive and manifest signatures must exist") if signature.strip.empty? || File.read(manifest_path.to_s + ".sig").strip.empty?
    {
      "id" => ids.first, "version" => manifest.fetch("version"), "archive_url" => url.to_s,
      "archive_sha256" => sha256(archive_path), "archive_signature" => signature,
      "manifest_sha256" => sha256(manifest_path),
      "dependencies" => definition.fetch("dependencies"),
      "required_core_libraries" => manifest.fetch("required_core_libraries")
    }
  end
  index = {
    "schema_version" => catalog_schema_version(root, "index.rs", "CAPABILITY_INDEX_SCHEMA_VERSION"), "core_version" => required_option(options, :version),
    "target" => required_option(options, :target), "protocol_version" => protocol_version(root),
    "generated_at" => generated_at, "expires_at" => expires_at
  }
  if options[:base_index]
    baseline = JSON.parse(File.read(options[:base_index]))
    packages = replace_capability_index_package(index, baseline, packages)
  end
  ids = packages.map { |package| package.fetch("id") }
  fail_with("registry contains duplicate package IDs") unless ids.uniq.length == ids.length
  packages.each do |package|
    definition = catalog.find { |entry| entry.fetch("id") == package.fetch("id") }
    unless definition && !core.include?(package.fetch("id")) && definition.fetch("dependencies").sort == package.fetch("dependencies").sort
      fail_with("registry package does not match catalog: #{package.fetch("id")}")
    end
    fail_with("registry is missing dependency closure for #{package.fetch("id")}") unless (package.fetch("dependencies") - core - ids).empty?
  end
  index["packages"] = packages.sort_by { |entry| entry.fetch("id") }
  output = Pathname(required_option(options, :output)).expand_path
  output.dirname.mkpath
  File.write(output, JSON.pretty_generate(index) + "\n")
  puts "generated #{output} (#{packages.length} packages; sign this index before publishing)"
rescue JSON::ParserError, KeyError, TypeError, ArgumentError, Errno::ENOENT => error
  fail_with("capability index input is invalid: #{error.message}")
end

def replace_capability_index_package(index, baseline, packages)
  fields = %w[schema_version core_version target protocol_version]
  unless fields.all? { |field| baseline.fetch(field) == index.fetch(field) }
    fail_with("base capability index targets a different Core build contract")
  end
  unless index.fetch("generated_at") > baseline.fetch("generated_at")
    fail_with("updated capability index must be newer than its base index")
  end
  previous = baseline.fetch("packages")
  fail_with("base capability index must contain a package array") unless previous.is_a?(Array)
  fail_with("expected exactly one updated package") unless packages.length == 1
  updated = packages.first
  owner = updated.fetch("id")
  original = previous.find { |entry| entry.fetch("id") == owner }
  fail_with("base capability index does not contain #{owner}") unless original
  unless original.fetch("dependencies").sort == updated.fetch("dependencies").sort
    fail_with("updated capability #{owner} changes its dependency contract")
  end
  if original.fetch("manifest_sha256") == updated.fetch("manifest_sha256")
    fail_with("updated capability has the same manifest as its base package: #{owner}")
  end
  requirements = previous.flat_map { |package| package.fetch("required_core_libraries").to_a }.group_by(&:first)
  updated.fetch("required_core_libraries").each do |name, digest|
    unless requirements[name]&.all? { |_, known_digest| known_digest == digest }
      fail_with("updated capability #{owner} requires a different Core library: #{name}")
    end
  end
  previous.map { |entry| entry.fetch("id") == owner ? updated : entry }
end

# Shell callers consume machine-readable rows on Windows as well as Unix.
$stdout.binmode
command = ARGV.shift
root = Pathname(__dir__).parent
case command
when "generate"
  generate(options_for(ARGV))
when "verify"
  verify(options_for(ARGV))
when "installation-lock"
  generate_installation_lock(options_for(ARGV))
when "bundle-manifest"
  generate_bundle_manifest(options_for(ARGV))
when "bundle-plan"
  puts JSON.generate(capability_bundle_plan(root, options_for(ARGV)))
when "capability-index"
  generate_capability_index(options_for(ARGV))
when "selection"
  options = options_for(ARGV)
  services, workers, tools = load_release_inventories(root)
  puts JSON.generate(capability_package_selection(root, required_option(options, :package_set), services, workers, tools))
when "external-binary-names"
  options = options_for(ARGV)
  services, workers, tools = load_release_inventories(root)
  selection = capability_package_selection(root, required_option(options, :package_set), services, workers, tools)
  puts external_binary_filenames(selection.fetch(:external_binaries), required_option(options, :target))
when "service-rows"
  options = options_for(ARGV)
  print_service_rows(root, options[:package_set])
when "worker-rows"
  options = options_for(ARGV)
  print_worker_rows(root, options[:package_set])
when "tool-rows"
  print_tool_rows(root, options_for(ARGV))
when "schema-version"
  fail_with("schema-version does not accept options") unless ARGV.empty?
  puts release_manifest_schema_version(root)
else
  fail_with("usage: release_manifest.rb generate|verify|installation-lock|bundle-plan|bundle-manifest|capability-index [options] | service-rows | worker-rows | tool-rows | schema-version")
end
