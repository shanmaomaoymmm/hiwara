<#
.SYNOPSIS
  Install the unsigned iOS IPA onto the local vphone and optionally launch it.
.EXAMPLE
  powershell -ExecutionPolicy Bypass -File scripts/ios/install.ps1 -Launch
#>
param(
  [string]$Ipa,
  [switch]$Launch,
  [string]$BundleId = 'com.qisato.hiwara',
  [string]$VphoneCtl = 'C:\Users\Qisato\AppData\Local\Programs\vphone-windows\vphone-ctl.ps1'
)
$ErrorActionPreference = 'Stop'
$Root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
if (-not $Ipa) {
  $found = Get-ChildItem -LiteralPath (Join-Path $Root 'release') -Filter 'hiwara_*_ios_arm64_unsigned.ipa' |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
  if (-not $found) { throw 'No IPA found; run scripts/ios/build.ps1 first.' }
  $Ipa = $found.FullName
}
if (-not (Test-Path -LiteralPath $Ipa)) { throw "IPA not found: $Ipa" }
if (-not (Test-Path -LiteralPath $VphoneCtl)) {
  throw "vphone-ctl.ps1 not found at $VphoneCtl. Make sure vphone is installed and enabled."
}
$installArgs = @(
  '-NoProfile', '-ExecutionPolicy', 'Bypass',
  '-File', $VphoneCtl,
  '-Install', $Ipa
)
if ($Launch) { $installArgs += @('-Launch', $BundleId) }
& powershell @installArgs
if ($LASTEXITCODE -ne 0) { throw "vphone install failed (exit code $LASTEXITCODE)" }
