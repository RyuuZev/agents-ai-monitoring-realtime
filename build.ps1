# build.ps1 — Windows release build wrapper (auto-detect toolchain)
$ErrorActionPreference = "Stop"

# Preferred: toolchain already configured in the environment / on PATH.
# Fallback: the bundled D:\rust-toolchain prefix, only if that folder exists.
$fallback = "D:\rust-toolchain"
if (-not $env:RUSTUP_HOME -and (Test-Path "$fallback\rustup")) {
    $env:RUSTUP_HOME = "$fallback\rustup"
}
if (-not $env:CARGO_HOME -and (Test-Path "$fallback\cargo")) {
    $env:CARGO_HOME = "$fallback\cargo"
}
if (Test-Path "$fallback\mingw64-msvcrt\mingw64\bin") {
    $env:RUSTFLAGS = "-C linker=rust-lld -C link-arg=-L$fallback\mingw64-msvcrt\mingw64\x86_64-w64-mingw32\lib"
    $env:PATH = "$fallback\mingw64-msvcrt\mingw64\bin;$fallback\cargo\bin;$env:PATH"
} elseif ($env:CARGO_HOME) {
    $env:PATH = "$env:CARGO_HOME\bin;$env:PATH"
}
if (Test-Path "$fallback\tmp") {
    $env:TEMP = "$fallback\tmp"
    $env:TMP  = "$fallback\tmp"
    New-Item -ItemType Directory -Force $env:TEMP | Out-Null
}

Write-Host "RUSTUP_HOME = $env:RUSTUP_HOME"
Write-Host "CARGO_HOME  = $env:CARGO_HOME"
Write-Host "TEMP        = $env:TEMP"
rustc --version
cargo --version

Set-Location -LiteralPath $PSScriptRoot
cargo build --release -j 2 @args
