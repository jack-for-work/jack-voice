"""Build, verify and smoke-test native jack-voice release archives."""

import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import stat
import struct
import subprocess
import tarfile
import tempfile
import threading
import time
import zipfile


ROOT = Path(__file__).resolve().parents[1]
TARGETS = {
    ("Linux", "x86_64"): ("x86_64-unknown-linux-gnu", "linux-x64"),
    ("Darwin", "arm64"): ("aarch64-apple-darwin", "macos-arm64"),
    ("Windows", "amd64"): ("x86_64-pc-windows-msvc", "windows-x64"),
}
ARCHIVE_NOTICES = ("LICENSE", "NOTICE", "THIRD_PARTY_NOTICES", "RUST_STD_COPYRIGHT.html")
MACOS_MINIMUM = "13.4"  # Deployment target of the pinned Pyke archive.
# macOS ships these exact dylibs. Pyke's CoreML-enabled archive uses the
# Objective-C runtime, and the system libc++ is allowed when otool reports it.
MACOS_SYSTEM_DYLIBS = {
    "/usr/lib/libSystem.B.dylib",
    "/usr/lib/libobjc.A.dylib",
    "/usr/lib/libc++.1.dylib",
}
WINDOWS_DLLS = {
    "advapi32.dll", "bcrypt.dll", "bcryptprimitives.dll", "crypt32.dll", "dbghelp.dll", "dxgi.dll",
    "iphlpapi.dll", "kernel32.dll", "kernelbase.dll", "mswsock.dll", "ntdll.dll",
    "ole32.dll", "oleaut32.dll", "pathcch.dll", "psapi.dll", "secur32.dll", "setupapi.dll",
    "shlwapi.dll", "user32.dll", "userenv.dll", "version.dll", "ws2_32.dll",
}


def native_target():
    key = (platform.system(), platform.machine().lower())
    try:
        return TARGETS[key]
    except KeyError:
        raise ValueError(f"unsupported host: {key[0]} {key[1]}") from None


def command(*args):
    return subprocess.check_output(args, text=True, stderr=subprocess.STDOUT)


def cargo(args, target):
    env = os.environ.copy()
    if target.endswith("-apple-darwin"):
        env["MACOSX_DEPLOYMENT_TARGET"] = MACOS_MINIMUM
        # The pinned Darwin rust-objcopy cannot find its libLLVM on hosted runners.
        env["CARGO_PROFILE_RELEASE_STRIP"] = "none"
    if target.endswith("-windows-msvc"):
        location = env.get("ORT_LIB_LOCATION") or str(ROOT / "target/ort-windows")
        library = Path(location).resolve() / "onnxruntime.lib"
        if not library.is_file():
            raise ValueError("run scripts/build-onnxruntime-windows.ps1 before building or testing")
        env["ORT_LIB_PATH"] = str(library.parent)
        env["ORT_PREFER_DYNAMIC_LINK"] = "0"
    cargo_home = Path(env.get("CARGO_HOME") or Path.home() / ".cargo").resolve()
    remap = [
        "--remap-path-prefix", f"{ROOT}=/jack-voice",
        "--remap-path-prefix", f"{cargo_home}=/cargo",
    ]
    # Cargo merges this array with the target linker flags in .cargo/config.toml.
    config = f"target.{target}.rustflags={json.dumps(remap, ensure_ascii=False)}"
    subprocess.run(["cargo", "--config", config, args[0], "--target", target, *args[1:]], env=env, check=True)


def fingerprint(target):
    print(target, flush=True)
    for tool in ("cmake", "ninja"):
        executable = command("proto", "bin", tool, "--reporter", "text").strip()
        print(command(executable, "--version").strip())
    if target.endswith("-linux-gnu"):
        for tool in ("gcc", "g++", "ld", "ldd"):
            print(command(tool, "--version").strip())
    elif target.endswith("-apple-darwin"):
        print(MACOS_MINIMUM)
        print(command("clang", "--version").strip())
        print(command("xcrun", "--show-sdk-version").strip())
    else:
        # cl /Bv reports its version but returns an error without a source file.
        with tempfile.TemporaryDirectory() as temp:
            source = Path(temp) / "version.c"
            source.write_text("int version(void) { return 0; }\n", encoding="utf-8")
            print(command("cl", "/nologo", "/Bv", "/Zs", str(source)).strip())


def create_archive(path, binary):
    files = (binary, *(ROOT / name for name in ARCHIVE_NOTICES))
    if path.name.endswith(".zip"):
        with zipfile.ZipFile(path, "w") as archive:
            for file in files:
                entry = zipfile.ZipInfo(file.name)
                entry.create_system = 3
                mode = 0o755 if file == binary else 0o644
                entry.external_attr = (stat.S_IFREG | mode) << 16
                entry.compress_type = zipfile.ZIP_DEFLATED
                with archive.open(entry, "w") as member, file.open("rb") as data:
                    shutil.copyfileobj(data, member)
    else:
        with path.open("wb") as output, gzip.GzipFile(filename="", mode="wb", fileobj=output, mtime=0) as zipped:
            with tarfile.open(fileobj=zipped, mode="w", format=tarfile.USTAR_FORMAT) as archive:
                for file in files:
                    entry = tarfile.TarInfo(file.name)
                    entry.size = file.stat().st_size
                    entry.mode = 0o755 if file == binary else 0o644
                    with file.open("rb") as data:
                        archive.addfile(entry, data)


def extract_checked_binary(path, binary):
    expected = sorted((binary.name, *ARCHIVE_NOTICES))
    if path.name.endswith(".zip"):
        with zipfile.ZipFile(path) as archive:
            members = archive.infolist()
            if sorted(member.filename for member in members) != expected or any(
                not stat.S_ISREG(member.external_attr >> 16) for member in members
            ):
                raise ValueError(f"unexpected zip contents: {archive.namelist()!r}")
            if not (archive.getinfo(binary.name).external_attr >> 16) & 0o111:
                raise ValueError("archived binary is not executable")
            for name in ARCHIVE_NOTICES:
                if archive.read(name) != (ROOT / name).read_bytes():
                    raise ValueError(f"archived {name} differs from the checkout")
            with archive.open(binary.name) as data, binary.open("wb") as output:
                shutil.copyfileobj(data, output)
    else:
        with tarfile.open(path, "r:gz") as archive:
            members = archive.getmembers()
            if sorted(member.name for member in members) != expected or any(
                not member.isfile() for member in members
            ):
                raise ValueError(f"unexpected tar contents: {archive.getnames()!r}")
            if not archive.getmember(binary.name).mode & 0o111:
                raise ValueError("archived binary is not executable")
            for name in ARCHIVE_NOTICES:
                with archive.extractfile(name) as data:
                    if data.read() != (ROOT / name).read_bytes():
                        raise ValueError(f"archived {name} differs from the checkout")
            with archive.extractfile(binary.name) as data, binary.open("wb") as output:
                shutil.copyfileobj(data, output)
        binary.chmod(0o755)
    print(f"Archive contents verified: {', '.join(expected)}")


def check_dependencies(binary, target):
    if target.endswith("-linux-gnu"):
        if "INTERP" in command("readelf", "-lW", binary):
            raise ValueError("Linux binary has an ELF interpreter")
        if "NEEDED" in command("readelf", "-dW", binary):
            raise ValueError("Linux binary has a shared library dependency")
        print("readelf: no INTERP or NEEDED entries")
    elif target.endswith("-apple-darwin"):
        print(command("codesign", "--verify", "--verbose", binary), end="")
        signature = command("codesign", "-dv", "--verbose=4", binary)
        print(signature, end="")
        if "Signature=adhoc" not in signature.splitlines():
            raise ValueError("macOS binary does not have an ad-hoc signature")
        dependencies = command("otool", "-L", binary)
        print(dependencies, end="")
        for line in dependencies.splitlines()[1:]:
            path = line.strip().split(" (compatibility version ", 1)[0]
            if path in MACOS_SYSTEM_DYLIBS:
                continue
            # Allow dependencies inside Apple system frameworks only.
            framework = re.fullmatch(
                r"/System/Library/Frameworks/[^/]+\.framework/(?:[^/]+/)*[^/]+",
                path,
            )
            parts = path.split("/")
            if not framework or any(part in (".", "..") for part in parts):
                raise ValueError(f"unexpected macOS dependency: {path}")
    else:
        report = command("dumpbin", "/NOLOGO", "/DEPENDENTS", binary)
        dependencies = {name.lower() for name in re.findall(r"^\s+(\S+\.dll)\s*$", report, re.I | re.M)}
        if not dependencies:
            raise ValueError(f"dumpbin did not report DLL dependencies:\n{report}")
        print("dumpbin DLL dependencies:", ", ".join(sorted(dependencies)))
        for name in dependencies:
            if name not in WINDOWS_DLLS and not name.startswith(("api-ms-win-core-", "ext-ms-win-")):
                raise ValueError(f"unexpected Windows dependency: {name}")


def check_windows_crt(library):
    report = command("dumpbin", "/NOLOGO", "/DIRECTIVES", library)
    runtimes = set(re.findall(r'RuntimeLibrary=([^"\s]*)', report))
    for runtime in sorted(runtimes - {"MT_StaticRelease"}):
        raise ValueError(f"unexpected ONNX Runtime RuntimeLibrary directive: {runtime}")
    if re.search(r'DEFAULTLIB:"?(MSVCRT[D]?|MSVCPRT[D]?|LIBCMTD|LIBCPMTD)([." ]|$)', report, re.I | re.M):
        raise ValueError("The ONNX Runtime archive includes dynamic or debug CRT object files")
    if not runtimes:
        raise ValueError("The ONNX Runtime archive has no static release CRT directives")


def smoke_test(binary, directory):
    model = ROOT / "tests/fixtures/style-as-waveform.onnx"
    voice = directory / "style.bin"
    voice.write_bytes(struct.pack("<256f", *([0.125] * 256)))
    env = {**os.environ, "JACK_VOICE_MODEL_CACHE": str(directory)}
    env.pop("JACK_VOICE_NB_LEXICON", None)
    with subprocess.Popen([binary], stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env) as child:
        def send(**request):
            child.stdin.write(json.dumps({"version": 1, **request}).encode() + b"\n")
            child.stdin.flush()

        def receive():
            line = child.stdout.readline()
            if not line:
                raise ValueError("unexpected EOF from the release executable")
            packet = json.loads(line)
            if packet["version"] != 1 or packet["type"] == "error":
                raise ValueError(f"unexpected response: {packet!r}")
            if packet["type"] == "audio":
                length, = struct.unpack("<I", child.stdout.read(4))
                if not 0 < length <= 2 * 24000 or len(child.stdout.read(length)) != length:
                    raise ValueError(f"invalid audio frame length: {length}")
            return packet

        deadline = threading.Timer(20, child.kill)
        deadline.start()
        try:
            send(type="load", id="fixture", locale="en", model_path=str(model), voice_path=str(voice))
            if receive() != {"version": 1, "type": "ready", "id": "fixture", "locale": "en"}:
                raise ValueError("fixture did not load")
            send(type="detect", id="reply", text="Eu olhei o calendário e você tem duas reuniões amanhã.")
            detected = receive()
            if detected != {
                "version": 1, "type": "detected", "id": "reply", "locale": "pt-BR", "reliable": True,
            }:
                raise ValueError(f"unexpected language detection: {detected!r}")
            # Keep synthesis active after the first PCM frame so we can measure barge-in.
            send(type="speak", id="speech", locale="en", speed="normal", text="The quick fox jumped. " * 500)
            first = receive()
            if first["type"] != "audio" or first["id"] != "speech" or first["sample_rate"] != 24000:
                raise ValueError(f"expected fixture PCM, got {first!r}")
            sent = time.perf_counter_ns()
            send(type="cancel", id="speech")
            while True:
                packet = receive()
                if packet == {"version": 1, "type": "cancelled", "id": "speech"}:
                    break
                if packet["type"] != "audio" or packet["id"] != "speech":
                    raise ValueError(f"unexpected response after cancel: {packet!r}")
            latency = (time.perf_counter_ns() - sent) / 1_000_000
            print(f"Fixture load and PCM passed. Cancel latency: {latency:.3f} ms")
            if latency >= 100:
                raise ValueError("cancel latency must be under 100 ms")
            child.stdin.close()
            if child.stdout.read() or child.wait() != 0:
                raise ValueError("expected clean EOF after cancellation")
        finally:
            deadline.cancel()
            if child.poll() is None:
                child.kill()


def check_archive(path, executable, target, smoke=False, display_name=None):
    with tempfile.TemporaryDirectory() as temp:
        directory = Path(temp)
        binary = directory / executable
        extract_checked_binary(path, binary)
        check_dependencies(binary, target)
        if smoke:
            smoke_test(binary, directory)
    with path.open("rb") as data:
        digest = hashlib.file_digest(data, "sha256").hexdigest()
    print(f"{display_name or path.name}: {path.stat().st_size} bytes, SHA-256 {digest}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("operation", choices=(
        "build", "check", "smoke", "archive-path", "cargo", "fingerprint", "check-windows-crt",
    ))
    parser.add_argument("args", nargs=argparse.REMAINDER)
    options = parser.parse_args()
    if options.operation == "check-windows-crt":
        if len(options.args) != 1:
            parser.error("expected exactly one Windows ONNX Runtime library filename")
        check_windows_crt(Path(options.args[0]))
        return
    target, name = native_target()
    if options.operation == "cargo":
        cargo(options.args, target)
        return
    if options.operation == "fingerprint":
        fingerprint(target)
        return
    windows = target.endswith("-windows-msvc")
    executable = "jack-voice.exe" if windows else "jack-voice"
    release = ROOT / "target" / target / "release"
    extension = ".zip" if windows else ".tar.gz"
    archive = release / f"jack-voice-{name}{extension}"
    if options.operation == "archive-path":
        print(archive.relative_to(ROOT).as_posix())
        return
    if options.operation == "build":
        build_args = ["--locked", "--release", "--target-dir", str(ROOT / "target")]
        if windows:
            # Eliminate the PE wall-clock timestamp and the generated PDB identifier.
            cargo(["rustc", *build_args, "--", "-Clink-arg=/Brepro", "-Clink-arg=/DEBUG:NONE"], target)
        else:
            cargo(["build", *build_args], target)
        binary = release / executable
        if target.endswith("-apple-darwin"):
            subprocess.run(["xcrun", "strip", "-S", "-x", binary], check=True)
            subprocess.run(["codesign", "--force", "--sign", "-", binary], check=True)
        # Publish the final filename only after verification. Stage on the same volume.
        with tempfile.TemporaryDirectory(dir=release) as temp:
            staged = Path(temp) / archive.name
            create_archive(staged, binary)
            check_archive(staged, executable, target)
            staged.chmod(0o644)
            staged.replace(archive)
        return
    if len(options.args) > 1:
        parser.error("expected at most one archive filename")
    path = Path(options.args[0]) if options.args else archive
    check_archive(path, executable, target, smoke=options.operation == "smoke")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, subprocess.CalledProcessError) as error:
        if isinstance(error, subprocess.CalledProcessError) and error.output:
            print(error.output, end="")
        raise SystemExit(str(error)) from None
