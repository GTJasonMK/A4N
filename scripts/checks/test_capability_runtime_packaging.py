import gzip
import hashlib
import io
import json
import lzma
import os
import shlex
import shutil
import struct
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HTTP_TOOLS = {"a4n", "a4n-server", "a4n-control", "a4n-edge"}


class CapabilityRuntimePackagingTest(unittest.TestCase):
    def run_script(self, *args, env=None):
        result = subprocess.run(args, cwd=ROOT, env=env, text=True, capture_output=True, timeout=30)
        self.assertEqual(result.returncode, 0, result.stderr)
        return result.stdout

    def bundle_config(self, *arguments):
        output = self.run_script("bash", "scripts/dev/build-tauri-bundle.sh", "--dry-run", *arguments)
        line = next(line for line in output.splitlines() if line.lstrip().startswith("cargo tauri "))
        command = shlex.split(line)
        return json.loads(command[command.index("--config") + 1])

    def test_bundle_runtime_resources_follow_selected_capabilities(self):
        for package_set, expected in [("core", False), ("novel", False), ("media", False),
                                      ("vector-rag", False), ("vector-rag,embedding-api", False),
                                      ("vector-rag,embedding-local", True), ("full", True)]:
            with self.subTest(package_set=package_set):
                bundle = self.bundle_config("--package-set", package_set)["bundle"]
                resources = bundle["resources"]
                self.assertEqual(any("onnxruntime" in path for path in resources), expected)
                selection = json.loads(self.run_script("ruby", "scripts/release_manifest.rb", "selection",
                                                       "--package-set", package_set))
                self.assertEqual(any(destination == "prompts" for destination in resources.values()),
                                 "prompt" in selection["services"])
                self.assertEqual("qdrant" in resources.values(), "qdrant" in selection["external_binaries"])
                self.assertEqual("licenses/qdrant.txt" in resources.values(), "qdrant" in selection["external_binaries"])
                actual = {Path(path).name for path in bundle["externalBin"]}
                self.assertEqual(actual, set(selection["tools"]) - HTTP_TOOLS)

    def test_local_server_tools_are_opt_in_for_desktop(self):
        native = self.bundle_config()["bundle"]["externalBin"]
        self.assertEqual(native, self.bundle_config("--package-set", "core")["bundle"]["externalBin"])
        with_http = self.bundle_config("--with-local-server")["bundle"]["externalBin"]
        self.assertEqual({Path(path).name for path in set(with_http) - set(native)}, HTTP_TOOLS)
        self.assertFalse(set(native) - set(with_http))

    def test_linux_x86_64_desktop_defaults_to_size_optimization(self):
        env = dict(os.environ)
        env.pop("CARGO_PROFILE_RELEASE_OPT_LEVEL", None)
        linux = "x86_64-unknown-linux-gnu"
        for target, flags, override, optimized in (
            (linux, (), None, True),
            (linux, ("--debug",), None, False),
            (linux, ("--bundle-only",), None, False),
            (linux, (), "3", False),
            ("aarch64-apple-darwin", (), None, False),
            ("x86_64-pc-windows-msvc", (), None, False),
        ):
            with self.subTest(target=target, flags=flags, override=override):
                output = self.run_script(
                    "bash", "scripts/dev/build-tauri-bundle.sh", "--dry-run", "--target", target, *flags,
                    env=env if override is None else dict(env, CARGO_PROFILE_RELEASE_OPT_LEVEL=override),
                )
                command = next(shlex.split(line) for line in output.splitlines()
                               if line.lstrip().startswith("cargo tauri "))
                self.assertEqual('profile.release.opt-level="z"' in command, optimized)

    def test_host_database_boundary_runs_with_an_empty_cargo_cache(self):
        with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="cargo-home-") as directory:
            env = dict(os.environ, CARGO_HOME=directory, CARGO_NET_OFFLINE="true")
            self.run_script("bash", "scripts/checks/check-host-no-business-db.sh", env=env)

    def test_linux_release_migrator_builds_with_the_database_workers(self):
        for layout, host_group in [("--native-desktop", False), ("--with-local-server", True)]:
            with self.subTest(layout=layout):
                output = self.run_script(
                    "bash", "scripts/dev/prepare-tauri-external-bin.sh", "--dry-run", "--release",
                    "--target", "x86_64-unknown-linux-gnu", "--package-set", "core", layout,
                )
                builds = [shlex.split(line) for line in output.splitlines()
                          if line.lstrip().startswith("cargo build ")]
                self.assertEqual(len(builds), 3 if host_group else 2)
                services = builds[-2]
                components = builds[-1]
                self.assertIn("a4n-export-service", services)
                self.assertNotIn("a4n-export-service", components)
                self.assertIn("a4n-migration/desktop-shared-runtime", components)
                self.assertIn("a4n-migration", components)
                self.assertIn("a4n-admin-worker", components)
                if host_group:
                    self.assertIn("a4n-server", builds[0])
                    self.assertNotIn("a4n-migration", builds[0])

    def test_full_release_limits_the_shared_rust_runtime_to_core_processes(self):
        output = self.run_script(
            "bash", "scripts/dev/prepare-tauri-external-bin.sh", "--dry-run", "--release",
            "--target", "x86_64-unknown-linux-gnu", "--package-set", "full", "--native-desktop",
        )
        builds = [shlex.split(line) for line in output.splitlines()
                  if line.lstrip().startswith("cargo build ")]
        roots = [{command[index + 1] for index, arg in enumerate(command) if arg == "-p"}
                 for command in builds]
        service_rows = self.run_script("ruby", "scripts/release_manifest.rb", "service-rows", "--package-set", "full")
        core_rows = self.run_script("ruby", "scripts/release_manifest.rb", "service-rows", "--package-set", "core")
        worker_rows = self.run_script("ruby", "scripts/release_manifest.rb", "worker-rows", "--package-set", "full")
        core_worker_rows = self.run_script("ruby", "scripts/release_manifest.rb", "worker-rows", "--package-set", "core")
        services = {row.split("\t")[1] for row in service_rows.splitlines()}
        core = {row.split("\t")[1] for row in core_rows.splitlines()}
        workers = {row.split("\t")[1] for row in worker_rows.splitlines()}
        core_workers = {row.split("\t")[1] for row in core_worker_rows.splitlines()}
        self.assertEqual(roots, [{"a4n-import-service"}, services - core - {"a4n-import-service"},
                                 workers - core_workers, core, core_workers | {"a4n-migration"}])
        self.assertEqual(['profile.release.lto="off"' in command for command in builds],
                         [False, False, False, True, True])
        self.assertEqual(['profile.release.opt-level="z"' in command for command in builds],
                         [True, True, True, False, False])

    def test_offline_bundle_attaches_only_the_capability_archive_directory_to_native_core(self):
        for target in ("x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc", "aarch64-apple-darwin"):
            with self.subTest(target=target):
                core = self.bundle_config("--target", target)["bundle"]
                offline = self.bundle_config("--target", target, "--bundle-only",
                                             "--offline-capabilities", "signed releases")["bundle"]
                self.assertEqual(offline["externalBin"], core["externalBin"])
                self.assertEqual(offline["resources"],
                                 {**core["resources"], str(ROOT / "signed releases"): "capabilities"})

    def test_linux_native_rpm_uses_xz_payload_compression(self):
        for arguments in ((), ("--bundle-only", "--offline-capabilities", "signed releases")):
            bundle = self.bundle_config("--target", "x86_64-unknown-linux-gnu", *arguments)["bundle"]
            self.assertEqual(bundle["linux"]["rpm"]["compression"], {"type": "xz", "level": 6})

    def test_linux_bundle_type_can_be_checked_and_reset_for_rebundling(self):
        marker = b"elf-prefix__TAURI_BUNDLE_TYPE_VAR_"
        command = ["python3", "scripts/lib/linux_tauri_bundle_type.py"]
        with tempfile.TemporaryDirectory() as directory:
            host = Path(directory) / "a4n-tauri"
            host.write_bytes(marker + b"RPM-rest-of-program")
            result = subprocess.run([*command, host, "--expect", "deb"], cwd=ROOT, capture_output=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(b"expected deb, found rpm", result.stderr)
            self.run_script(*command, host)
            self.assertEqual(host.read_bytes(), marker + b"UNK-rest-of-program")
            host.write_bytes(marker + b"DEB-rest-of-program")
            self.run_script(*command, host, "--expect", "deb")

    def test_linux_bundle_marker_is_distinct_from_compiled_format_literals(self):
        prefix = b"__TAURI_BUNDLE_TYPE_VAR_"
        comparisons = b"\0".join(prefix + kind for kind in (b"DEB", b"RPM", b"APP", b"MSI", b"NSS"))
        original = comparisons + b"\0" + prefix + b"UNK"
        command = ["python3", "scripts/lib/linux_tauri_bundle_type.py"]
        with tempfile.TemporaryDirectory() as directory:
            host = Path(directory) / "a4n-tauri"
            reference = Path(directory) / "unbundled"
            reference.write_bytes(original)
            host.write_bytes(original)
            offset = self.run_script(*command, host).strip()
            self.assertEqual(int(offset), len(comparisons) + 1)

            host.write_bytes(original.replace(prefix + b"UNK", prefix + b"DEB"))
            self.run_script(*command, host, "--expect", "deb", "--reference", reference)
            result = subprocess.run(
                [*command, host, "--expect", "rpm", "--reference", reference],
                cwd=ROOT, capture_output=True,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(b"expected rpm, found deb", result.stderr)
            self.run_script(*command, host, "--offset", offset)
            self.assertEqual(host.read_bytes(), original)

            host.write_bytes(original.replace(prefix + b"APP", prefix + b"DEB"))
            result = subprocess.run(
                [*command, host, "--expect", "deb", "--reference", reference],
                cwd=ROOT, capture_output=True,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(b"differs outside the bundle type marker", result.stderr)
            host.write_bytes(original + prefix + b"UNK")
            result = subprocess.run([*command, host], cwd=ROOT, capture_output=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(b"expected one unpatched Tauri bundle type marker", result.stderr)

    def test_bundle_uses_exact_target_runtime_names(self):
        for target, database, onnx in [
            ("x86_64-unknown-linux-gnu", "liba4n_db.so", "libonnxruntime.so.1"),
            ("x86_64-pc-windows-msvc", "a4n_db.dll", "onnxruntime.dll"),
            ("aarch64-apple-darwin", "liba4n_db.dylib", "libonnxruntime.dylib"),
        ]:
            with self.subTest(target=target):
                config = self.bundle_config("--target", target, "--package-set", "embedding-local")
                resources = {Path(path).name: destination for path, destination in config["bundle"]["resources"].items()}
                self.assertEqual(resources[database], database)
                self.assertEqual(resources[onnx], onnx)
                self.assertTrue(all(name == destination and "*" not in name for name, destination in resources.items()))

    def test_qdrant_resource_exists_only_when_independently_selected(self):
        for target, name in [("x86_64-unknown-linux-gnu", "qdrant"),
                             ("x86_64-pc-windows-msvc", "qdrant.exe"),
                             ("aarch64-apple-darwin", "qdrant")]:
            with self.subTest(target=target):
                external = self.bundle_config("--target", target, "--package-set", "vector-rag")["bundle"]
                self.assertNotIn(name, external["resources"].values())
                managed = self.bundle_config("--target", target, "--package-set", "vector-rag,qdrant-local")["bundle"]
                self.assertIn(name, managed["resources"].values())
                self.assertIn("licenses/qdrant.txt", managed["resources"].values())

    def test_no_build_sidecars_reuses_the_prepared_runtime_with_its_programs(self):
        target = "x86_64-unknown-linux-gnu"
        bundle = self.bundle_config("--target", target)["bundle"]
        with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="prepared-sidecars-") as directory:
            root = Path(directory)
            staged = root / "tauri-sidecars"
            staged.mkdir()
            for binary in bundle["externalBin"]:
                (staged / f"{Path(binary).name}-{target}").write_bytes(b"prepared executable")
            for file in bundle["resources"]:
                (staged / Path(file).name).write_bytes(b"runtime from the component build")
            raw = root / target / "release/deps/liba4n_db.so"
            raw.parent.mkdir(parents=True)
            raw.write_bytes(b"incompatible runtime from a later host build")
            host = raw.parent.parent / "a4n-tauri"
            host.write_bytes(b"__TAURI_BUNDLE_TYPE_VAR_RPM")
            cargo = root / "cargo"
            cargo.write_text("""#!/usr/bin/env bash
set -euo pipefail
[[ "$1 $2" == "tauri $A4N_TEST_TAURI_COMMAND" ]]
if [[ "$2" == bundle ]]; then
    rg -a -Fq __TAURI_BUNDLE_TYPE_VAR_UNK "$A4N_TEST_TAURI_MAIN"
    printf '__TAURI_BUNDLE_TYPE_VAR_DEB' > "$A4N_TEST_TAURI_MAIN"
fi
printf 'bundle invoked\\n'
""")
            cargo.chmod(0o755)
            env = dict(os.environ, CARGO_TARGET_DIR=str(root), A4N_TEST_TAURI_MAIN=str(host),
                       PATH=f"{root}{os.pathsep}{os.environ['PATH']}")
            for option, command in [("--no-build-sidecars", "build"), ("--bundle-only", "bundle")]:
                with self.subTest(option=option):
                    output = self.run_script("bash", "scripts/dev/build-tauri-bundle.sh", "--target", target,
                                             option, env={**env, "A4N_TEST_TAURI_COMMAND": command})
                    self.assertIn("bundle invoked", output)
                    self.assertEqual((staged / "liba4n_db.so").read_bytes(), b"runtime from the component build")
                    marker = b"UNK" if option == "--bundle-only" else b"RPM"
                    self.assertEqual(host.read_bytes(), b"__TAURI_BUNDLE_TYPE_VAR_" + marker)

    def test_worker_rows_follow_the_same_selection(self):
        for package_set in ["core", "vector-rag", "media", "full"]:
            with self.subTest(package_set=package_set):
                selection = json.loads(self.run_script("ruby", "scripts/release_manifest.rb", "selection",
                                                       "--package-set", package_set))
                rows = self.run_script("ruby", "scripts/release_manifest.rb", "worker-rows",
                                       "--package-set", package_set)
                self.assertEqual({row.split("\t")[0] for row in rows.splitlines()}, set(selection["workers"]))

    def test_portable_deploy_copies_prompts_only_for_the_prompt_capability(self):
        for package_set in ["core", "vector-rag", "ai-workflow", "full"]:
            with self.subTest(package_set=package_set):
                selection = json.loads(self.run_script("ruby", "scripts/release_manifest.rb", "selection",
                                                       "--package-set", package_set))
                output = self.run_script("bash", "scripts/deploy.sh", "--dry-run", "--no-build", "--package-set", package_set)
                self.assertEqual("  - prompts/" in output, "prompt" in selection["services"])

    def test_portable_deploy_builds_each_linkage_group_once(self):
        with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="portable-build-") as directory:
            root = Path(directory)
            cargo = root / "cargo"
            cargo.write_text("""#!/usr/bin/env bash
if [[ "$1" == --version ]]; then printf 'cargo fixture\\n'; exit; fi
{
    printf '%s\\t%s\\t' "$RUSTFLAGS" "${CARGO_ENCODED_RUSTFLAGS:-}"
    printf '%q ' "$@"
    printf '\\n'
} >> "$A4N_TEST_BUILD_CALLS"
if [[ " $* " == *" -p a4n-admin-worker "* ]]; then exit 73; fi
""")
            npm = root / "npm"
            npm.write_text("#!/usr/bin/env bash\nexit 0\n")
            for executable in (cargo, npm):
                executable.chmod(0o755)
            calls = root / "commands"
            env = dict(os.environ, CARGO_TARGET_DIR=str(root), RUSTFLAGS="-C debuginfo=0",
                       A4N_TEST_BUILD_CALLS=str(calls), PATH=f"{root}{os.pathsep}{os.environ['PATH']}")
            env.pop("CARGO_ENCODED_RUSTFLAGS", None)
            package_set = "core,ai-workflow,external-import"
            result = subprocess.run(["bash", "scripts/deploy.sh", "--target", "linux-x86_64",
                                     "--package-set", package_set],
                                    cwd=ROOT, env=env, text=True, capture_output=True, timeout=30)
            self.assertEqual(result.returncode, 73, result.stdout + result.stderr)
            host, imports, optional_services, optional_workers, core_services, core_workers = (
                line.split("\t", 2) for line in calls.read_text().splitlines()
            )
            for components in (host, imports, optional_services, optional_workers):
                self.assertEqual(components[:2], ["-C debuginfo=0", ""])
            for components in (imports, optional_services, optional_workers):
                self.assertIn('profile.release.opt-level="z"', shlex.split(components[2]))
            for components in (core_services, core_workers):
                self.assertEqual(components[1].split("\x1f"),
                                 ["-C", "debuginfo=0", "-C", "prefer-dynamic",
                                  f"--remap-path-prefix={ROOT}=/a4n"])

            def packages(command):
                arguments = shlex.split(command)
                return [arguments[index + 1] for index, word in enumerate(arguments) if word == "-p"]

            self.assertCountEqual(packages(host[2]), ["a4n-tauri", "a4n-cli", "a4n-server", "a4n-control",
                                                     "a4n-edge", "a4n-migration"])
            self.assertEqual(packages(imports[2]), ["a4n-import-service"])
            self.assertEqual(packages(core_services[2]), ["a4n-export-service"])
            self.assertCountEqual(packages(optional_services[2]), ["a4n-prompt-service", "a4n-llm-gateway"])
            core_rows = self.run_script("ruby", "scripts/release_manifest.rb", "worker-rows", "--package-set", "core")
            self.assertCountEqual(packages(core_workers[2]), [row.split("\t")[1] for row in core_rows.splitlines()])
            self.assertEqual(packages(optional_workers[2]), ["a4n-import-review-worker"])

    def test_core_prepare_dry_run_preserves_existing_vector_runtime(self):
        with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="runtime-dry-run-") as directory:
            root = Path(directory)
            external = root / "tauri-sidecars"
            external.mkdir()
            runtime = external / "libonnxruntime.so.1"
            runtime.write_bytes(b"existing vector runtime")
            env = dict(os.environ, CARGO_TARGET_DIR=str(root))
            output = self.run_script("bash", "scripts/dev/prepare-tauri-external-bin.sh", "--debug",
                                     "--dry-run", "--package-set", "core", env=env)
            self.assertIn("skip ONNX Runtime", output)
            self.assertEqual(runtime.read_bytes(), b"existing vector runtime")

    @unittest.skipUnless(shutil.which("dpkg-deb"), "dpkg-deb is required for Debian installer fixtures")
    def test_debian_recompression_preserves_control_data_and_permissions(self):
        with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="deb-compression-") as directory:
            root = Path(directory)
            package = root / "package"
            metadata = package / "DEBIAN"
            metadata.mkdir(parents=True)
            for relative in ["DEBIAN/postinst", "usr/bin/a4n-fixture"]:
                executable = package / relative
                executable.parent.mkdir(parents=True, exist_ok=True)
                executable.write_text("#!/bin/sh\nexit 0\n")
                executable.chmod(0o755)
            source = root / "original.deb"
            for architecture, flags, dictionary, use_x86 in [
                ("amd64", [], "64MiB", True),
                ("amd64", ["--full-offline"], "128MiB", True),
                ("arm64", ["--full-offline"], "128MiB", False),
            ]:
                with self.subTest(architecture=architecture, flags=flags):
                    (metadata / "control").write_text(
                        f"Package: a4n-fixture\nVersion: 1.0.0\nArchitecture: {architecture}\n"
                        "Maintainer: A4N tests <tests@example.invalid>\nDescription: compression fixture\n"
                    )
                    self.run_script("dpkg-deb", "--root-owner-group", "-Zgzip", "--build", str(package), str(source))
                    members = {
                        member: subprocess.check_output(["ar", "p", source, f"{member}.tar.gz"])
                        for member in ("control", "data")
                    }
                    result = root / "release.deb" if flags else source
                    self.run_script("bash", "scripts/dev/recompress-deb.sh", *flags, str(source), str(result))
                    for member, original in members.items():
                        compressed = subprocess.check_output(["ar", "p", result, f"{member}.tar.xz"])
                        self.assertEqual(gzip.decompress(original), lzma.decompress(compressed))
                        stream = root / f"{member}.tar.xz"
                        stream.write_bytes(compressed)
                        expected_dictionary = dictionary if member == "data" else "64MiB"
                        filters = self.run_script("xz", "-lvv", str(stream))
                        self.assertIn(f"dict={expected_dictionary}", filters)
                        self.assertEqual("--x86" in filters, use_x86 and member == "data")
                    self.assertEqual(self.run_script("dpkg-deb", "--field", str(result), "Architecture"), f"{architecture}\n")
                    unpacked = root / f"unpacked-{architecture}-{dictionary}"
                    self.run_script("dpkg-deb", "--raw-extract", str(result), str(unpacked))
                    self.assertEqual((unpacked / "DEBIAN/postinst").stat().st_mode & 0o777, 0o755)
                    self.assertEqual((unpacked / "usr/bin/a4n-fixture").stat().st_mode & 0o777, 0o755)

    def test_rpm_recompression_preserves_payload_and_recomputes_digests(self):
        magic = b"\x8e\xad\xe8\x01\0\0\0\0"
        lead = b"\xed\xab\xee\xdb" + bytes(92)
        raw_payload = (b"070701fixture\xe8\x09\0\0\0" * 4096) + b"TRAILER!!!"
        original_compressed = lzma.compress(raw_payload, preset=6)

        def digest(data):
            return hashlib.sha256(data).hexdigest().encode()

        def encode_header(fields):
            data = bytearray()
            entries = []
            for tag, kind, contents in fields:
                if kind == 4:
                    data.extend(bytes((-len(data)) % 4))
                entries.append(struct.pack(">IIII", tag, kind, len(data), 16 if kind == 7 else 1))
                data.extend(contents + (b"\0" if kind in (6, 8) else b""))
            return struct.pack(">8sII", magic, len(fields), len(data)) + b"".join(entries) + data

        def decode_header(stream):
            beginning = stream.tell()
            header_magic, count, data_size = struct.unpack(">8sII", stream.read(16))
            self.assertEqual(header_magic, magic)
            entries = [struct.unpack(">IIII", stream.read(16)) for _ in range(count)]
            data = stream.read(data_size)
            fields = {tag: data[offset:].split(b"\0", 1)[0]
                      for tag, kind, offset, _ in entries if kind in (6, 8)}
            return stream.getvalue()[beginning:stream.tell()], fields

        with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="rpm-compression-") as directory:
            root = Path(directory)
            source, result = root / "raw.rpm", root / "release.rpm"
            for arch, options, dictionary in [
                (b"x86_64", [], "64MiB"),
                (b"x86_64", ["--full-offline"], "96MiB"),
                (b"aarch64", ["--full-offline"], "96MiB"),
            ]:
                with self.subTest(arch=arch, options=options):
                    metadata = encode_header([
                        (1022, 6, arch), (1024, 6, b"exit 0"),
                        (1124, 6, b"cpio"), (1125, 6, b"xz"), (1126, 6, b"6"),
                        (5092, 8, digest(original_compressed)), (5093, 4, struct.pack(">I", 8)),
                        (5097, 8, b"0" * 64),
                    ])
                    signature = encode_header([(62, 7, bytes(16)), (273, 6, digest(metadata))])
                    envelope = lead + signature + bytes((-len(lead + signature)) % 8) + metadata
                    original = envelope + original_compressed
                    source.write_bytes(original)
                    self.run_script(sys.executable, "scripts/dev/recompress-rpm.py", *options, source, result)
                    with io.BytesIO(result.read_bytes()) as stream:
                        self.assertEqual(stream.read(len(lead)), lead)
                        _, new_signature = decode_header(stream)
                        stream.read((-stream.tell()) % 8)
                        new_metadata, fields = decode_header(stream)
                        compressed = stream.read()
                    self.assertEqual(lzma.decompress(compressed), raw_payload)
                    self.assertEqual(new_signature[273], digest(new_metadata))
                    self.assertEqual(fields[5092], digest(compressed))
                    self.assertEqual(fields[5097], digest(raw_payload))
                    self.assertEqual((fields[1022], fields[1024], fields[1126]), (arch, b"exit 0", b"9"))
                    xz = root / "contents.xz"
                    xz.write_bytes(compressed)
                    filters = self.run_script("xz", "-lvv", xz)
                    self.assertIn(f"dict={dictionary}", filters)
                    self.assertEqual("--x86" in filters, arch == b"x86_64")
                    self.assertEqual(source.read_bytes(), original)

                    output = result.read_bytes()
                    for damaged, message in [
                        (original.replace(b"exit 0", b"exit 1", 1), "RPM header digest mismatch"),
                        (original[:-1] + bytes([original[-1] ^ 1]), "RPM payload digest mismatch"),
                    ]:
                        source.write_bytes(damaged)
                        failure = subprocess.run([sys.executable, "scripts/dev/recompress-rpm.py", source, result],
                                                 cwd=ROOT, text=True, capture_output=True, timeout=30)
                        self.assertNotEqual(failure.returncode, 0)
                        self.assertIn(message, failure.stderr)
                        self.assertEqual(result.read_bytes(), output)

    @unittest.skipUnless(shutil.which("dpkg-deb"), "dpkg-deb is required for Debian installer fixtures")
    def test_debian_installer_requires_exact_selected_runtime_closure(self):
        for package_set, requires_onnx in [("core", False), ("vector-rag", False),
                                           ("vector-rag,embedding-api", False),
                                           ("vector-rag,embedding-local", True), ("full", True)]:
            with self.subTest(package_set=package_set), tempfile.TemporaryDirectory(
                dir=ROOT / "target", prefix="installer-runtime-"
            ) as directory:
                root = Path(directory)
                package = root / "package"
                control = package / "DEBIAN"
                control.mkdir(parents=True)
                (control / "control").write_text(
                    "Package: a4n-fixture\nVersion: 1.0.0\nArchitecture: amd64\n"
                    "Maintainer: A4N tests <tests@example.invalid>\nDescription: runtime closure fixture\n"
                )
                resources = package / "usr/lib/a4n"
                resources.mkdir(parents=True)
                selection = json.loads(self.run_script("ruby", "scripts/release_manifest.rb", "selection",
                                                       "--package-set", package_set))
                for binary in ["a4n-tauri", *(set(selection["tools"]) - HTTP_TOOLS)]:
                    path = resources / binary
                    shutil.copyfile(shutil.which("true"), path)
                    path.chmod(0o755)
                    if binary == "a4n-tauri":
                        with path.open("ab") as program:
                            program.write(b"__TAURI_BUNDLE_TYPE_VAR_DEB")
                for name in ["liba4n_db.so", "libstd-a4f.so"]:
                    (resources / name).write_bytes(b"fixture runtime\n")
                database = resources / "liba4n_db.so"
                if package_set == "core":
                    library_source = root / "database.c"
                    library_source.write_text("int a4n_fixture_query(void) { return 0; }\n")
                    self.run_script("cc", "-shared", "-fPIC", str(library_source), "-o", str(database))
                    worker_source = root / "worker.c"
                    worker_source.write_text(
                        "int a4n_fixture_query(void);\n"
                        "int main(void) { return a4n_fixture_query(); }\n"
                    )
                    self.run_script("cc", str(worker_source), "-L", str(resources), "-la4n_db",
                                    "-o", str(resources / "a4n-admin-worker"))
                for name in selection["external_binaries"]:
                    binary = resources / name
                    binary.write_bytes(b"fixture external executable\n")
                    binary.chmod(0o755)
                    (resources / f"{name}.txt").write_bytes(b"fixture license\n")
                prompt_registry = resources / "_registry.yaml"
                requires_prompts = "prompt" in selection["services"]
                if requires_prompts:
                    prompt_registry.write_bytes(b"fixture prompt registry\n")
                onnx = resources / "libonnxruntime.so.1"
                if requires_onnx:
                    onnx.write_bytes(b"fixture ONNX runtime\n")
                archive = root / "fixture.deb"

                def build():
                    self.run_script("dpkg-deb", "--build", str(package), str(archive))

                build()
                size_report = root / "size.json"
                env = dict(os.environ, A4N_INSTALLER_SIZE_REPORT=str(size_report))
                self.run_script("bash", "scripts/checks/check-linux-tauri-installer.sh", str(archive), package_set, env=env)
                self.assertEqual(json.loads(size_report.read_text())["archive"]["bytes"], archive.stat().st_size)
                if package_set == "core":
                    check = ["bash", "scripts/checks/check-linux-tauri-installer.sh", str(archive), package_set]
                    matching_database = database.read_bytes()
                    library_source.write_text("int a4n_fixture_query_old(void) { return 0; }\n")
                    self.run_script("cc", "-shared", "-fPIC", str(library_source), "-o", str(database))
                    build()
                    result = subprocess.run(check, cwd=ROOT, text=True, capture_output=True, timeout=30)
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn("a4n-admin-worker cannot load the staged runtime", result.stderr)
                    self.assertIn("undefined symbol: a4n_fixture_query", result.stderr)
                    database.write_bytes(matching_database)
                    for name in HTTP_TOOLS:
                        tool = resources / name
                        shutil.copyfile(shutil.which("true"), tool)
                        tool.chmod(0o755)
                    build()
                    result = subprocess.run(check, cwd=ROOT, text=True, capture_output=True, timeout=30)
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn("unselected tool", result.stderr)
                    self.run_script(*check, "--with-local-server")
                    for name in HTTP_TOOLS:
                        (resources / name).unlink()
                if requires_onnx:
                    onnx.unlink()
                else:
                    onnx.write_bytes(b"unexpected ONNX runtime\n")
                build()
                result = subprocess.run(["bash", "scripts/checks/check-linux-tauri-installer.sh",
                                         str(archive), package_set], cwd=ROOT, text=True, capture_output=True, timeout=30)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("onnx", result.stderr.lower())
                if requires_onnx:
                    onnx.write_bytes(b"fixture ONNX runtime\n")
                else:
                    onnx.unlink()
                if requires_prompts:
                    prompt_registry.unlink()
                else:
                    prompt_registry.write_bytes(b"unexpected prompt registry\n")
                build()
                result = subprocess.run(["bash", "scripts/checks/check-linux-tauri-installer.sh",
                                         str(archive), package_set], cwd=ROOT, text=True, capture_output=True, timeout=30)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("prompt", result.stderr.lower())


if __name__ == "__main__":
    unittest.main()
