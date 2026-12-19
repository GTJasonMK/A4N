#!/usr/bin/env ruby

require "digest"
require "json"
require "open3"
require "optparse"
require "pathname"
require "rbconfig"
require_relative "../lib/release-tools"

SCHEMA_VERSION = 1
CLOUD_RUNTIME_LAYOUT_VERSION = 1
IGNORED_DEPLOY_PATHS = [
  %r{\A\.github/},
  %r{\A\.codex/},
  %r{\A\.gitignore\z},
  %r{\A\.deploy\.env\z},
  %r{\Ascripts/deploy/deploy-cloud\.env\z},
  %r{\Ascripts/deploy/},
  %r{\Ascripts/dev/},
  %r{\Ascripts/lib/},
  %r{\Ascripts/tests/},
  %r{\Adocs/},
  %r{\Afrontend/e2e/},
  %r{\A[^/]+\.md\z},
  %r{\Atarget/},
  %r{\Afrontend/(?:node_modules|dist|\.vite|\.tauri)/},
].freeze
FINGERPRINT_PATHS = [
  %r{\Arust-toolchain\.toml\z},
  %r{\ACargo\.toml\z},
  %r{\ACargo\.lock\z},
  %r{\Acrates/},
  %r{\Afrontend/src/},
  %r{\Afrontend/package(?:-lock)?\.json\z},
  %r{\Aprompts/},
  %r{\Atools/onnxruntime/},
  %r{\Atools/qdrant/},
].freeze
FULL_CHANGE_PACKAGES = %w[
  a4n-migration
  a4n-process-catalog
  a4n-server
].freeze
FULL_CHANGE_CRATES = %w[
  a4n-service-protocol
  a4n-worker-contract
].freeze

def fail_with(message)
  warn "deploy-plan: #{message}"
  exit 1
end

def options_for(argv)
  options = {}
  parser = OptionParser.new do |opts|
    opts.on("--root PATH", String) { |value| options[:root] = value }
    opts.on("--metadata PATH", String) { |value| options[:metadata] = value }
    opts.on("--build-cache PATH", String) { |value| options[:build_cache] = value }
    opts.on("--state PATH", String) { |value| options[:state] = value }
    opts.on("--plan PATH", String) { |value| options[:plan] = value }
    opts.on("--manifest PATH", String) { |value| options[:manifest] = value }
    opts.on("--release-id VALUE", String) { |value| options[:release_id] = value }
    opts.on("--output PATH", String) { |value| options[:output] = value }
    opts.on("--mode MODE", String) { |value| options[:mode] = value }
    opts.on("--package-set IDS", String) { |value| options[:package_set] = value }
    opts.on("--target TARGET", String) { |value| options[:target] = value }
    opts.on("--builder IMAGE", String) { |value| options[:builder] = value }
    opts.on("--cargo-offline VALUE", String) { |value| options[:cargo_offline] = value }
    opts.on("--status STATUS", String) { |value| options[:status] = value }
    opts.on("--exit-status VALUE", Integer) { |value| options[:exit_status] = value }
    opts.on("--deployment-id ID", String) { |value| options[:deployment_id] = value }
    opts.on("--started-at VALUE", String) { |value| options[:started_at] = value }
    opts.on("--finished-at VALUE", String) { |value| options[:finished_at] = value }
    opts.on("--elapsed-seconds VALUE", Integer) { |value| options[:elapsed_seconds] = value }
    opts.on("--build-elapsed-seconds VALUE", Integer) { |value| options[:build_elapsed_seconds] = value }
    opts.on("--package-sha256 VALUE", String) { |value| options[:package_sha256] = value }
    opts.on("--package-size VALUE", String) { |value| options[:package_size] = value }
    opts.on("--package-created-at VALUE", String) { |value| options[:package_created_at] = value }
    opts.on("--remote VALUE", String) { |value| options[:remote] = value }
    opts.on("--remote-dir VALUE", String) { |value| options[:remote_dir] = value }
    opts.on("--service VALUE", String) { |value| options[:service] = value }
    opts.on("--public-app-url VALUE", String) { |value| options[:public_app_url] = value }
    opts.on("--public-base-path VALUE", String) { |value| options[:public_base_path] = value }
    opts.on("--api-base-url VALUE", String) { |value| options[:api_base_url] = value }
  end
  parser.parse!(argv)
  options
rescue OptionParser::ParseError => error
  fail_with(error.message)
end

def required_option(options, key)
  value = options[key]
  fail_with("--#{key.to_s.tr("_", "-")} is required") unless value.is_a?(String) && !value.empty?
  value
end

def read_json(path, default = nil)
  return default unless path && File.file?(path)

  JSON.parse(File.read(path))
rescue JSON::ParserError => error
  fail_with("invalid JSON #{path}: #{error.message}")
end

def write_json(path, value)
  output = Pathname(path)
  output.dirname.mkpath
  temporary = Pathname("#{path}.tmp.#{$$}")
  File.write(temporary, JSON.pretty_generate(value) + "\n")
  File.rename(temporary, output)
end

def run_git(root, *args)
  stdout, stderr, status = Open3.capture3("git", "-C", root.to_s, *args)
  fail_with("git #{args.join(" ")} failed: #{stderr.strip}") unless status.success?

  stdout
end

def normalize_path(path)
  path.to_s.tr("\\", "/").sub(%r{\A\./}, "")
end

def ignored_deploy_path?(path)
  IGNORED_DEPLOY_PATHS.any? { |pattern| pattern.match?(path) }
end

def fingerprint_path?(path)
  FINGERPRINT_PATHS.any? { |pattern| pattern.match?(path) } && !ignored_deploy_path?(path)
end

def file_digest(path)
  Digest::SHA256.file(path).hexdigest
end

def source_files(root)
  run_git(root, "ls-files", "-co", "--exclude-standard", "-z")
    .split("\0")
    .reject { |path| ignored_deploy_path?(path) }
    .select { |path| File.file?(root.join(path)) }
    .uniq.sort
    .to_h { |path| [path, file_digest(root.join(path))] }
end

def deployed_source_files(state)
  return nil unless state.key?("source_files")

  files = state["source_files"]
  valid = files.is_a?(Hash) && files.all? do |path, digest|
    path.is_a?(String) && !path.empty? && !path.include?("\0") &&
      !path.split("/", -1).any? { |part| ["", ".", ".."].include?(part) } &&
      digest.is_a?(String) && digest.match?(/\A[0-9a-f]{64}\z/)
  end
  fail_with("invalid source snapshot in deployment state") unless valid
  files
end

def fingerprint(files)
  digest = Digest::SHA256.new
  files.sort.each do |path, hash|
    digest.update(path)
    digest.update("\0")
    digest.update(hash)
    digest.update("\n")
  end
  digest.hexdigest
end

def package_roots(root, metadata)
  metadata.fetch("packages").filter_map do |package|
    directory = Pathname(package.fetch("manifest_path")).expand_path.dirname
    [package.fetch("name"), directory] if directory.relative_path_from(root).to_s.start_with?("crates/")
  end.to_h
end

def release_dependents(root, packages, changed, offline)
  return [] if changed.empty?

  groups, error, status = Open3.capture3(
    "bash", "-euc", 'source scripts/lib/common.sh; release_build_group_rows false "$@"',
    "release-groups", *packages, chdir: root.to_s,
  )
  fail_with("cannot group release packages: #{error.strip}") unless status.success?
  groups.lines.map(&:split).group_by(&:first).values.flat_map do |rows|
    group = rows.map(&:last)
    args = %w[tree --locked --edges normal,build --prefix depth --color never --target x86_64-unknown-linux-gnu]
    args << "--offline" if offline
    group.each { |package| args.concat(["-p", package]) }
    tree, error, status = Open3.capture3("cargo", *args, chdir: root.to_s)
    fail_with("cannot resolve release dependency graph: #{error.strip}") unless status.success?

    reverse = Hash.new { |hash, key| hash[key] = [] }
    parents = []
    tree.each_line do |line|
      next if line.strip.empty?

      match = line.match(/\A(\d+)([a-zA-Z0-9_-]+) /)
      fail_with("unexpected cargo tree row: #{line.strip}") unless match
      depth = Integer(match[1])
      name = match[2]
      reverse[name] << parents.fetch(depth - 1) if depth.positive?
      parents[depth] = name
    end
    affected_packages(changed, reverse) & group
  end.uniq.sort
end

def package_for_path(root, package_roots, path)
  absolute = root.join(path).expand_path
  package_roots
    .select { |_name, package_root| absolute.to_s.start_with?("#{package_root}/") }
    .max_by { |_name, package_root| package_root.to_s.length }
    &.first
end

def affected_packages(changed_package_names, reverse)
  affected = changed_package_names.to_h { |name| [name, true] }
  queue = changed_package_names.dup
  until queue.empty?
    current = queue.shift
    reverse.fetch(current, []).each do |dependent|
      next if affected[dependent]

      affected[dependent] = true
      queue << dependent
    end
  end
  affected.keys.sort
end

def catalog(root)
  workers = read_json(root.join("crates/process/a4n-process-catalog/worker-catalog.json"), [])
  services = read_json(root.join("crates/process/a4n-process-catalog/service-catalog.json"), [])
  tools = read_json(root.join("crates/process/a4n-process-catalog/release-tools.json"), [])
  [workers, services, release_tools_for_processes(tools, services, workers)]
end

def release_selection(root, package_set)
  output, error, status = Open3.capture3(RbConfig.ruby, root.join("scripts/release_manifest.rb").to_s,
                                        "selection", "--package-set", package_set)
  fail_with(error.strip) unless status.success?
  JSON.parse(output)
end

def deployed_packages(root, state)
  manifest = state["release_manifest"]
  ids = manifest ? manifest["capability_packages"] : state["capability_packages"]
  if manifest && !manifest.key?("capability_packages")
    # Before capability selection, the cloud script always deployed the full process inventory.
    runtimes = manifest.fetch("runtime_files").map { |entry| entry.fetch("name") }
    catalog = read_json(root.join("crates/process/a4n-capability-catalog/capability-package-catalog.json"))
    return catalog.fetch("packages").filter_map do |entry|
      entry.fetch("id") if (entry.fetch("external_binaries", []) - runtimes).empty?
    end
  end
  return nil if ids.nil? && !manifest

  unless ids.is_a?(Array) && !ids.empty? && ids.uniq == ids &&
         ids.all? { |id| id.is_a?(String) && id.match?(/\A[a-z0-9][a-z0-9-]*\z/) }
    fail_with("invalid capability package selection in the remote release manifest")
  end
  ids
end

def artifact_inventory(root, selection)
  workers, services, tools = catalog(root)
  artifacts = Hash.new { |hash, key| hash[key] = [] }
  roles = {}
  tool_binaries = tools.map { |entry| entry.fetch("binary") }.to_h { |binary| [binary, true] }
  launchers = (workers + services).map { |entry| entry.fetch("binary") }.uniq
  missing_launchers = launchers.reject { |launcher| tool_binaries[launcher] }
  fail_with("component catalog references unreleased launchers: #{missing_launchers.join(", ")}") unless missing_launchers.empty?
  tools.each do |entry|
    package = entry.fetch("package")
    next if package == "a4n-server"

    binary = entry.fetch("binary")
    next unless selection.fetch("tools").include?(binary)
    artifacts[package] << "bin/#{binary}"
    roles[package] = if workers.any? { |entry| entry.fetch("binary") == binary }
                      "stateful_worker"
                    elsif services.any? { |entry| entry.fetch("binary") == binary }
                      "capability_sidecar"
                    else
                      "tool"
                    end
  end
  artifacts["a4n-server"] << "bin/a4n-server"
  roles["a4n-server"] = "host"
  roles["a4n-control"] = "host_child" if artifacts.key?("a4n-control")
  roles["a4n-edge"] = "host_child" if artifacts.key?("a4n-edge")
  artifacts.each_value(&:uniq!)
  [artifacts, roles]
end

def package_fingerprints(root, package_roots, package_names, files)
  package_names.to_h do |name|
    package_root = package_roots[name]
    next [name, nil] unless package_root

    prefix = "#{normalize_path(package_root.relative_path_from(root))}/"
    inputs = files.select { |path, _hash| path.start_with?(prefix) || path == "Cargo.lock" }
    [name, fingerprint(inputs)]
  end
end

def release_file_hashes(manifest)
  %w[binaries tools runtime_files].flat_map { |field| manifest.fetch(field) }
    .each_with_object({}) do |entry, hashes|
      path = entry.fetch("path")
      hash = entry.fetch("sha256")
      unless path.is_a?(String) && path.match?(%r{\Abin/(?:services/)?[a-zA-Z0-9][a-zA-Z0-9._-]*\z}) &&
             hash.is_a?(String) && hash.match?(/\A[0-9a-f]{64}\z/)
        fail_with("invalid release file entry")
      end
      fail_with("inconsistent release hashes for #{path}") if hashes.fetch(path, hash) != hash
      hashes[path] = hash
    end
end

def reusable_build_cache?(directory, manifest, release_paths, replacing)
  hashes = release_file_hashes(manifest)
  runtime_paths = manifest.fetch("runtime_files").map { |entry| entry.fetch("path") }
  ((release_paths + runtime_paths) - replacing).all? do |path|
    expected = hashes[path]
    file = File.join(directory, path)
    expected && File.file?(file) && file_digest(file) == expected
  end
end

def plan(options)
  root = Pathname(required_option(options, :root)).expand_path
  metadata = read_json(required_option(options, :metadata))
  state = read_json(options[:state], {}) || {}
  requested_mode = options.fetch(:mode, "auto")
  fail_with("unsupported mode: #{requested_mode}") unless %w[auto full].include?(requested_mode)

  previous_packages = deployed_packages(root, state)
  selection = release_selection(root, options[:package_set] || previous_packages&.join(",") || "core")
  core = release_selection(root, "core")
  package_ids = selection.fetch("packages")
  services = selection.fetch("services")
  external = selection.fetch("external_binaries")
  full_payloads = ["static"]
  full_payloads << "prompts" if services.include?("prompt")
  full_payloads << "onnxruntime" if services.include?("embedding-local")
  full_payloads << "external-binaries" unless external.empty?

  files = source_files(root)
  deployed_files = deployed_source_files(state)
  # Git HEAD alone cannot describe a release built from uncommitted input.
  changed = (files.keys | (deployed_files || {}).keys)
    .select { |path| files[path] != deployed_files&.[](path) }.sort
  relevant_changed = changed.reject { |path| ignored_deploy_path?(path) }
  relevant_changed = relevant_changed.reject do |path|
    (path.start_with?("prompts/") && !full_payloads.include?("prompts")) ||
      (path.start_with?("tools/onnxruntime/") && !full_payloads.include?("onnxruntime")) ||
      (path.start_with?("tools/qdrant/") && !external.include?("qdrant"))
  end
  unknown = relevant_changed.reject { |path| fingerprint_path?(path) }
  package_roots = package_roots(root, metadata)
  changed_packages = relevant_changed.filter_map { |path| package_for_path(root, package_roots, path) }.uniq.sort
  artifacts, roles = artifact_inventory(root, selection)
  _, core_roles = artifact_inventory(root, core)
  core_workers = core_roles.filter_map { |package, role| package if role == "stateful_worker" }
  all_packages = artifacts.keys.sort
  release_paths = artifacts.values.flatten.uniq.sort
  full_reason = nil

  if requested_mode == "full"
    full_reason = "forced"
  elsif state["release_id"].to_s.empty?
    full_reason = "remote deployment state is missing"
  elsif options[:public_app_url] && state["public_app_url"] && state["public_app_url"] != options[:public_app_url]
    full_reason = "public app URL changed"
  elsif options[:public_base_path] && state["public_base_path"] && state["public_base_path"] != options[:public_base_path]
    full_reason = "public base path changed"
  elsif options[:api_base_url] && state["api_base_url"] && state["api_base_url"] != options[:api_base_url]
    full_reason = "API base URL changed"
  elsif options[:target] && state["target"] && state["target"] != options[:target]
    full_reason = "target platform changed"
  elsif options[:builder] && state["builder_image"] && state["builder_image"] != options[:builder]
    full_reason = "builder image changed"
  elsif state.key?("cargo_offline") && state["cargo_offline"] != (options[:cargo_offline] == "true")
    full_reason = "Cargo offline mode changed"
  elsif deployed_files.nil?
    full_reason = "remote deployment source snapshot is missing"
  elsif state.key?("installed_release_id") && state["installed_release_id"] != state["release_id"]
    full_reason = "active release does not match deployment state"
  elsif state["release_manifest"] && !state.fetch("release_manifest").key?("capability_packages")
    full_reason = "legacy cloud release has no capability package selection"
  elsif previous_packages&.sort != package_ids.sort
    full_reason = "capability package selection changed"
  elsif state["runtime_layout_version"] != CLOUD_RUNTIME_LAYOUT_VERSION
    full_reason = "cloud Rust runtime layout changed"
  elsif !unknown.empty?
    full_reason = "unclassified deployment paths: #{unknown.join(", ")}"
  elsif relevant_changed.any? { |path| path == "Cargo.toml" || path == "Cargo.lock" }
    full_reason = "workspace Cargo metadata changed"
  elsif relevant_changed.include?("rust-toolchain.toml")
    full_reason = "Rust toolchain changed"
  elsif changed_packages.any? { |name| FULL_CHANGE_PACKAGES.include?(name) || FULL_CHANGE_CRATES.include?(name) }
    full_reason = "a full-restart package or protocol changed"
  elsif relevant_changed.any? { |path| path.start_with?("prompts/", "tools/onnxruntime/", "tools/qdrant/") }
    full_reason = "selected runtime resource changed"
  end

  affected = full_reason ? all_packages : release_dependents(root, all_packages, changed_packages, options[:cargo_offline] == "true")
  selected_packages = affected
  # Resolve the shared database with the same Core worker set on every build.
  refresh_database = (selected_packages & core_workers).any?
  selected_packages = (selected_packages | core_workers).sort if refresh_database
  artifact_paths = selected_packages.flat_map { |name| artifacts.fetch(name) }
  payloads = relevant_changed.any? { |path| path.start_with?("frontend/") } ? ["static"] : []
  mode = selected_packages.empty? && payloads.empty? ? "noop" : "delta"
  runtime_paths = refresh_database ? ["bin/services/liba4n_db.so"] : []
  if !full_reason && mode == "delta" && options[:build_cache] &&
     (!state["release_manifest"] ||
      !reusable_build_cache?(options[:build_cache], state.fetch("release_manifest"), release_paths, artifact_paths + runtime_paths))
    full_reason = "local build cache does not match the active release"
  end
  if full_reason
    mode = "full"
    selected_packages = all_packages
    artifact_paths = release_paths
    payloads = full_payloads
  end

  component_fingerprints = package_fingerprints(root, package_roots, all_packages, files)
  components = selected_packages.map do |package|
    {
      "package" => package,
      "role" => roles.fetch(package),
      "restart" => %w[stateful_worker capability_sidecar host_child].include?(roles.fetch(package)) ? "component" : "full",
      "paths" => artifacts.fetch(package),
      "fingerprint" => component_fingerprints[package],
    }
  end

  {
    "schema_version" => SCHEMA_VERSION,
    "runtime_layout_version" => CLOUD_RUNTIME_LAYOUT_VERSION,
    "mode" => mode,
    "fallback_reason" => full_reason,
    "branch" => run_git(root, "branch", "--show-current").strip,
    "head_commit" => run_git(root, "rev-parse", "HEAD").strip,
    "dirty" => !run_git(root, "status", "--porcelain", "-z").empty?,
    "source_files" => files,
    "worktree_fingerprint" => fingerprint(files.select { |path, _hash| fingerprint_path?(path) }),
    "changed_paths" => changed,
    "changed_packages" => changed_packages,
    "affected_packages" => affected,
    "build_packages" => selected_packages,
    "artifact_paths" => artifact_paths.uniq.sort,
    "release_paths" => release_paths,
    "replaceable_runtime_paths" => runtime_paths,
    "capability_packages" => package_ids,
    "required_processes" => ["host"] + core.fetch("services") + core.fetch("workers"),
    "release_payloads" => full_payloads,
    "payloads" => payloads,
    "components" => components,
    "component_fingerprints" => component_fingerprints,
    "base_release_id" => state["release_id"],
    "base_state_present" => !state.empty?,
    "target" => options[:target],
    "builder_image" => options[:builder],
    "cargo_offline" => options[:cargo_offline] == "true",
    "public_app_url" => options[:public_app_url],
    "public_base_path" => options[:public_base_path],
    "api_base_url" => options[:api_base_url],
  }
end

def manifest_release_id(path)
  return nil unless path && File.file?(path)

  Digest::SHA256.file(path).hexdigest
end

def record(options)
  plan = read_json(options[:plan], {}) || {}
  manifest = options[:manifest]
  result = plan.merge(
    "record_schema_version" => SCHEMA_VERSION,
    "deployment_id" => options[:deployment_id],
    "status" => options[:status],
    "exit_status" => options[:exit_status],
    "started_at" => options[:started_at],
    "finished_at" => options[:finished_at],
    "elapsed_seconds" => options[:elapsed_seconds],
    "build_elapsed_seconds" => options[:build_elapsed_seconds],
    "package_sha256" => options[:package_sha256],
    "package_size" => options[:package_size],
    "package_created_at" => options[:package_created_at],
    "remote" => options[:remote],
    "remote_dir" => options[:remote_dir],
    "service" => options[:service],
    "public_app_url" => options[:public_app_url],
    "public_base_path" => options[:public_base_path],
    "api_base_url" => options[:api_base_url],
    "release_id" => options[:release_id] || manifest_release_id(manifest),
  )
  write_json(required_option(options, :output), result)
end

def delta_manifest(options)
  plan = read_json(required_option(options, :plan))
  state = read_json(required_option(options, :state))
  fail_with("delta plan does not match the active release") unless state.fetch("release_id") == plan.fetch("base_release_id")
  manifest = required_option(options, :manifest)
  target_release_id = manifest_release_id(manifest)
  fail_with("manifest is missing") unless target_release_id
  previous = release_file_hashes(state.fetch("release_manifest"))
  current = release_file_hashes(read_json(manifest))
  fail_with("delta release paths changed; use a full deployment") unless previous.keys.sort == current.keys.sort
  changed = current.keys.select { |path| previous[path] != current[path] }.sort
  unexpected = changed - plan.fetch("artifact_paths") - plan.fetch("replaceable_runtime_paths")
  unless unexpected.empty?
    fail_with("local artifacts changed outside the delta plan; rebuild the full release: #{unexpected.join(", ")}")
  end
  files = changed.map { |path| { "path" => path, "kind" => "file" } }
  files.concat(plan.fetch("payloads").filter_map do |payload|
    next unless payload == "static"

    { "path" => payload, "kind" => "directory" }
  end)
  {
    "schema_version" => SCHEMA_VERSION,
    "mode" => "delta",
    "base_release_id" => plan["base_release_id"],
    "target_release_id" => target_release_id,
    "files" => files,
  }.tap { |value| write_json(required_option(options, :output), value) }
end

def emit(options)
  plan = read_json(required_option(options, :plan))
  case required_option(options, :output)
  when "build-packages"
    puts plan.fetch("build_packages")
  when "artifact-paths"
    puts plan.fetch("artifact_paths")
  when "release-paths"
    puts plan.fetch("release_paths")
  when "package-set"
    puts plan.fetch("capability_packages").join(",")
  when "required-processes"
    puts plan.fetch("required_processes")
  when "release-payloads"
    puts plan.fetch("release_payloads")
  when "payloads"
    puts plan.fetch("payloads")
  when "mode"
    puts plan.fetch("mode")
  when "fallback-reason"
    puts plan["fallback_reason"].to_s
  else
    fail_with("unknown emit value")
  end
end

command = ARGV.shift
options = options_for(ARGV)
case command
when "plan"
  write_json(required_option(options, :output), plan(options))
when "record"
  record(options)
when "delta"
  delta_manifest(options)
when "emit"
  emit(options)
else
  fail_with("usage: deploy-plan.rb plan|record|delta|emit [options]")
end
