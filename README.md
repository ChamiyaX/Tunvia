# Tunvia

A Windows app that takes a subscription link or a server link and connects the whole PC through it.
It is a client only: bring your own server or subscription.

**Status: not released.** It has not yet been tested with a real TUN adapter. Use a VM first; see
[docs/test-checklist.md](docs/test-checklist.md).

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
