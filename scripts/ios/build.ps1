<#
.SYNOPSIS
  Windows entry: build an unsigned iOS IPA via WSL without macOS/Xcode, optionally install to vphone.
.EXAMPLE
  powershell -ExecutionPolicy Bypass -File scripts/ios/build.ps1
  powershell -ExecutionPolicy Bypass -File scripts/ios/build.ps1 -Install
.PARAMETER SkipRust
  Reuse the existing Rust aarch64-apple-ios staticlib.
.PARAMETER Install
  Install and launch the resulting IPA on vphone.
#>
param(
  [switch]$SkipRust,
  [switch]$Install,
  [string]$VphoneCtl = 'C:\Users\Qisato\AppData\Local\Programs\vphone-windows\vphone-ctl.ps1'
)
$ErrorActionPreference = 'Stop'
$Root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$LinuxRoot = (wsl.exe -e wslpath "$Root" 2>$null | Out-String).Trim()
if ([string]::IsNullOrWhiteSpace($LinuxRoot) -or -not (Test-Path $Root)) {
  throw 'WSL is not available. Install it first: wsl --install -d Debian'
}

$sh = "$LinuxRoot/scripts/ios/build.sh"
$bashArgs = @('bash', $sh)
if ($SkipRust) { $bashArgs += '--skip-rust' }
& wsl.exe -e @bashArgs
if ($LASTEXITCODE -ne 0) { throw "iOS build failed (WSL exit code $LASTEXITCODE)" }

if ($Install) {
  & (Join-Path $PSScriptRoot 'install.ps1') -Launch -VphoneCtl $VphoneCtl
}
