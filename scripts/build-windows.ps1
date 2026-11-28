# OpenGridder CLAP, LV2 and VST3 plug-ins for Windows (run on Windows with Rust MSVC, CMake
# and the Visual Studio C++ tools). They connect to an OpenGridder Server on a Mac.
# Output: dist\windows.
param(
    [Parameter(Mandatory = $true)][string]$SdkDir,   # OpenPluginSDK checkout at the rev in Cargo.toml
    [Parameter(Mandatory = $true)][string]$Vst3Sdk
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$version = ((Get-Content (Join-Path $root 'VERSION') -Raw).Trim() -split '-')[0]
$out = Join-Path $root 'dist\windows'

& (Join-Path $SdkDir 'scripts\windows\build_plugin.ps1') `
    -ManifestPath (Join-Path $root 'crates\og-insert\Cargo.toml') -Name OpenGridder -Version $version `
    -Manufacturer OpenGrid -TtlBin og-lv2-ttl -Formats 'clap,lv2,vst3' -Vst3Sdk $Vst3Sdk -Out $out
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Copy-Item (Join-Path $root 'LICENSE'), (Join-Path $root 'COPYING'), (Join-Path $root 'THIRD_PARTY_LICENSES.md'), (Join-Path $root 'Documentation\Install-Windows-Linux.txt') $out
Move-Item -Force (Join-Path $out 'Install-Windows-Linux.txt') (Join-Path $out 'Install.txt')
