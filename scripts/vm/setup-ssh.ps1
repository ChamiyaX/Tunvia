# Opens the test VM to SSH from the PC that hosts it. Run it INSIDE the VM, through setup-ssh.cmd.
#   -Remove  takes everything out again.
# Sign-in works with the key next to this script (tunvia-vm.pub) only; passwords are refused.
param([switch]$Remove)

$ErrorActionPreference = 'Stop'
$rule = 'Tunvia-Test-SSH'
$begin = '# BEGIN tunvia-test'
$end = '# END tunvia-test'
$ssh = Join-Path $env:ProgramData 'ssh'
$config = Join-Path $ssh 'sshd_config'
$keys = Join-Path $ssh 'administrators_authorized_keys'
$marker = Join-Path $ssh 'tunvia-installed.txt'
$sshd = Join-Path $env:WINDIR 'System32\OpenSSH\sshd.exe'

# sshd takes the first value it finds for a setting, so the block goes on top.
function Remove-Block([string]$Text) {
    $pattern = '(?s)' + [regex]::Escape($begin) + '.*?' + [regex]::Escape($end) + '\r?\n'
    [regex]::Replace($Text, $pattern, '')
}
function Add-Block([string]$Text) {
    $lines = $begin, 'PubkeyAuthentication yes', 'PasswordAuthentication no',
        'KbdInteractiveAuthentication no', 'PermitEmptyPasswords no', $end
    ($lines -join "`r`n") + "`r`n" + (Remove-Block $Text)
}
function Write-Ascii([string]$Path, [string]$Text) {
    [IO.File]::WriteAllText($Path, $Text, [Text.Encoding]::ASCII)
}
function Remove-Key([string]$Text, [string]$Key) {
    $kept = @($Text -split '\r?\n' | Where-Object { $_.Trim() -and $_.Trim() -ne $Key })
    if ($kept.Count) { ($kept -join "`r`n") + "`r`n" } else { '' }
}

# This must never open a real PC.
$computer = Get-CimInstance Win32_ComputerSystem
if ($computer.Manufacturer -ne 'Microsoft Corporation' -or $computer.Model -ne 'Virtual Machine') {
    Write-Host 'STOPPED: this is not a Hyper-V virtual machine. Nothing was changed.' -ForegroundColor Red
    exit 1
}
$me = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Write-Host 'STOPPED: administrator rights are needed. Start it with the .cmd file.' -ForegroundColor Red
    exit 1
}
$key = (Get-Content (Join-Path $PSScriptRoot 'tunvia-vm.pub') -Raw).Trim()
if ($key -notmatch '^ssh-ed25519 [A-Za-z0-9+/=]+( \S+)?$') { throw 'tunvia-vm.pub is not an ed25519 public key.' }

if ($Remove) {
    Get-NetFirewallRule -Name $rule -ErrorAction SilentlyContinue | Remove-NetFirewallRule
    if (Test-Path $keys) { Write-Ascii $keys (Remove-Key ([IO.File]::ReadAllText($keys)) $key) }
    if (Get-Service sshd -ErrorAction SilentlyContinue) {
        Stop-Service sshd
        Set-Service sshd -StartupType Manual
    }
    if (Test-Path $config) { Write-Ascii $config (Remove-Block ([IO.File]::ReadAllText($config))) }
    if (Test-Path $marker) {
        Get-WindowsCapability -Online -Name 'OpenSSH.Server*' | Where-Object State -eq 'Installed' |
            ForEach-Object { Remove-WindowsCapability -Online -Name $_.Name | Out-Null }
        Remove-Item $marker
    }
    Write-Host 'REMOVED: SSH is closed again.' -ForegroundColor Green
    exit 0
}

if (-not (Get-Service sshd -ErrorAction SilentlyContinue)) {
    Write-Host 'Installing OpenSSH Server from Windows Update. This can take several minutes...'
    $capability = Get-WindowsCapability -Online -Name 'OpenSSH.Server*' | Select-Object -First 1
    if (-not $capability) { throw 'Windows does not offer OpenSSH Server. Check the VM internet connection.' }
    Add-WindowsCapability -Online -Name $capability.Name | Out-Null
    if (-not (Get-Service sshd -ErrorAction SilentlyContinue)) {
        throw 'OpenSSH Server is not ready. Restart the VM and run this again.'
    }
    New-Item -ItemType Directory -Force $ssh | Out-Null
    Write-Ascii $marker "Installed by the Tunvia test setup`r`n"
}

# Windows' own rule lets any address in. Replace it before the service starts.
Get-NetFirewallRule -Name 'OpenSSH-Server-In-TCP' -ErrorAction SilentlyContinue | Disable-NetFirewallRule
Get-NetFirewallRule -Name $rule -ErrorAction SilentlyContinue | Remove-NetFirewallRule

# The first start writes sshd_config and the host keys.
if (-not (Test-Path $config)) { Start-Service sshd; Start-Sleep -Seconds 2 }
Write-Ascii $config (Add-Block ([IO.File]::ReadAllText($config)))

$old = if (Test-Path $keys) { [IO.File]::ReadAllText($keys) } else { '' }
Write-Ascii $keys ((Remove-Key $old $key) + $key + "`r`n")
# Administrators and SYSTEM only (by SID, so it works in any language); sshd ignores the file otherwise.
& icacls.exe $keys /inheritance:r /grant '*S-1-5-32-544:F' '*S-1-5-18:F' | Out-Null
if ($LASTEXITCODE) { throw 'Could not protect the key file.' }

& $sshd -t
if ($LASTEXITCODE) { throw 'sshd does not accept its settings.' }
Set-Service sshd -StartupType Automatic
Restart-Service sshd

# LocalSubnet: on Hyper-V's Default Switch that is the host PC and its other VMs, nothing else.
New-NetFirewallRule -Name $rule -DisplayName 'Tunvia test SSH (host PC only)' -Direction Inbound `
    -Action Allow -Protocol TCP -LocalPort 22 -RemoteAddress LocalSubnet -Profile Any | Out-Null

$route = Get-NetRoute -DestinationPrefix '0.0.0.0/0' | Sort-Object { $_.RouteMetric + $_.InterfaceMetric } |
    Select-Object -First 1
$address = (Get-NetIPAddress -AddressFamily IPv4 -InterfaceIndex $route.InterfaceIndex | Select-Object -First 1).IPAddress
$print = (& ssh-keygen.exe -lf (Join-Path $ssh 'ssh_host_ed25519_key.pub')) -split ' ' | Select-Object -Index 1

Write-Host ''
Write-Host 'READY. These three lines are needed to connect:' -ForegroundColor Green
Write-Host "  user: $env:USERNAME"
Write-Host "  ip:   $address"
Write-Host "  host: $print"
