# Test results

## 25 December 2026, Windows 11 Pro 10.0.26200 in Hyper-V

Installed app, driven through its own window. The account was an administrator, with the app itself
not elevated. The servers were our own sing-box and Xray inside the same VM, so the public IP does
not change; the server's log showed which connections arrived.

Passed:

- VPN over Shadowsocks, VLESS with WebSocket, VMess, Trojan, Hysteria2, TUIC, Reality, and XHTTP with Reality
- Everything mode: no DNS packet left the network card (with a control capture without the VPN)
- Smart: `.lk` direct, others through the server. Block ads
- Proxy, System proxy and VPN, and switching between them. A proxy set by hand returns
- `scripts/smoke.ps1`: all lines
- Ending `tunvia.exe`; server off; clock 10 minutes wrong; missing or replaced `sing-box.exe`
- Network card off for 8 s
- Upgrade 0.1.0 to 0.1.1 while connected, silent and passive; uninstall while connected; install outside Program Files refused
- Helper service deleted, then the command behind Repair

Found and fixed: choosing Cancel at "Tunvia is running" left the helper stopped. Tested with a
silent install that was not allowed to close the app, which stops at the same place.

Memory after connecting: app 6 MB, service 4 MB, sing-box 82 MB. CPU while idle: 0%.

Found and fixed: in the VM the dark theme was light text on a white window, because the page left
its background to Mica and Windows did not draw it. The page now paints its own background. Checked
from pictures of the real window: dark, light, and System with a dark Windows.

### Own rules, server card and mode button (same day, later build)

Passed in the VM, in the installed app:

- Server card: flag, hidden address, protocol, and the measure button while connected
- Only `curl.exe`, and all except `curl.exe`: the server's log showed which program arrived
- A direct site in VPN and System proxy, compared with the same site without the rule; a blocked site in both
- Cloudflare, Google, Quad9 and AdGuard: lookups work after choosing each one
- The mode button on Home: System proxy, Proxy, VPN, connected again each time
- Diagnostics and service logs contained no site names

Not tried: the file window behind "Add an app…", and the flag with a server in another country in the
final build.

### `scripts/e2e.mjs` on a developer PC (Windows 11 Pro 10.0.26300, same day)

36 of 36 passed from a normal terminal. Started from inside a packaged (MSIX) app, the two checks
that read the Windows proxy from the registry fail: such an app gives its programs a private copy of
HKCU. Run this script from a normal terminal.

### Installer 0.1.0 as released

The 30 checks of the installed app were repeated in the VM with this exact file, and the links in
About were clicked. SHA-256: `db56456dfc7cb341cb8805aa818cfe96cc6a58a228086347f7aa315f1730764f`.

### Security check (2026-12-26)

Done by reading the code against SPEC section 7, and with tools:

- `cargo deny check` and `npm audit`: nothing found. GitHub secret scanning: no alerts
- The helper, its pipe, the app's own code, imports, updates and the installer hooks were read
- 625,082 randomly damaged inputs to the subscription and link parsers: no crash

Found and fixed: the diagnostics did not hide an address with something attached, such as
`tcp:203.0.113.9:443`, or the Windows user name in the path of a program. 0.1.0 has this fault.

Not done: attacks on the installed app in the VM (pipe, folder permissions, replaced core, control API).

### Installer 0.1.1

Installed over 0.1.0 in the VM with this exact file. SHA-256: `4f9f0561eeb4eb6b068c7f65f5fc65dd435b0d6ee1e9317e5d9e0c3928885a71`.
30 of 32 checks passed at first. In "all except curl.exe", one PowerShell request reached the server but
timed out; ten more requests all passed. The other check found no program from a user's folder in
the log, so it proved nothing; repeated with such a program, the user name and all addresses were hidden.
