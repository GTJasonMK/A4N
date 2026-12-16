UPDATER_ASSET_PATTERNS = {
  "windows-x86_64-msi" => "*.msi",
  "darwin-aarch64-app" => "*.app.tar.gz",
  "linux-x86_64-deb" => "*.deb",
  "linux-x86_64-rpm" => "*.rpm"
}.freeze
OFFLINE_INSTALLER_EXTENSIONS = %w[deb rpm msi dmg].freeze

def release_tools_for_processes(host_tools, services, workers)
  host_tools + (services + workers).map do |role|
    binary = role.fetch("binary")
    { "package" => binary, "binary" => binary }
  end
end

def release_asset_paths(root, pattern)
  Dir.glob(File.join(root, "**", pattern)).select { |path| File.file?(path) }
end

def offline_installer?(path)
  OFFLINE_INSTALLER_EXTENSIONS.any? { |extension| path.end_with?("-offline.#{extension}") }
end

def core_release_asset(root, pattern)
  matches = release_asset_paths(root, pattern).reject { |path| offline_installer?(path) }
  abort "expected one Core #{pattern} asset, found #{matches.length}" unless matches.length == 1
  matches.first
end
