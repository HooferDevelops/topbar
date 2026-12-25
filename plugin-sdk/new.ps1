# From the installed docs folder or the repository root, run .\plugin-sdk\new.ps1 my_widget
param([Parameter(Mandatory)][ValidatePattern('^[a-z][a-z0-9_]{0,47}$')][string]$Name)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$folder = Join-Path $root "examples/plugins/$Name"
if (Test-Path -LiteralPath $folder) { throw "Already exists at $folder" }
New-Item -Path $folder -ItemType Directory | Out-Null
New-Item -Path (Join-Path $folder 'src') -ItemType Directory | Out-Null
@"
[package]
name = "$Name"
version = "0.1.0"
edition = "2024"
publish = false

[lib]
crate-type = ["cdylib"]

[dependencies]
topbar-sdk = { path = "../../../plugin-sdk" }
"@ | Set-Content -LiteralPath (Join-Path $folder 'Cargo.toml') -Encoding utf8
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'starter.rs') -Destination (Join-Path $folder 'src/lib.rs')
Write-Output "Created $folder"
Write-Output "cargo build --manifest-path examples/plugins/$Name/Cargo.toml --release --target-dir target/plugins"
Write-Output "With Topbar running, preview your widget in PowerShell"
Write-Output '$bar = (Get-Process -Name topbar | Select-Object -First 1).Path'
Write-Output 'New-Item -ItemType Directory -Force -Path shots | Out-Null'
Write-Output "& `$bar sim 'plugin target/plugins/release/$Name.dll; media off; wait 1; shot shots/$Name.png 0 0 1920 96' | Out-String"
