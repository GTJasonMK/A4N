#!/usr/bin/env ruby

require "json"
require "open3"
require "optparse"
require "tmpdir"
require_relative "../lib/release-tools"

options = {}
OptionParser.new do |parser|
  parser.banner = "Usage: check-updater-release.rb --assets DIR --manifest FILE --version VERSION --tag TAG --repository OWNER/REPO --tauri-config FILE"
  parser.on("--assets DIR") { |value| options[:assets] = value }
  parser.on("--manifest FILE") { |value| options[:manifest] = value }
  parser.on("--version VERSION") { |value| options[:version] = value }
  parser.on("--tag TAG") { |value| options[:tag] = value }
  parser.on("--repository OWNER/REPO") { |value| options[:repository] = value }
  parser.on("--tauri-config FILE") { |value| options[:tauri_config] = value }
end.parse!

missing = %i[assets manifest version tag repository tauri_config].reject { |key| options[key] }
abort "missing options: #{missing.join(", ")}" unless missing.empty?
manifest = JSON.parse(File.read(options.fetch(:manifest)))
abort "release manifest version mismatch" unless manifest["version"] == options[:version]
abort "release manifest has no data_migrations array" unless manifest["data_migrations"].is_a?(Array)
abort "release manifest platform targets are invalid" unless manifest["platforms"]&.keys&.sort == UPDATER_ASSET_PATTERNS.keys.sort

config = JSON.parse(File.read(options.fetch(:tauri_config)))
encoded_public_key = config.dig("plugins", "updater", "pubkey")
abort "Tauri updater public key is missing" unless encoded_public_key.is_a?(String) && !encoded_public_key.empty?
public_key = encoded_public_key.strip.unpack1("m0")

def verify_tauri_signature(asset_path, encoded_signature, public_key_path, version)
  signature = encoded_signature.unpack1("m0")
  signature_path = File.join(File.dirname(public_key_path), "asset.minisig")
  File.binwrite(signature_path, signature)
  _stdout, stderr, status = Open3.capture3(
    "minisign", "-V", "-H", "-q", "-p", public_key_path, "-m", asset_path, "-x", signature_path
  )
  abort "signature verification failed for #{File.basename(asset_path)}: #{stderr.strip}" unless status.success?
  comment = signature.lines(chomp: true)[2].to_s.delete_prefix("trusted comment: ")
  signed_version = comment.split("\t").find { |field| field.start_with?("version:") }
  abort "signature version mismatch for #{File.basename(asset_path)}" unless signed_version == "version:#{version}"
end

assets = options.fetch(:assets)
Dir.mktmpdir("a4n-updater-key") do |directory|
  public_key_path = File.join(directory, "updater.pub")
  File.binwrite(public_key_path, public_key)
  UPDATER_ASSET_PATTERNS.each do |target, pattern|
    platform = manifest.fetch("platforms").fetch(target)
    asset_path = core_release_asset(assets, pattern)
    asset_name = File.basename(asset_path)
    expected_url = "https://github.com/#{options[:repository]}/releases/download/#{options[:tag]}/#{asset_name}"
    abort "updater URL mismatch for #{target}" unless platform["url"] == expected_url
    signature_path = "#{asset_path}.sig"
    abort "missing updater signature: #{File.basename(signature_path)}" unless File.file?(signature_path)
    signature = File.read(signature_path).strip
    abort "signature differs from latest.json for #{target}" unless signature == platform["signature"]
    verify_tauri_signature(asset_path, signature, public_key_path, options[:version])
  end

  offline = OFFLINE_INSTALLER_EXTENSIONS.map do |extension|
    installers = release_asset_paths(assets, "*-offline.#{extension}")
    abort "expected one offline .#{extension} installer, found #{installers.length}" unless installers.length == 1
    installers.first
  end
  [core_release_asset(assets, "*.dmg"), *offline].each do |asset_path|
    signature_path = "#{asset_path}.sig"
    abort "missing installer signature: #{File.basename(signature_path)}" unless File.file?(signature_path)
    verify_tauri_signature(asset_path, File.read(signature_path).strip, public_key_path, options[:version])
  end
end

puts "updater manifest assets and signatures verified"
