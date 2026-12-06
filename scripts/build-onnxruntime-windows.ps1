# Run in an x64 Visual Studio developer shell after proto install.
param(
    [string] $OutputDirectory = "target/ort-windows",
    [switch] $PrintCacheKey
)

$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $true
$ProgressPreference = "SilentlyContinue"
$version = "1.24.2"
$commit = "058787ceead760166e3c50a0a4cba8a833a6f53f"
$checksum = "effd7da5ab292b18618e2d0675daba14dceef62d04ab3d7adf1c0ffb8a4eeb01"
if ($PrintCacheKey) {
    "onnxruntime-$version-$checksum"
    return
}

$output = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
$library = Join-Path $output "onnxruntime.lib"
$workspace = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [System.IO.Path]::GetTempPath() }
$temporary = Join-Path $workspace ("ort-" + [guid]::NewGuid().ToString("N").Substring(0, 8))
$archive = Join-Path $temporary "source.tar.gz"
$source = Join-Path $temporary "src"
$build = Join-Path $temporary "build"
$cmake = proto bin cmake --reporter text
$ninja = proto bin ninja --reporter text
$elapsed = [System.Diagnostics.Stopwatch]::StartNew()

try {
    New-Item -ItemType Directory -Path $source | Out-Null
    # Microsoft's 1.24.2 package names this commit. Pyke mirrors the upstream tag.
    Invoke-WebRequest "https://codeload.github.com/pykeio/onnxruntime/tar.gz/$commit" -OutFile $archive
    if ((Get-FileHash -Algorithm SHA256 -LiteralPath $archive).Hash.ToLowerInvariant() -ne $checksum) {
        throw "ONNX Runtime source archive SHA-256 mismatch"
    }
    tar.exe -xzf $archive -C $source --strip-components 1

    # Match the upstream --enable_msvc_static_runtime switches for all C++ libraries.
    $options = @(
        "-DORT_SOURCE=$source"
        "-DCMAKE_BUILD_TYPE=Release"
        "-DCMAKE_MAKE_PROGRAM=$ninja"
        "-DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded"
        "-DONNX_USE_MSVC_STATIC_RUNTIME=ON"
        "-Dprotobuf_MSVC_STATIC_RUNTIME=ON"
        "-DABSL_MSVC_STATIC_RUNTIME=ON"
        "-Dgtest_force_shared_crt=OFF"
        "-DCMAKE_C_FLAGS_INIT=/utf-8 /d1trimfile:`"$temporary`""
        "-DCMAKE_CXX_FLAGS_INIT=/utf-8 /d1trimfile:`"$temporary`" /D_DISABLE_CONSTEXPR_MUTEX_CONSTRUCTOR"
        "-DBUILD_SHARED_LIBS=OFF"
        "-Donnxruntime_BUILD_SHARED_LIB=OFF"
        "-Donnxruntime_BUILD_UNIT_TESTS=OFF"
        "-Donnxruntime_CLIENT_PACKAGE_BUILD=ON"
        "-Donnxruntime_USE_VCPKG=OFF"
        "-Donnxruntime_USE_DML=OFF"
        "-Donnxruntime_USE_WINML=OFF"
    )
    # Pyke also leaves upstream compiler warnings enabled without promoting them to errors.
    & $cmake --compile-no-warning-as-error -S "$PSScriptRoot/onnxruntime" -B $build -G Ninja @options
    & $cmake --build $build --target ort_static --parallel ([Environment]::ProcessorCount)

    New-Item -ItemType Directory -Force -Path $output | Out-Null
    Move-Item -Force -LiteralPath (Join-Path $build "bundle/onnxruntime.lib") -Destination $library
    $summary = "ONNX Runtime $version Windows x64 static CRT cache-miss build: $([Math]::Round($elapsed.Elapsed.TotalSeconds, 1)) s"
    Write-Output $summary
    if ($env:GITHUB_STEP_SUMMARY) {
        Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY -Value $summary
    }
} finally {
    if (Test-Path -LiteralPath $temporary) {
        Remove-Item -LiteralPath $temporary -Recurse -Force
    }
}
