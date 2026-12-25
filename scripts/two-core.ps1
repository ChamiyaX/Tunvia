# SPDX-License-Identifier: GPL-3.0-or-later
<#
Phase 2b: proves that sing-box and Xray work together. RUN THIS IN A VM WITH A SNAPSHOT.
Needs an administrator PowerShell, because it creates a TUN adapter.

On the development PC:  cargo build --release -p tunvia-core --example gen_config
Copy into one folder in the VM: gen_config.exe, sing-box.exe, xray.exe, the rules folder, this script.
Then run:  .\two-core.ps1 -Folder C:\tunvia-test
It asks for the link with hidden typing. The link is never printed and the configs are deleted.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Folder, [int]$IdleSeconds = 30)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$me = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'Run as administrator.' }
$Folder = (Resolve-Path $Folder).Path
$sing = Join-Path $Folder 'sing-box.exe'; $xrayExe = Join-Path $Folder 'xray.exe'; $gen = Join-Path $Folder 'gen_config.exe'
foreach ($f in $sing, $xrayExe, $gen, (Join-Path $Folder 'rules')) { if (-not (Test-Path $f)) { throw "Missing: $f" } }

$work = Join-Path $env:TEMP ('tunvia-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $work | Out-Null
Copy-Item -Recurse (Join-Path $Folder 'rules') $work
$bytes = New-Object byte[] 32
$rng = [Security.Cryptography.RandomNumberGenerator]::Create(); $rng.GetBytes($bytes)
$secret = -join ($bytes | ForEach-Object { $_.ToString('x2') })
$api = Get-Random -Minimum 20000 -Maximum 30000
$socks = Get-Random -Minimum 30001 -Maximum 40000
$headers = @{ Authorization = "Bearer $secret" }
$procs = @(); $failed = $false

function Get-PublicIp { (Invoke-RestMethod -UseBasicParsing -TimeoutSec 15 'https://api.ipify.org?format=json').ip }
function Show-Result([string]$Name, [bool]$Ok) {
  if ($Ok) { Write-Host "PASS  $Name" -ForegroundColor Green } else { Write-Host "FAIL  $Name" -ForegroundColor Red; $script:failed = $true }
}

try {
  $before = Get-PublicIp
  $secure = Read-Host 'Paste your XHTTP server link' -AsSecureString
  $ptr = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($secure)
  try { [Runtime.InteropServices.Marshal]::PtrToStringBSTR($ptr) | & $gen $work $Folder $api $secret $socks }
  finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($ptr) }
  if ($LASTEXITCODE -ne 0) { throw 'Could not build a config from this link.' }
  $hasXray = Test-Path "$work\xray.json"
  Show-Result 'the link uses XHTTP, so Xray is needed' $hasXray

  & $sing check -c "$work\config.json" -D $work
  Show-Result 'sing-box check' ($LASTEXITCODE -eq 0)
  if ($hasXray) {
    & $xrayExe run -test -c "$work\xray.json" | Out-Null
    Show-Result 'xray run -test' ($LASTEXITCODE -eq 0)
    $x = Start-Process -PassThru -WindowStyle Hidden $xrayExe -ArgumentList 'run', '-c', "`"$work\xray.json`""
    $procs += $x
    Start-Sleep 1
  }
  $s = Start-Process -PassThru -WindowStyle Hidden $sing -ArgumentList 'run', '-c', "`"$work\config.json`"", '-D', "`"$work`""
  $procs = @($s) + $procs   # sing-box is stopped first
  $ready = $false
  foreach ($i in 1..20) {
    Start-Sleep -Milliseconds 500
    try { Invoke-RestMethod -Headers $headers "http://127.0.0.1:$api/version" | Out-Null; $ready = $true; break } catch { }
  }
  Show-Result 'control API answers within 10 s' $ready
  Start-Sleep 2

  $after = Get-PublicIp
  Show-Result 'public IP changed' ($after -ne $before)
  Write-Host "      Compare with your server's address yourself: $after"

  if ($hasXray) {
    # Loop check 1: traffic from xray.exe that reaches the TUN must leave through "direct".
    $all = (Invoke-RestMethod -Headers $headers "http://127.0.0.1:$api/connections").connections
    $loop = @($all | Where-Object { $_.metadata.processPath -like '*xray.exe' -and $_.chains[0] -ne 'direct' })
    Show-Result 'xray.exe traffic does not go back into the proxy' ($loop.Count -eq 0)
    # Loop check 2: a loop keeps the CPU busy even when nothing is happening.
    $x.Refresh(); $c1 = $x.TotalProcessorTime.TotalSeconds
    Start-Sleep $IdleSeconds
    $x.Refresh(); $cpu = 100 * ($x.TotalProcessorTime.TotalSeconds - $c1) / $IdleSeconds
    Show-Result ("xray.exe is quiet when idle ({0:N1}% of one CPU)" -f $cpu) ($cpu -lt 5)
  }
} catch {
  Write-Host "FAIL  $($_.Exception.Message)" -ForegroundColor Red; $failed = $true
} finally {
  foreach ($p in $procs) { if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue; $p.WaitForExit(5000) | Out-Null } }
  Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
  Start-Sleep 2
  try { Show-Result 'internet works after stopping' ((Get-PublicIp) -eq $before) } catch { Show-Result 'internet works after stopping' $false }
}
if ($failed) { exit 1 }
