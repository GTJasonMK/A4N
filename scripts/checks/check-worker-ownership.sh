#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
cd "$PROJECT_ROOT"
release_tools="$(ruby scripts/release_manifest.rb tool-rows)"

ruby -rjson -e '
  workers = JSON.parse(File.read("crates/process/a4n-process-catalog/worker-catalog.json"))
  package_catalog = JSON.parse(File.read("crates/process/a4n-capability-catalog/capability-package-catalog.json"))
  packages = package_catalog.fetch("packages")
  abort "worker catalog must not be empty" unless workers.is_a?(Array) && !workers.empty?
  release_packages = ARGV.fetch(0).lines.to_h { |tool| [tool.split("\t", 2).first, true] }
  package_ids = packages.to_h { |package| [package.fetch("id"), true] }
  service_owners = {}
  packages.each do |package|
    package.fetch("services").each do |service|
      abort "multiple package owners for service: #{service}" if service_owners.key?(service)
      service_owners[service] = package.fetch("id")
    end
  end
  service_names = JSON.parse(File.read("crates/process/a4n-process-catalog/service-catalog.json")).map { |service| service.fetch("name") }
  service_owners.each do |service, owner|
    abort "service owner references unknown service: #{service}" unless service_names.include?(service)
    package = packages.find { |candidate| candidate.fetch("id") == owner }
    abort "service owner references unknown package: #{owner}" unless package
    abort "service owner #{owner} does not declare #{service}" unless package.fetch("services").include?(service)
  end
  packages.each do |package|
    package.fetch("service_dependencies", []).each do |service|
      abort "#{package.fetch("id")} references unknown service: #{service}" unless service_names.include?(service)
    end
  end
  missing_service_owners = service_names - service_owners.keys
  abort "service catalog omits package owners: #{missing_service_owners.join(", ")}" unless missing_service_owners.empty?
  package_worker_owners = {}
  packages.each do |package|
    package.fetch("dependencies").each do |dependency|
      abort "#{package.fetch("id")} depends on unknown package: #{dependency}" unless package_ids[dependency]
    end
    package.fetch("workers").each do |worker|
      previous = package_worker_owners[worker]
      abort "#{worker} has multiple package owners: #{previous}, #{package.fetch("id")}" if previous
      package_worker_owners[worker] = package.fetch("id")
    end
  end
  worker_names = workers.map { |worker| worker.fetch("name") }
  unknown_package_workers = package_worker_owners.keys - worker_names
  missing_package_workers = worker_names - package_worker_owners.keys
  abort "package catalog references unknown workers: #{unknown_package_workers.join(", ")}" unless unknown_package_workers.empty?
  abort "package catalog omits workers: #{missing_package_workers.join(", ")}" unless missing_package_workers.empty?

  names = {}
  owners = {}
  workers.each do |worker|
    name = worker.fetch("name")
    abort "duplicate worker name: #{name}" if names.key?(name)
    names[name] = true
    abort "#{name} still declares data_scope" if worker.key?("data_scope")
    dependencies = worker.fetch("dependencies", [])
    abort "#{name}.dependencies contains duplicates" unless dependencies.uniq == dependencies
    dependencies.each do |dependency|
      abort "#{name} depends on unreleasable tool: #{dependency}" unless release_packages[dependency]
    end

    %w[read_scope write_scope append_scope].each do |field|
      scopes = field == "append_scope" ? worker.fetch(field, []) : worker.fetch(field)
      abort "#{name}.#{field} must be an array" unless scopes.is_a?(Array)
      abort "#{name}.#{field} contains invalid or duplicate scopes" unless
        scopes.all? { |scope| scope.is_a?(String) && scope.match?(/\A[a-z][a-z0-9_]*\z/) } &&
        scopes.uniq == scopes
    end

    worker.fetch("write_scope").each do |scope|
      previous = owners[scope]
      abort "#{scope} has multiple write owners: #{previous}, #{name}" if previous
      owners[scope] = name
    end
  end

  workers.each do |worker|
    worker.fetch("append_scope", []).each do |scope|
      name = worker.fetch("name")
      abort "#{name} appends to #{scope} without a write owner" unless owners.key?(scope)
      abort "#{name} already owns writes to #{scope}" if owners[scope] == name
    end
  end

  puts "Worker ownership catalog passed: #{workers.length} workers, #{owners.length} write scopes."
' "$release_tools"
