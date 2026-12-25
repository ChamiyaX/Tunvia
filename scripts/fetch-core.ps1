# SPDX-License-Identifier: GPL-3.0-or-later
# Downloads the pinned official cores. Fails if a hash differs from the committed value.
[CmdletBinding()]
param([string]$Triple = 'x86_64-pc-windows-msvc')
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$root = Split-Path -Parent $PSScriptRoot
$cache = Join-Path $root '.cache'
$bin = Join-Path $root 'src-tauri\binaries'
$lic = Join-Path $root 'resources\licenses'
New-Item -ItemType Directory -Force $cache, $bin, $lic | Out-Null

$cores = @(
  @{ Name = 'sing-box'; Exe = 'sing-box.exe'
     Url = 'https://github.com/SagerNet/sing-box/releases/download/v1.14.4/sing-box-1.14.4-windows-amd64.zip'
     Sha256 = '99185d75d314a07dbba4a130c8ad986cbeb629a07927975636b341ca61f991df' },
  @{ Name = 'xray'; Exe = 'xray.exe'
     Url = 'https://github.com/XTLS/Xray-core/releases/download/v26.12.22/Xray-windows-64.zip'
     Sha256 = '911102b2e68f91e38c44a54081657c25c586a1f4119a809b68e24c2e382a369d' }
)

foreach ($c in $cores) {
  $zip = Join-Path $cache (Split-Path -Leaf $c.Url)
  if (-not (Test-Path $zip)) {
    Write-Host "Downloading $($c.Name)"
    Invoke-WebRequest -UseBasicParsing -Uri $c.Url -OutFile $zip
  }
  $hash = (Get-FileHash -Algorithm SHA256 $zip).Hash.ToLowerInvariant()
  if ($hash -ne $c.Sha256) {
    Remove-Item -Force $zip
    throw "$($c.Name): SHA-256 mismatch. Expected $($c.Sha256), got $hash"
  }
  $dir = Join-Path $cache "unpacked-$($c.Name)"
  if (Test-Path $dir) { Remove-Item -Recurse -Force $dir }
  Expand-Archive -Path $zip -DestinationPath $dir
  $exe = Get-ChildItem -Recurse -File -Path $dir -Filter $c.Exe | Select-Object -First 1
  if (-not $exe) { throw "$($c.Exe) not found in archive" }
  Copy-Item -Force $exe.FullName (Join-Path $bin "$($c.Name)-$Triple.exe")
  $license = Get-ChildItem -Recurse -File -Path $dir -Filter 'LICENSE*' | Select-Object -First 1
  if (-not $license) { throw "$($c.Name): licence missing from archive" }
  Copy-Item -Force $license.FullName (Join-Path $lic "$($c.Name)-LICENSE.txt")
  Write-Host "$($c.Name) ready"
}
