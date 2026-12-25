# SPDX-License-Identifier: GPL-3.0-or-later
# Downloads the rule files from pinned commits. To update: change the commit and the hash together.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$out = Join-Path (Split-Path -Parent $PSScriptRoot) 'resources\rules'
New-Item -ItemType Directory -Force $out | Out-Null
$rules = @(
  @{ File = 'geosite-category-ads-all.srs'; Url = 'https://raw.githubusercontent.com/SagerNet/sing-geosite/ed62e028649df8e8120d5b304e268417768c1089/geosite-category-ads-all.srs'; Sha256 = '2e4cb012fde154b548ec755396c8eb84f345664201ffb986f123216b3ac91969' },
  @{ File = 'geoip-lk.srs'; Url = 'https://raw.githubusercontent.com/SagerNet/sing-geoip/c948ee42f8a031c96bda72b172dc97a9906083d5/geoip-lk.srs'; Sha256 = 'bfd5283f3532d5423df724f36eb88824c85fdace2b3ce175341559dea2a0e05d' }
)
foreach ($r in $rules) {
  $tmp = Join-Path $out ($r.File + '.tmp')
  Invoke-WebRequest -UseBasicParsing -Uri $r.Url -OutFile $tmp
  $hash = (Get-FileHash -Algorithm SHA256 $tmp).Hash.ToLowerInvariant()
  if ($hash -ne $r.Sha256) { Remove-Item -Force $tmp; throw "$($r.File): SHA-256 mismatch, got $hash" }
  Move-Item -Force $tmp (Join-Path $out $r.File)
  Write-Host "$($r.File) ready"
}
