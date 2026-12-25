# SPDX-License-Identifier: GPL-3.0-or-later
# Called by Tauri for each file. Uses a certificate from the Windows certificate store:
#   TUNVIA_SIGN_THUMBPRINT   the certificate's thumbprint
#   TUNVIA_SIGN_TIMESTAMP    optional, the timestamp server
param([Parameter(Mandatory)][string]$File)
$ErrorActionPreference = 'Stop'
# Signing would change the cores, and the service refuses a core whose hash is not the pinned one.
if ((Split-Path -Leaf $File) -match '^(sing-box|xray)') { Write-Host "Not signed on purpose: $File"; exit 0 }
if (-not $env:TUNVIA_SIGN_THUMBPRINT) { throw 'TUNVIA_SIGN_THUMBPRINT is not set.' }
$stamp = if ($env:TUNVIA_SIGN_TIMESTAMP) { $env:TUNVIA_SIGN_TIMESTAMP } else { 'http://timestamp.digicert.com' }
$tool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" | Sort-Object FullName | Select-Object -Last 1
if (-not $tool) { throw 'signtool.exe not found.' }
& $tool.FullName sign /sha1 $env:TUNVIA_SIGN_THUMBPRINT /fd SHA256 /tr $stamp /td SHA256 $File
exit $LASTEXITCODE
