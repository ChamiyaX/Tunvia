# SPDX-License-Identifier: GPL-3.0-or-later
<#
The parts of the SPEC section 15 matrix that can be automated. RUN IN A VM WITH A SNAPSHOT.
1. Install Tunvia, add your own server and connect.
2. Open PowerShell as administrator in the VM and run:  .\smoke.ps1
   Add -ServerIp to compare the public IP, and -NormalOnly when no XHTTP server is in use.
#>
[CmdletBinding()]
param([string]$ServerIp, [switch]$NormalOnly)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$script:failed = 0
$dir = Join-Path $env:ProgramFiles 'Tunvia'
$data = Join-Path $env:ProgramData 'Tunvia'

function Test-Step([string]$Name, [scriptblock]$Body) {
  try { $ok = [bool](& $Body) } catch { $ok = $false; Write-Host "      $($_.Exception.Message)" }
  if ($ok) { Write-Host "PASS  $Name" -ForegroundColor Green } else { Write-Host "FAIL  $Name" -ForegroundColor Red; $script:failed++ }
}
function Wait-For([int]$Seconds, [scriptblock]$Body) {
  $end = (Get-Date).AddSeconds($Seconds)
  while ((Get-Date) -lt $end) { try { if (& $Body) { return $true } } catch { }; Start-Sleep -Milliseconds 500 }
  $false
}
function Get-Core([string]$Name) { @(Get-Process -Name $Name -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dir\*" }) }
function Get-PublicIp { (Invoke-RestMethod -UseBasicParsing -TimeoutSec 8 'https://api.ipify.org?format=json').ip }
function Test-Adapter { [bool](Get-NetAdapter -Name 'Tunvia' -ErrorAction SilentlyContinue | Where-Object Status -eq 'Up') }

$me = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'Run as administrator.' }

Test-Step 'service runs as LocalSystem from Program Files' {
  $s = Get-CimInstance Win32_Service -Filter "Name='TunviaService'"
  $s.State -eq 'Running' -and $s.StartName -eq 'LocalSystem' -and $s.PathName -like "*$dir\tunvia-service.exe*"
}
Test-Step 'the app does not run as administrator' {
  # Reading the elevation of another process needs a token; a medium-level app has no elevated parent.
  $p = Get-CimInstance Win32_Process -Filter "Name='tunvia.exe'"
  $p -and (Get-CimInstance Win32_Process -Filter "ProcessId=$($p[0].ParentProcessId)").Name -notmatch 'consent|msiexec'
}
Test-Step 'data folder is for SYSTEM and Administrators only' {
  $acl = Get-Acl $data
  $names = $acl.Access | ForEach-Object { $_.IdentityReference.Translate([Security.Principal.SecurityIdentifier]).Value }
  $acl.AreAccessRulesProtected -and -not ($names | Where-Object { $_ -notin 'S-1-5-18', 'S-1-5-32-544' })
}
Test-Step 'adapter is up' { Test-Adapter }
Test-Step 'internet works through the tunnel' { $script:vpnIp = Get-PublicIp; Write-Host "      public IP: $vpnIp"; -not $ServerIp -or $vpnIp -eq $ServerIp }
Test-Step 'control API answers on 127.0.0.1 only' {
  $ids = (Get-Core 'sing-box').Id
  -not (Get-NetTCPConnection -State Listen -ErrorAction SilentlyContinue | Where-Object { $_.OwningProcess -in $ids -and $_.LocalAddress -notin '127.0.0.1', '172.19.0.1', 'fdfe:dcba:9876::1' })
}
if ($NormalOnly) { Test-Step 'xray.exe is not running' { (Get-Core 'xray').Count -eq 0 } }
elseif ((Get-Core 'xray').Count) {
  Test-Step 'ending xray.exe: it restarts by itself' {
    $old = (Get-Core 'xray')[0].Id; Stop-Process -Id $old -Force
    Wait-For 20 { $n = Get-Core 'xray'; $n.Count -and $n[0].Id -ne $old }
  }
}
Test-Step 'ending sing-box.exe: it restarts by itself' {
  $old = (Get-Core 'sing-box')[0].Id; Stop-Process -Id $old -Force
  (Wait-For 30 { $n = Get-Core 'sing-box'; $n.Count -and $n[0].Id -ne $old -and (Test-Adapter) }) -and (Wait-For 15 { Get-PublicIp })
}
Test-Step 'ending the service: the core ends and the internet works' {
  Stop-Process -Name 'tunvia-service' -Force
  (Wait-For 5 { (Get-Core 'sing-box').Count -eq 0 -and (Get-Core 'xray').Count -eq 0 }) -and (Wait-For 15 { Get-PublicIp }) -and -not (Test-Adapter)
}
Test-Step 'Windows starts the service again' { Wait-For 40 { (Get-Service TunviaService).Status -eq 'Running' } }
Write-Host "`n$script:failed failed. Continue with docs\test-checklist.md."
exit $script:failed
