# SPDX-License-Identifier: GPL-3.0-or-later
<#
Builds the installer.
  .\scripts\build.ps1            unsigned, for testing in a VM
  .\scripts\build.ps1 -Release   signed, with updater files. Needs these variables:
     TUNVIA_SIGN_THUMBPRINT, TUNVIA_UPDATE_URL (https), TUNVIA_UPDATE_PUBKEY, TUNVIA_SOURCE_URL,
     TAURI_SIGNING_PRIVATE_KEY and TAURI_SIGNING_PRIVATE_KEY_PASSWORD
#>
param([switch]$Release)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
# A clean Windows does not have this DLL, so nothing we ship may need it.
function Assert-NoRuntimeDll([string]$File) {
  $text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes((Join-Path $root $File)))
  if ($text -match "(?i)vcruntime140(_1)?\.dll|msvcp140\.dll") { throw "$File needs the Visual C++ runtime" }
}
function Invoke-Checked([string]$Exe, [string[]]$Arguments) { & $Exe @Arguments; if ($LASTEXITCODE -ne 0) { throw "$Exe failed" } }

# Programs must not contain the folders of whoever built them. This replaces .cargo/config.toml.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$env:CARGO_ENCODED_RUSTFLAGS = @('-C', 'target-feature=+crt-static', "--remap-path-prefix=$cargoHome=cargo", "--remap-path-prefix=$root=tunvia") -join [char]0x1f
function Assert-NoUserFolder([string]$File) {
  $text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes((Join-Path $root $File)))
  if ($text.IndexOf($env:USERPROFILE, [StringComparison]::OrdinalIgnoreCase) -ge 0) { throw "$File contains the builder's own folder" }
}

& "$PSScriptRoot\fetch-core.ps1"
& "$PSScriptRoot\fetch-rules.ps1"
Invoke-Checked node @('scripts/notices.mjs')
Invoke-Checked cargo @('build', '--release', '--locked', '-p', 'tunvia-service')
Assert-NoRuntimeDll target\release\tunvia-service.exe
Assert-NoUserFolder target\release\tunvia-service.exe
Copy-Item -Force target\release\tunvia-service.exe src-tauri\binaries\tunvia-service-x86_64-pc-windows-msvc.exe
$arguments = @('tauri', 'build')
if ($Release) {
  foreach ($v in 'TUNVIA_SIGN_THUMBPRINT', 'TUNVIA_UPDATE_URL', 'TUNVIA_UPDATE_PUBKEY', 'TUNVIA_SOURCE_URL', 'TAURI_SIGNING_PRIVATE_KEY') {
    if (-not [Environment]::GetEnvironmentVariable($v)) { throw "$v is not set" }
  }
  $config = @{
    bundle = @{ createUpdaterArtifacts = $true
      windows = @{ signCommand = @{ cmd = 'powershell'; args = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "$PSScriptRoot\sign.ps1", '%1') } } }
    plugins = @{ updater = @{ endpoints = @($env:TUNVIA_UPDATE_URL); pubkey = $env:TUNVIA_UPDATE_PUBKEY; windows = @{ installMode = 'passive' } } }
  }
  $file = Join-Path $env:TEMP 'tunvia-release.json'
  [IO.File]::WriteAllText($file, ($config | ConvertTo-Json -Depth 8))
  $arguments += @('--config', $file)
}
Invoke-Checked npx $arguments
Assert-NoRuntimeDll target\release\tunvia.exe
Assert-NoUserFolder target\release\tunvia.exe
Get-ChildItem target\release\bundle\nsis\*.exe | Get-FileHash -Algorithm SHA256 | Format-List Path, Hash
