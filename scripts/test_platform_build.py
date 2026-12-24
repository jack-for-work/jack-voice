"""Regression fixtures for platform archives and release packaging."""

from contextlib import redirect_stdout
import hashlib
import importlib.util
from io import BytesIO, StringIO
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import tarfile
import tempfile
from textwrap import dedent
import tomllib
import unittest
from unittest.mock import patch
import zipfile


ROOT = Path(__file__).resolve().parents[1]
RUST_STD_COPYRIGHT = "RUST_STD_COPYRIGHT.html"


def load_script(name):
    spec = importlib.util.spec_from_file_location(name, ROOT / "scripts" / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


build = load_script("platform-build")


class PlatformArchives(unittest.TestCase):
    def setUp(self):
        directory = self.enterContext(tempfile.TemporaryDirectory())
        self.directory = Path(directory)
        self.enterContext(redirect_stdout(StringIO()))

    def assert_error(self, message, function, *args):
        with self.assertRaises(ValueError) as caught:
            function(*args)
        self.assertEqual(str(caught.exception), message)

    def archive(self, extension, *, notices=True, tampered=None, extra=False, mode=0o755):
        name = "jack-voice.exe" if extension == ".zip" else "jack-voice"
        members = {name: b"executable fixture"}
        members.update({file: (ROOT / file).read_bytes() for file in ("LICENSE", "NOTICE")})
        if notices:
            notice = ROOT / "THIRD_PARTY_NOTICES"
            # The fixture can be generated at the pre-fix commit too.
            members[notice.name] = notice.read_bytes() if notice.exists() else b"third-party notices"
        rust_copyright = ROOT / RUST_STD_COPYRIGHT
        if rust_copyright.exists():
            members[RUST_STD_COPYRIGHT] = rust_copyright.read_bytes()
        if tampered:
            members[tampered] = b"changed"
        if extra:
            members["extra"] = b"extra"
        archive = self.directory / f"fixture{extension}"
        if extension == ".zip":
            with zipfile.ZipFile(archive, "w") as output:
                for filename, data in members.items():
                    info = zipfile.ZipInfo(filename)
                    info.create_system = 3
                    info.external_attr = (stat.S_IFREG | (mode if filename == name else 0o644)) << 16
                    output.writestr(info, data)
        else:
            with tarfile.open(archive, "w:gz") as output:
                for filename, data in members.items():
                    info = tarfile.TarInfo(filename)
                    info.mode = mode if filename == name else 0o644
                    info.size = len(data)
                    output.addfile(info, BytesIO(data))
        return archive, self.directory / name, list(members)

    def test_extracts_and_byte_checks_licences_in_tar_and_zip(self):
        for extension in (".tar.gz", ".zip"):
            with self.subTest(extension=extension):
                archive, binary, _ = self.archive(extension)
                build.extract_checked_binary(archive, binary)
                self.assertEqual(binary.read_bytes(), b"executable fixture")
                for file in ("NOTICE", "THIRD_PARTY_NOTICES", RUST_STD_COPYRIGHT):
                    archive, binary, _ = self.archive(extension, tampered=file)
                    self.assert_error(
                        f"archived {file} differs from the checkout",
                        build.extract_checked_binary, archive, binary,
                    )

    def test_build_archives_include_rust_std_copyright(self):
        for extension in (".tar.gz", ".zip"):
            with self.subTest(extension=extension):
                archive, binary, _ = self.archive(extension)
                binary.write_bytes(b"executable fixture")
                build.create_archive(archive, binary)
                if extension == ".zip":
                    with zipfile.ZipFile(archive) as contents:
                        self.assertIn(RUST_STD_COPYRIGHT, contents.namelist())
                else:
                    with tarfile.open(archive, "r:gz") as contents:
                        self.assertIn(RUST_STD_COPYRIGHT, contents.getnames())

    def test_rejects_missing_third_party_notices(self):
        for extension, kind in ((".tar.gz", "tar"), (".zip", "zip")):
            with self.subTest(extension=extension):
                archive, binary, names = self.archive(extension, notices=False)
                self.assert_error(f"unexpected {kind} contents: {names!r}",
                                  build.extract_checked_binary, archive, binary)

    def test_rejects_extra_members(self):
        for extension, kind in ((".tar.gz", "tar"), (".zip", "zip")):
            with self.subTest(extension=extension):
                archive, binary, names = self.archive(extension, extra=True)
                self.assert_error(f"unexpected {kind} contents: {names!r}",
                                  build.extract_checked_binary, archive, binary)

    def test_rejects_non_executable_binary(self):
        for extension in (".tar.gz", ".zip"):
            with self.subTest(extension=extension):
                archive, binary, _ = self.archive(extension, mode=0o644)
                self.assert_error("archived binary is not executable",
                                  build.extract_checked_binary, archive, binary)

    def test_rejects_elf_interpreter(self):
        with patch.object(build, "command", return_value="  INTERP  0x0000000000000318") as run:
            binary = self.directory / "jack-voice"
            self.assert_error("Linux binary has an ELF interpreter", build.check_dependencies,
                              binary, "x86_64-unknown-linux-gnu")
            run.assert_called_once_with("readelf", "-lW", binary)

    def test_rejects_elf_needed_dependency(self):
        binary = self.directory / "jack-voice"
        reports = {"-lW": "", "-dW": "0x0000000000000001 (NEEDED) Shared library: [libc.so.6]"}
        with patch.object(build, "command", side_effect=lambda _tool, flag, _binary: reports[flag]):
            self.assert_error("Linux binary has a shared library dependency", build.check_dependencies,
                              binary, "x86_64-unknown-linux-gnu")

    def test_rejects_non_adhoc_macos_signature(self):
        binary = self.directory / "jack-voice"
        reports = {"--verify": "", "-dv": "Signature size=8920\nAuthority=Developer ID Application\n"}
        with patch.object(build, "command", side_effect=lambda _tool, flag, *_args: reports.get(flag, "")):
            self.assert_error("macOS binary does not have an ad-hoc signature", build.check_dependencies,
                              binary, "aarch64-apple-darwin")

    def test_rejects_unexpected_macos_dependencies(self):
        for dependency in (
            "@rpath/libonnxruntime.dylib",
            "/usr/local/lib/libonnxruntime.dylib",
            "/System/Library/Frameworks/../../..",
            "/System/Library/Frameworks/CoreML.framework/../../../libSystem.B.dylib",
            "/System/Library/PrivateFrameworks/CoreML.framework/Versions/A/CoreML",
            "/System/Library/Frameworks/CoreML.framework//CoreML",
            "/usr/lib/libc++abi.dylib",
        ):
            with self.subTest(dependency=dependency):
                report = f"jack-voice:\n\t{dependency} (compatibility version 1.0.0, current version 1.0.0)\n"
                with patch.object(build, "command", side_effect=["", "Signature=adhoc\n", report]):
                    self.assert_error(f"unexpected macOS dependency: {dependency}",
                                      build.check_dependencies, self.directory / "jack-voice",
                                      "aarch64-apple-darwin")

    def test_rejects_unexpected_windows_dependencies_including_delay_loads(self):
        for dependency in ("VCRUNTIME140.dll", "api-ms-win-crt-runtime-l1-1-0.dll",
                           "DirectML.dll", "onnxruntime.dll"):
            with self.subTest(dependency=dependency):
                report = "  Image has the following dependencies:\n\n    KERNEL32.dll\n\n"
                if dependency == "onnxruntime.dll":
                    report += "  Image has the following delay load dependencies:\n\n"
                report += f"    {dependency}\n"
                with patch.object(build, "command", return_value=report):
                    self.assert_error(f"unexpected Windows dependency: {dependency.lower()}",
                                      build.check_dependencies, self.directory / "jack-voice.exe",
                                      "x86_64-pc-windows-msvc")

    def test_rejects_every_non_release_crt_directive(self):
        library = self.directory / "onnxruntime.lib"
        for runtime in ("MTd_StaticDebug", "MD_DynamicRelease", "MDd_DynamicDebug",
                        "MT_StaticReleaseExtra"):
            with self.subTest(runtime=runtime), patch.object(
                build, "command", return_value=(
                    ' /FAILIFMISMATCH:"RuntimeLibrary=MT_StaticRelease"\n'
                    f' /FAILIFMISMATCH:"RuntimeLibrary={runtime}"\n'
                ),
            ):
                self.assert_error(f"unexpected ONNX Runtime RuntimeLibrary directive: {runtime}",
                                  build.check_windows_crt, library)
        with patch.object(build, "command", return_value=' /FAILIFMISMATCH:"RuntimeLibrary=MT_StaticRelease"'):
            build.check_windows_crt(library)

    def test_rejects_dynamic_and_debug_default_libraries(self):
        for name in ("MSVCRT", "MSVCRTD", "LIBCMTD", "MSVCPRT", "MSVCPRTD", "LIBCPMTD"):
            report = f' /FAILIFMISMATCH:"RuntimeLibrary=MT_StaticRelease" /DEFAULTLIB:"{name}.lib"'
            with self.subTest(name=name), patch.object(build, "command", return_value=report):
                self.assert_error("The ONNX Runtime archive includes dynamic or debug CRT object files",
                                  build.check_windows_crt, self.directory / "onnxruntime.lib")

    def test_rejects_libraries_without_runtime_library_directives(self):
        with patch.object(build, "command", return_value=' /DEFAULTLIB:"LIBCMT"'):
            self.assert_error("The ONNX Runtime archive has no static release CRT directives",
                              build.check_windows_crt, self.directory / "onnxruntime.lib")

    def test_remaps_rust_source_paths_for_dependencies(self):
        with patch.dict(os.environ, {"CARGO_HOME": str(self.directory)}), patch.object(
            build.subprocess, "run",
        ) as run:
            build.cargo(["build", "--release"], "x86_64-unknown-linux-gnu")
            arguments = run.call_args.args[0]
        self.assertIn("--remap-path-prefix", " ".join(arguments))
        self.assertIn(f"{ROOT}=", " ".join(arguments))
        self.assertIn(f"{self.directory}=", " ".join(arguments))


class ReleaseWorkflows(unittest.TestCase):
    def test_only_v_tag_pushes_publish_the_bundle(self):
        workflow = (ROOT / ".github/workflows/release.yml").read_text()
        self.assertIn("  push:\n    tags: ['v*']\n", workflow)
        self.assertIn("\n  workflow_dispatch:\n", workflow)
        self.assertEqual(workflow.count("contents: write"), 1)
        publish = workflow.partition("\n  publish:\n")[2]
        self.assertIn("    needs: package\n", publish)
        self.assertIn("    if: github.event_name == 'push' && startsWith(github.ref, 'refs/tags/v')\n", publish)
        self.assertIn("    permissions:\n      contents: write\n", publish)
        self.assertIn("gh release create", publish)
        self.assertIn("--verify-tag", publish)
        self.assertIn("release/*", publish)

    def test_bundle_checks_notices_and_source_assets(self):
        workflow = (ROOT / ".github/workflows/release.yml").read_text()
        self.assertIn('git show "$GITHUB_SHA:THIRD_PARTY_NOTICES" > release/THIRD_PARTY_NOTICES', workflow)
        self.assertIn(f'git show "$GITHUB_SHA:{RUST_STD_COPYRIGHT}" > release/{RUST_STD_COPYRIGHT}', workflow)
        self.assertIn("python3 scripts/fetch-release-sources.py release", workflow)
        self.assertIn("sha256sum --check SHA256SUMS", workflow)
        sums = re.search(r"(?m)^\s+sha256sum (.+) \| tee SHA256SUMS$", workflow)
        self.assertIsNotNone(sums)
        for asset in ("jack-voice-*", "espeak-ng-*-source.tar.gz", "eldc-*-source.tar.gz", "onnxruntime-*-source.tar.gz",
                      "NOTICE", "THIRD_PARTY_NOTICES", RUST_STD_COPYRIGHT):
            self.assertIn(asset, sums[1].split())

    def test_linux_build_matches_validate_toolchain(self):
        directory = ROOT / ".github/workflows"
        validate = (directory / "validate.yml").read_text()
        platform = (directory / "build-platforms.yml").read_text()
        container = re.search(r"container: (debian:\S+)", validate)[1]
        self.assertIn(container, platform)
        packages = re.search(r"(apt-get install -y --no-install-recommends .*\\\n\s+.*)", validate)[1]
        self.assertIn(packages.splitlines()[0], platform)
        self.assertIn(packages.splitlines()[1].strip(), platform)
        self.assertRegex(packages, r"\blibc6-dev=\S+")
        safe_workspace = 'git config --global --add safe.directory "$GITHUB_WORKSPACE"'
        self.assertIn(safe_workspace, validate)
        self.assertIn(safe_workspace, platform)


    @unittest.skipUnless(os.name == "posix" and shutil.which("bash"), "requires a POSIX fixture shell")
    def test_windows_build_uses_msvc_linker_ahead_of_git_bash(self):
        workflow = (ROOT / ".github/workflows/build-platforms.yml").read_text()
        build_step = workflow.split("      - name: Build, test and verify the archive\n", 1)[1]
        script = dedent(build_step.split("        run: |\n", 1)[1].split("      - name:", 1)[0])
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            tools = root / "usr/bin"
            tools.mkdir(parents=True)
            vc = root / "Visual Studio"
            msvc = vc / "bin/Hostx64/x64"
            msvc.mkdir(parents=True)
            for command, contents in {
                tools / "git": "exit 0",
                tools / "moon": "link.exe",
                tools / "python": "echo fixture.zip",
                tools / "cygpath": 'printf "%s\\n" "$2"',
                tools / "link.exe": 'echo "Git Bash linker selected" >&2; exit 1',
                msvc / "link.exe": "exit 0",
            }.items():
                command.write_text(f"#!/bin/sh\n{contents}\n", encoding="utf-8")
                command.chmod(0o755)
            env = {
                **os.environ,
                "PATH": os.pathsep.join((str(tools), str(msvc), os.environ["PATH"])),
                "RUNNER_OS": "Windows",
                "VCToolsInstallDir": str(vc),
                "GITHUB_OUTPUT": str(root / "output"),
            }
            run = subprocess.run(["bash", "-eo", "pipefail", "-c", script], env=env,
                                 capture_output=True, text=True, check=False)
            self.assertEqual(run.returncode, 0, run.stderr)
            self.assertEqual((root / "output").read_text(), "path=fixture.zip\n")


    def test_pinned_source_download_rejects_tampering(self):
        fetch = load_script("fetch-release-sources")
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            upstream = root / "upstream.tar.gz"
            upstream.write_bytes(b"pinned source")
            output = root / "release"
            output.mkdir()
            expected = hashlib.sha256(upstream.read_bytes()).hexdigest()
            with patch.object(fetch, "SOURCES", {"source.tar.gz": (upstream.as_uri(), expected)}):
                fetch.download_sources(output)
                asset = output / "source.tar.gz"
                self.assertEqual(asset.read_bytes(), b"pinned source")
                upstream.write_bytes(b"tampered source")
                with self.assertRaisesRegex(ValueError, "^source.tar.gz SHA-256 mismatch$"):
                    fetch.download_sources(output)
                self.assertEqual(asset.read_bytes(), b"pinned source")

    def test_release_source_pins_match_the_build(self):
        fetch = load_script("fetch-release-sources")
        engine = (ROOT / "crates/engine/build.rs").read_text()
        windows = (ROOT / "scripts/build-onnxruntime-windows.ps1").read_text()
        for filename, (url, digest) in fetch.SOURCES.items():
            source = windows if filename.startswith("onnxruntime-") else engine
            self.assertIn(url.rsplit("/", 1)[-1], source)
            self.assertIn(digest, source)

    def test_notices_include_verbatim_onnxruntime_licences(self):
        notices = (ROOT / "THIRD_PARTY_NOTICES").read_bytes()
        # SHA-256 and length of each unmodified file at the pinned ORT source commit.
        for name, size, digest in (
            ("LICENSE", 1073, "2f07c72751aed99790b8a4869cf2311df85a860b22ded05fa22803587a48922c"),
            ("ThirdPartyNotices.txt", 325054, "0e07b95f3a8d6230037707c5c4a2b554d12c4cb67369669ac255635528ffcee2"),
        ):
            with self.subTest(name=name):
                marker = f"--- ONNX Runtime {name} ---\n\n".encode()
                start = notices.index(marker) + len(marker)
                self.assertEqual(hashlib.sha256(notices[start:start + size]).hexdigest(), digest)

    def test_notices_include_rust_and_linux_runtime_licences(self):
        notices = (ROOT / "THIRD_PARTY_NOTICES").read_text()
        for section in (
            "Rust crate licences",
            "Rust standard library COPYRIGHT",
            "GNU C Library",
            "GNU LESSER GENERAL PUBLIC LICENSE",
            "GCC RUNTIME LIBRARY EXCEPTION",
        ):
            with self.subTest(section=section):
                self.assertTrue(section in notices, f"missing section: {section}")

    def test_notices_include_verbatim_rust_and_linux_runtime_licences(self):
        notices = (ROOT / "THIRD_PARTY_NOTICES").read_bytes()
        # Files from Rust 1.100.0, glibc 2.41, and GCC 14.2.0.
        for heading, size, digest in (
            ("Source: https://github.com/rust-lang/rust/tree/1.100.0", 1571,
             "172020dbfd5b53a226dfde77616190a48dcff519b0bc0e6deb91a8450782c4af"),
            ("--- Rust LICENSE-MIT ---", 1068,
             "b71bd43a069ca0641a9ecfe585ca7b3c53b5cc1608f8b68321168698e28b5ea1"),
            ("--- Rust LICENSE-APACHE ---", 9723,
             "62c7a1e35f56406896d7aa7ca52d0cc0d272ac022b5d2796e7d6905db8a3636a"),
            ("--- Rust addr2line 0.27.1 LICENSE-MIT ---", 1069,
             "e99d88d232bf57d70f0fb87f6b496d44b6653f99f8a63d250a54c61ea4bcde40"),
            ("--- Rust compiler_builtins 0.1.160 LICENSE.txt ---", 15078,
             "ab6eec6caf0fa5775e411c7a8bc6a45c4ef2956b0980b157ab74fc5cd62a928b"),
            ("--- Rust compiler_builtins 0.1.160 libm/LICENSE.txt ---", 14088,
             "3823dda7cf046602f4b4e77ec8e227863dc4736037cc85bb33d9f19febe16bb7"),
            ("--- GNU C Library LICENSES ---", 19665,
             "b22a69aa3f80a5201818c66cb0df0f25f9fa13cf5861b0093a058dbd12d50dce"),
            ("--- GNU C Library COPYING.LIB ---", 26530,
             "dc626520dcd53a22f727af3ee42c770e56c97a64fe3adb063799d8ab032fe551"),
            ("--- GCC COPYING.RUNTIME ---", 3324,
             "9d6b43ce4d8de0c878bf16b54d8e7a10d9bd42b75178153e3af6a815bdc90f74"),
        ):
            with self.subTest(heading=heading):
                marker = f"{heading}\n\n".encode()
                offset = notices.find(marker)
                self.assertGreaterEqual(offset, 0, f"missing {heading}")
                start = offset + len(marker)
                self.assertEqual(hashlib.sha256(notices[start:start + size]).hexdigest(), digest)

    def test_rust_std_copyright_matches_the_pinned_toolchain(self):
        with (ROOT / "rust-toolchain.toml").open("rb") as config_file:
            version = tomllib.load(config_file)["toolchain"]["channel"]
        digests = {
            "1.100.0": "626556344c12679d7cab2c1aa2ce80de01937b62c2c88c62f0650a469be18799",
        }
        self.assertIn(version, digests, f"Refresh {RUST_STD_COPYRIGHT} for Rust {version} and pin its SHA-256")
        copyright_file = ROOT / RUST_STD_COPYRIGHT
        self.assertTrue(copyright_file.is_file(), f"missing {RUST_STD_COPYRIGHT}")
        self.assertEqual(hashlib.sha256(copyright_file.read_bytes()).hexdigest(), digests[version])

    def test_rust_std_copyright_requires_refresh_after_a_toolchain_bump(self):
        with tempfile.TemporaryDirectory() as temp:
            checkout = Path(temp)
            shutil.copyfile(ROOT / RUST_STD_COPYRIGHT, checkout / RUST_STD_COPYRIGHT)
            (checkout / "rust-toolchain.toml").write_text(
                '[toolchain]\nchannel = "999.0.0"\n', encoding="utf-8",
            )
            with patch(f"{__name__}.ROOT", checkout), self.assertRaisesRegex(
                AssertionError, r"Refresh RUST_STD_COPYRIGHT\.html for Rust 999\.0\.0",
            ):
                self.test_rust_std_copyright_matches_the_pinned_toolchain()

    def test_crate_notices_exclude_build_and_dev_only_dependencies(self):
        with (ROOT / "about.toml").open("rb") as config_file:
            config = tomllib.load(config_file)
        self.assertIs(config.get("ignore-build-dependencies"), True)
        self.assertIs(config.get("ignore-dev-dependencies"), True)


class BuildInputs(unittest.TestCase):
    @unittest.skipUnless(shutil.which("moon"), "requires the pinned Moon toolchain")
    def test_moon_inputs_use_tracked_sources_for_windows_ort(self):
        query = subprocess.check_output(["moon", "query", "tasks"], cwd=ROOT, text=True)
        tasks = json.loads(query)["tasks"]["root"]
        tracked = set(subprocess.check_output(["git", "ls-files", "-z"], cwd=ROOT, text=True).split("\0"))
        ort_inputs = {".prototools", "scripts/build-onnxruntime-windows.ps1", "scripts/onnxruntime/CMakeLists.txt"}

        for task, config in tasks.items():
            with self.subTest(task=task):
                files = set(config["inputFiles"])
                self.assertEqual(files - tracked, set(), "Moon file inputs must be tracked")
                generated_globs = {
                    glob for glob in config["inputGlobs"] if glob.startswith(("target/", ".moon/cache/"))
                }
                self.assertEqual(generated_globs, set(), "Moon input globs must exclude generated output")
                if task in {"build", "lint", "test", "test-models"}:
                    self.assertEqual(ort_inputs - files, set(), "Missing Windows ORT source inputs")
                    self.assertIn("crates/engine/data/nb-names.tsv", files)


class ModelAssets(unittest.TestCase):
    def test_manifest_pins_all_six_voices(self):
        manifest = json.loads((ROOT / "models.json").read_text())
        pins = {(entry["locale"], Path(entry["voice"]["path"]).stem) for entry in manifest["voices"]}
        self.assertEqual(pins, {
            ("en", "af_heart"), ("en", "am_puck"), ("nb-NO", "ingrid"), ("nb-NO", "lars"),
            ("pt-BR", "beatriz"), ("pt-BR", "pm_alex"),
        })
        for entry in manifest["voices"]:
            for asset in (entry["model"], entry["voice"]):
                self.assertRegex(asset["url"], r"/resolve/[0-9a-f]{40}/")
                self.assertRegex(asset["sha256"], r"^[0-9a-f]{64}$")
                self.assertGreater(asset["bytes"], 0)

    def test_installer_downloads_each_unique_pin_and_verifies_cache(self):
        install = load_script("install-models")
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            upstream = root / "upstream"
            upstream.write_bytes(b"pinned model")
            model = {
                "path": "model.onnx", "url": upstream.as_uri(), "bytes": 12,
                "sha256": hashlib.sha256(upstream.read_bytes()).hexdigest(),
            }
            voice = {**model, "path": "voice.bin"}
            voices = [{"model": model, "voice": voice}, {"model": model, "voice": voice}]
            cache = root / "cache"
            with patch.object(install, "urlopen", wraps=install.urlopen) as download:
                install.install_models(voices, cache)
                self.assertEqual(download.call_count, 2)
                install.install_models(voices, cache)
                self.assertEqual(download.call_count, 2)
                (cache / voice["path"]).write_bytes(b"corrupt file")
                install.install_models(voices, cache)
                self.assertEqual(download.call_count, 3)
                self.assertEqual((cache / voice["path"]).read_bytes(), b"pinned model")


if __name__ == "__main__":
    unittest.main()
