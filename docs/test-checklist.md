# Manual test checklist

Use a VM with a snapshot, once with Windows 10 22H2 and once with Windows 11, signed in as a
**standard user**. Do these in order. `scripts/smoke.ps1` covers the lines that end in *(smoke)*.

## First: is it safe?

1. [ ] `scripts/two-core.ps1` passes with your own XHTTP link (Phase 2b). **Stop here if it fails.**
2. [ ] Install. There is one permission prompt. Connect: there is no prompt.
3. [ ] Quit Tunvia. The internet works.

## Connections

- [ ] Each protocol against your own server: connected, and the public IP is the server's
- [ ] XHTTP with TLS, with Reality, and with a custom SNI
- [ ] Automatic choice with both kinds of server switches when one is turned off
- [ ] DNS leak test in Everything mode: your internet provider's resolvers do not appear
- [ ] Smart mode: a `.lk` site goes direct and a foreign site goes through the server
- [ ] Block ads: an ad domain fails to load
- [ ] Wrong UUID: "This server isn't answering" within 15 s, and the internet works
- [ ] Only normal servers in use: `xray.exe` is not running *(smoke, -NormalOnly)*
- [ ] XHTTP connected and idle for 5 minutes: `xray.exe` CPU is near 0%

## Connection modes

- [ ] Proxy: a browser set to 127.0.0.1:2080 shows the server's IP, and other programs do not
- [ ] System proxy: Edge shows the server's IP. After disconnecting, Windows' proxy page is as before
- [ ] The same with a proxy already set by hand in Windows: it returns
- [ ] System proxy, then power off the VM: after signing in, the internet works before Tunvia opens
- [ ] System proxy, then end `tunvia.exe`: pages still load. Open it and disconnect: the proxy is gone
- [ ] System proxy, then uninstall: the Windows proxy is as before
- [ ] Another PC on the network cannot use port 2080
- [ ] Switch between the three modes while connected: connected again each time
- [ ] Speed on Home is close to what Task Manager shows during a download

## Editing

- [ ] Change the address of a server from a subscription, update the subscription: the change is still there
- [ ] Undo my changes: it connects as before
- [ ] Rename a subscription and update it: the new name stays

## Custom SNI / host

- [ ] Custom SNI on your own server: connects, and Wireshark shows the new SNI
- [ ] Replace the server's certificate with one that is not valid: refused
- [ ] Renew the certificate with a new key: reconnecting works by itself after one retry
- [ ] Update the subscription: the custom value is still there
- [ ] Reality server with a name it does not allow: a clear message
- [ ] Reset: the original values return

## Things going wrong

- [ ] Sleep for 10 minutes, then wake: working within 10 s
- [ ] Wi-Fi → mobile hotspot → Ethernet: working within 10 s each time
- [ ] End `xray.exe`, `sing-box.exe` and `tunvia-service.exe` *(smoke)*
- [ ] End `tunvia.exe`: the VPN stays up, and reopening shows the right state and time
- [ ] Power off the VM while connected: the internet works after starting, before Tunvia opens
- [ ] Clock 10 minutes wrong, with a VMess server: "Your PC's clock is wrong"
- [ ] Mobile hotspot on: "Mobile hotspot or internet sharing is blocking the VPN"
- [ ] Tailscale exit node or another VPN on: "Another VPN is on"
- [ ] WSL or Hyper-V installed, no sharing: **no** false "sharing" message
- [ ] Rename `sing-box.exe`: "Antivirus may have removed part of Tunvia"

## Security

- [ ] A second standard user cannot read the first user's servers
- [ ] A standard user cannot open `C:\ProgramData\Tunvia`
- [ ] Install to `D:\Tunvia`: the helper refuses to register

## Install

- [ ] Upgrade while connected: all three programs are the new version afterwards
- [ ] Repair in Settings after stopping the service
- [ ] Uninstall: no service, no adapter, no route, no `C:\ProgramData\Tunvia`
- [ ] Uninstall asks before deleting saved servers

## Look and feel

- [ ] Works by keyboard, with Narrator, at 200% scaling, and in a contrast theme
- [ ] 1,000 servers scroll smoothly
- [ ] A second Sinhala speaker has read all the text

## Measure

| | Target | Windows 10 | Windows 11 |
|---|---|---|---|
| Window visible after launch | under 1 s | | |
| Connect, on a healthy server | under 3 s | | |
| UI process memory, without WebView2 | under 60 MB | | |
| CPU while idle and connected | under 1% | | |
| Memory growth over 24 hours | none | | |

## Own rules and the server card

- [ ] Card: the right flag, a hidden address, protocol; the measure button gives a time
- [ ] Only these apps: a chosen browser uses the server, another one does not
- [ ] All except these: the other way round
- [ ] A direct site and a blocked site, in VPN and in System proxy mode
- [ ] Each DNS choice opens sites
- [ ] Diagnostics contain no site names
- [ ] Animations: off, connecting, connected, disconnect, problem; none with "Animation effects" off in Windows
