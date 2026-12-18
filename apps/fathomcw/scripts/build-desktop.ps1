# Build the Windows desktop app from a fresh checkout or after a pull: the
# Hamlib runtime and import library, the WASM decoder package, the web UI
# dependencies, then the Tauri bundle. This is the Windows counterpart of
# build-desktop.sh and follows the Windows steps of the CI desktop job.
#
#   scripts\build-desktop.ps1                     # all bundles for Windows
#   scripts\build-desktop.ps1 --bundles nsis      # arguments go to `cargo tauri build`
#   scripts\build-desktop.ps1 --no-bundle         # binary only, no installers
#
# Needs: Rust (MSVC toolchain), Visual Studio Build Tools with the C++ x64
# tools, Node.js with npm, and:
#   cargo install wasm-bindgen-cli --version 0.2.100 --locked
#   cargo install tauri-cli --version "^2"
#
# If PowerShell refuses to run scripts, start it with:
#   powershell -ExecutionPolicy Bypass -File scripts\build-desktop.ps1

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"   # the progress bar makes Invoke-WebRequest very slow

$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$hamlibVersion = "4.7.2"
$hamlibName = "hamlib-w64-$hamlibVersion"
$hamlibZipUrl = "https://github.com/Hamlib/Hamlib/releases/download/$hamlibVersion/$hamlibName.zip"
$hamlibRoot = Join-Path (Join-Path $root "hamlib") $hamlibName
$hamlibMsvc = Join-Path (Join-Path $hamlibRoot "lib") "msvc"
$wasmBindgenVersion = "0.2.100"

# Run a native program and stop if it fails. Windows PowerShell 5.1 does not
# stop on a non-zero exit code by itself.
function Invoke-Native {
    param([string]$Program, [string[]]$Arguments)
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "$Program $($Arguments -join ' ') failed with exit code $LASTEXITCODE"
    }
}

function Assert-Command {
    param([string]$Name, [string]$Hint)
    if (-not (Get-Command $Name -ErrorAction SilentlyContinue)) {
        throw "$Name was not found on PATH. $Hint"
    }
}

Assert-Command "cargo" "Install Rust from https://rustup.rs (MSVC toolchain)."
Assert-Command "rustup" "Install Rust from https://rustup.rs (MSVC toolchain)."
Assert-Command "npm" "Install Node.js (with npm)."
Assert-Command "node" "Install Node.js (with npm)."
Assert-Command "wasm-bindgen" "Run: cargo install wasm-bindgen-cli --version $wasmBindgenVersion --locked"

$bindgen = (& wasm-bindgen --version) -join " "
if ($bindgen -notmatch [regex]::Escape($wasmBindgenVersion)) {
    throw "wasm-bindgen $wasmBindgenVersion is required (found: $bindgen). Run: cargo install wasm-bindgen-cli --version $wasmBindgenVersion --locked --force"
}

# Windows PowerShell 5.1 turns redirected stderr from a native program into
# errors, so relax the error preference while probing for the Tauri CLI.
$ErrorActionPreference = "Continue"
& cargo tauri --version *> $null
$tauriExit = $LASTEXITCODE
$ErrorActionPreference = "Stop"
if ($tauriExit -ne 0) {
    throw "The Tauri CLI was not found. Run: cargo install tauri-cli --version `"^2`""
}

# Hamlib runtime: the official Windows build, checked against sources.sha256.
if (-not (Test-Path (Join-Path (Join-Path $hamlibRoot "bin") "libhamlib-4.dll"))) {
    Write-Host "downloading $hamlibName.zip"
    $sums = Join-Path $root "packaging\hamlib\sources.sha256"
    $line = Select-String -Path $sums -Pattern ([regex]::Escape("$hamlibName.zip")) | Select-Object -First 1
    if (-not $line) { throw "No SHA-256 for $hamlibName.zip in $sums" }
    $want = $line.Line.Split(" ")[0].ToLower()

    $zip = Join-Path ([IO.Path]::GetTempPath()) "$hamlibName.zip"
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    Invoke-WebRequest -UseBasicParsing -Uri $hamlibZipUrl -OutFile $zip
    $got = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
    if ($got -ne $want) {
        Remove-Item $zip -Force
        throw "$hamlibName.zip SHA-256 $got does not match $want"
    }
    Expand-Archive -Path $zip -DestinationPath (Join-Path $root "hamlib") -Force
    Remove-Item $zip -Force
}
Invoke-Native "node" @((Join-Path $root "scripts\require-hamlib.cjs"))

# Import library: the Rust code links `hamlib`, and the zip ships only a .def
# file for MSVC, so build hamlib.lib from it with lib.exe.
$hamlibLib = Join-Path $hamlibMsvc "hamlib.lib"
if (-not (Test-Path $hamlibLib)) {
    Write-Host "building the Hamlib import library"
    $vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
    if (-not (Test-Path $vswhere)) {
        throw "vswhere.exe was not found. Install Visual Studio Build Tools with the C++ x64 tools."
    }
    $vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if (-not $vs) {
        throw "No Visual Studio install with the C++ x64 tools was found. Add 'Desktop development with C++' in the Visual Studio Installer."
    }
    $vcvars = Join-Path $vs "VC\Auxiliary\Build\vcvars64.bat"

    $def = Join-Path $hamlibMsvc "hamlib.def"
    "LIBRARY libhamlib-4" | Set-Content -Encoding ascii $def
    Get-Content (Join-Path $hamlibMsvc "libhamlib-4.def") | Add-Content -Encoding ascii $def

    cmd /c "call `"$vcvars`" >nul && lib.exe /nologo /DEF:`"$def`" /OUT:`"$hamlibLib`" /MACHINE:X64"
    if ($LASTEXITCODE -ne 0) { throw "lib.exe could not build $hamlibLib" }
}

# WASM decoder package. `cargo tauri build` does not rebuild it, so skipping
# this step would ship the old decoder.
Write-Host "building the WASM decoder"
Push-Location $root
try {
    Invoke-Native "rustup" @("target", "add", "wasm32-unknown-unknown")
    Invoke-Native "cargo" @("build", "-p", "fathom-wasm", "--target", "wasm32-unknown-unknown", "--release")
    Invoke-Native "wasm-bindgen" @("--target", "web", "--out-dir", "web/src/pkg",
        "target/wasm32-unknown-unknown/release/fathom_wasm.wasm")
} finally {
    Pop-Location
}

Write-Host "installing web dependencies"
Push-Location (Join-Path $root "web")
try {
    Invoke-Native "npm" @("run", "foundation")
    Invoke-Native "npm" @("ci")
} finally {
    Pop-Location
}

# Point the linker at hamlib.lib for the desktop build only, and put back any
# RUSTFLAGS the caller had.
Write-Host "building the desktop app"
$savedRustflags = $env:RUSTFLAGS
$libDir = $hamlibMsvc -replace '\\', '/'
if ($savedRustflags) {
    $env:RUSTFLAGS = "$savedRustflags -L native=$libDir"
} else {
    $env:RUSTFLAGS = "-L native=$libDir"
}
Push-Location (Join-Path $root "src-tauri")
try {
    Invoke-Native "cargo" (@("tauri", "build") + $args)
} finally {
    Pop-Location
    $env:RUSTFLAGS = $savedRustflags
}

Write-Host "binary: $(Join-Path $root 'src-tauri\target\release\fathom-desktop.exe')"
Write-Host "bundles, if any: $(Join-Path $root 'src-tauri\target\release\bundle')"
