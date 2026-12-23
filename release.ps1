param([switch]$SignUpdate, [switch]$Test, [string]$LinuxBinary)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$llvm = Join-Path $PSScriptRoot 'work\llvm-mingw-20261202-ucrt-x86_64\bin'
if (Test-Path "$llvm\clang.exe") {
    $env:CC = "$llvm\clang.exe"
    $env:AR = "$llvm\llvm-ar.exe"
    $env:PATH = "$PSScriptRoot\work\bin;$env:PATH"
    $env:TEMP = "$PSScriptRoot\work"
    $env:TMP = $env:TEMP
}
if (Test-Path 'work\cargo\config.toml') {
    $env:CARGO_HOME = "$PSScriptRoot\work\cargo"
}
$nsis = if (Test-Path 'work\nsis\makensis.exe') { 'work\nsis\makensis.exe' } else { 'makensis.exe' }
$toolchain = 'nightly-2026-11-15-x86_64-pc-windows-gnu'
if (Test-Path "work\v11\rustup\toolchains\$toolchain\bin\rustc.exe") {
    $env:RUSTUP_HOME = "$PSScriptRoot\work\v11\rustup"
}
$env:RUSTUP_TOOLCHAIN = $toolchain
# Rebuilding std on the GNU host can exceed rustc's default thread stack.
if (!$env:RUST_MIN_STACK) { $env:RUST_MIN_STACK = '8388608' }
$sysroot = rustc --print sysroot
if ($LASTEXITCODE) { throw "Install $toolchain with rust-src" }
# Tier 3 ships no CRT. Reuse the host GNU toolchain's MSVCRT startup objects and import libraries.
$crt = "$sysroot\lib\rustlib\x86_64-pc-windows-gnu\lib\self-contained"
$env:CARGO_ENCODED_RUSTFLAGS = @('-Clinker=rust-lld','-Clinker-flavor=ld.lld','-Clink-self-contained=yes',"-Lnative=$crt") -join [char]31
$build = @('--release','--locked','--target','x86_64-win7-windows-gnu','-Zbuild-std')
cargo build @build
if ($LASTEXITCODE) { throw 'Cargo build failed' }
$exe = 'target\x86_64-win7-windows-gnu\release\sfrp.exe'
python check_imports.py $exe
if ($LASTEXITCODE) { throw 'Windows 7 import check failed' }
Copy-Item $exe target\release\sfrp.exe -Force
if ($Test) {
    cargo test @build
    if ($LASTEXITCODE) { throw 'Tests failed' }
}
New-Item -ItemType Directory -Force dist | Out-Null
$iconHash = (Get-FileHash assets\sfrp.ico -Algorithm SHA256).Hash.Substring(0, 8).ToLower()
& $nsis /V2 "/DICON_HASH=$iconHash" installer.nsi
if ($LASTEXITCODE) { throw 'Installer build failed' }
if ($SignUpdate) {
    if ($LinuxBinary) { python sign.py --linux $LinuxBinary } else { python sign.py }
    if ($LASTEXITCODE) { throw 'Signing failed' }
}
Get-Item dist\BWP-Setup.exe
