# Tunvia

A Windows app that takes a subscription link or a server link and connects the whole PC through it.
It is a client only: bring your own server or subscription.

**Status: early test version.** It works in our Windows 11 test machine
([what was tested](docs/test-results.md)). Not tried yet: Windows 10, sleep, a standard user account
and long use.

- VLESS (Reality, Vision, XHTTP), VMess, Trojan, Shadowsocks, Hysteria2, TUIC v5, and subscriptions
- VPN for the whole PC, system proxy, or a local proxy
- Choose which apps use the VPN, sites that go direct or are blocked, and the DNS service
- English and Sinhala, light and dark

## Download

Get the installer from [Releases](https://github.com/ChamiyaX/Tunvia/releases). It has **no Windows
code signing certificate yet**, so Windows shows "Unknown publisher". Check that the file is ours:

```powershell
Get-FileHash .\Tunvia_0.1.1_x64-setup.exe
gpg --import tunvia-signing-key.asc
gpg --verify Tunvia_0.1.1_x64-setup.exe.asc Tunvia_0.1.1_x64-setup.exe
```

The first line must match `SHA256SUMS.txt`. The key's fingerprint is
`04C3 F1FA B804 E1E6 19AB  4EE6 37EB A364 8751 AABE`.

To remove Tunvia, use Settings → Apps in Windows. The helper service, the network adapter and the
service's data go with it.

## Privacy

Tunvia has no accounts, analytics or crash reports. Besides your own servers and subscriptions, it
contacts these through your connection: Cloudflare (does the connection work, and its public address
and country for the server card), Google's `gstatic.com` (measuring servers) and the DNS service you
choose. Server details are encrypted for your Windows account.

## Build

Needs Windows 10 22H2 or later (x64), Rust (MSVC), Node.js and the Visual Studio C++ Build Tools.

```powershell
npm ci
.\scripts\build.ps1
```

The installer appears in `target\release\bundle\nsis`.

| Command | What it does |
|---|---|
| `npm run dev:fake` | The interface in a browser with invented data. Ctrl+Shift+D switches states |
| `npm run screenshots` | Pictures of every state; fails when text is cut off |
| `node scripts/e2e.mjs` | Drives the real app against a local server, without a TUN adapter |
| `cargo test --workspace` | All Rust tests, including every protocol against real local servers |
| `scripts\two-core.ps1`, `scripts\smoke.ps1` | **Only in a VM**, as administrator |

[SPEC.md](SPEC.md) is the design. [docs/deviations.md](docs/deviations.md) lists where the code differs and why.

## Custom SNI / host

This is a general connection setting. Using a host name to pass other traffic through a data package
meant for one service may break your network provider's terms.

## Licence

GPL-3.0-or-later. Tunvia ships unmodified builds of sing-box and Xray-core and is not connected to or
endorsed by either project. See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
