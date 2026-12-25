# run_tests.ps1 — Windows test wrapper (auto-detect toolchain)
$ErrorActionPreference = "Continue"

# Same toolchain discovery as build.ps1: env/PATH first, D:\rust-toolchain only if present.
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
}

Set-Location -LiteralPath $PSScriptRoot
cargo test --release -j 2 2>&1 | Out-String -Stream | Select-Object -Last 30
Write-Output "TEST_EXIT=$LASTEXITCODE"
