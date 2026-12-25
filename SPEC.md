# Tunvia: Windows proxy/VPN client build spec

> Name: **Tunvia**. Check the domain, GitHub name and trademark (WIPO Global Brand Database, classes 9 and 42) before the first public release.
> Researched 25 December 2026. Versions in section 4 were current on that date.

## How to use this file

1. Create an empty Git repo on a **Windows 11** machine and save this file in it as `SPEC.md`.
2. Section 13 holds the coding rules. Read them before each task.
3. Run the prompts in section 14 **one phase at a time**. Do not start a phase until the previous one passes its checks.
4. Test TUN mode in a VM first (Hyper-V or VirtualBox with a snapshot). A routing bug can take the machine offline.

---

## 1. What we are building

A Windows app that takes a subscription link or a server link and connects the whole PC through it. One main button, one list of servers, very few settings.

It is a **client only**. The user brings their own server or subscription.

### Why anyone would pick it over Hiddify

Hiddify is strong and very active: 6.2.1 shipped on 22 December 2026 with a long list of additions. Competing on feature count is a losing plan. Compete on these five things:

| # | Promise | What it means in the build |
|---|---|---|
| 1 | "Connected" is true | Show Connected only after a real request succeeds *through* the tunnel |
| 2 | No admin prompt on every launch | One UAC prompt at install, then a small Windows service does the privileged work |
| 3 | Errors a normal person can act on | Every failure has a plain sentence and one button |
| 4 | Always cleans up | Crash, sleep, Wi-Fi change or uninstall never leaves the PC offline |
| 5 | Simple by default | Three main screens. Protocol internals never appear on the main screen |

### Problems seen in existing clients

| Problem | Where it was reported | Our answer |
|---|---|---|
| TUN fails on some PCs; user had to add a route by hand | hiddify-app #283 | `auto_detect_interface`, plus the post-connect check in 6.3 |
| App must be run as administrator, which the Store version could not do | Hiddify ticket #1677 | Windows service |
| One unknown field made a whole subscription fail to import | hiddify-app #2203 (v4.1.1) | Parse each server separately; skip bad ones and say how many |
| Mobile hotspot or internet sharing sends the core's traffic back into the VPN | Hiddify `docs/connection.md` | Detect IP forwarding and explain it (6.4) |
| Local privilege escalation through the helper service | CVE-2025-50505 and CVE-2026-26422 (Clash Verge Rev) | Security rules in section 7 |
| Configs hidden, weak tray control, bloat | Habr article 990292 | Real tray menu, "Copy diagnostics", small scope |

Some of those issues are old and may be fixed now. They are listed as failure modes to design against, not as claims about today's Hiddify.

---

## 2. Scope

### Version 1.0

- Add servers: paste, QR image from file or clipboard, drag a text file in, `tunvia://` link
- Subscriptions: base64 list, plain list, sing-box JSON (outbounds only)
- Protocols: VLESS (including Reality and Vision), VMess, Trojan, Shadowsocks, Hysteria2, TUIC v5
- Transports: TCP, WebSocket, gRPC, HTTP, HTTPUpgrade, **XHTTP** (VLESS, VMess and Trojan)
- Automatic server choice, or pick one by hand
- **Custom SNI / host** (required): saved host profiles, applied to one server or a whole subscription (6.6)
- Routing: **Everything** or **Smart** (LAN and Sri Lankan sites go direct)
- **Connection mode**: Proxy, System proxy or VPN (6.9)
- **Edit** a server or a subscription by hand (6.8)
- **Choose apps, sites and DNS** (6.10)
- Live speed and the total of this connection. Nothing about traffic is stored
- Block ads (off by default)
- Tray icon, start with Windows, connect on start
- Light and dark theme; English and Sinhala
- Plain-language problems and "Copy diagnostics"

### Version 1.1

- Clash YAML subscriptions
- Kill switch (see 6.5; do not advertise one before it exists)
- WireGuard (an *endpoint* in sing-box, not an outbound)

### Not doing

Accounts, built-in or free servers, a built-in SNI host list or host scanner, traffic analytics, a raw config editor, chained proxies, MITM, mobile versions.

### XHTTP servers

Official sing-box 1.14.4 has no XHTTP (SplitHTTP) transport. Tunvia therefore ships a second core, **Xray-core**, and starts it only when an XHTTP server is in use. The user never sees or chooses a core. Details are in 6.7.

---

## 3. Architecture

```
┌──────────────────────────── User session ─────────────────────────────┐
│  tunvia.exe (Tauri 2)                                                 │
│  ├─ WebView2: React UI (no network access, no secrets)                │
│  └─ Rust: parse links, fetch subscriptions, encrypted storage, tray   │
└───────────────┬───────────────────────────────────────────────────────┘
                │ Named pipe  \\.\pipe\tunvia-ipc
                │ length-prefixed JSON, typed messages only
┌───────────────▼────────────── Session 0 ──────────────────────────────┐
│  tunvia-service.exe (Windows service, LocalSystem)                    │
│  ├─ validates typed servers, BUILDS the sing-box config itself        │
│  ├─ starts, watches and stops the core                                │
│  └─ is the only thing that talks to the core's control API            │
│           │ child process inside a Job Object                         │
│  ┌────────▼─────────┐                                                 │
│  │  sing-box.exe    │ → Wintun adapter "Tunvia" → internet            │
│  └────────┬─────────┘                                                 │
│           │ SOCKS on 127.0.0.1, only for XHTTP servers                │
│  ┌────────▼─────────┐                                                 │
│  │  xray.exe        │ → internet                                      │
│  └──────────────────┘                                                 │
└───────────────────────────────────────────────────────────────────────┘
```

### Decisions and reasons

| Decision | Reason |
|---|---|
| **Tauri 2 + React + TypeScript + Tailwind** | Fits a React/TS developer; uses the WebView2 already on Windows, so no bundled browser |
| **sing-box as a separate process** | Mature, wide protocol support, `check` command validates configs, Wintun is embedded in the Windows build |
| **Xray-core only for XHTTP** | Official builds of both projects, so no dependence on a modified sing-box. Everyone else pays nothing for it |
| **Service runs the core, not the app** | TUN needs admin rights. The UI should never run as admin |
| **Service builds the config** | A raw config could make a SYSTEM process read or write any file |
| **Do not use `tauri-plugin-shell`** | The UI process never starts the core, so it does not need that permission |

---

## 4. Versions

| Part | Version | Note |
|---|---|---|
| sing-box | 1.14.4 | Latest stable tag. Do not use 1.15 alphas |
| Xray-core | v26.12.22 | Newest tag. Confirm on GitHub that it is not a pre-release; otherwise use the latest stable and rerun the 6.7 tests |
| tauri (crate) | 2.13.1 | 3.0 is alpha. `cargo add tauri` may pick it up, so pin |
| tauri-build | 2.8.1 | |
| @tauri-apps/cli / api | 2.13.1 / 2.13.0 | |
| tauri-plugin-single-instance | 2.5.5 | |
| tauri-plugin-deep-link | 2.6.3 | |
| tauri-plugin-autostart | 2.7.0 | |
| tauri-plugin-updater | 2.14.1 | |
| windows-service | 0.8.1 | Service host |
| react / vite / tailwindcss | 19.3.1 / 8.4.6 / 4.3.5 | |
| zustand / i18next | 5.1.1 / 27.2.16 | |
| @tanstack/react-virtual | 3.15.4 | Long server lists |

Minimum OS: Windows 10 22H2 x64. Add ARM64 after 1.0.

Commit `Cargo.lock` and `package-lock.json`.

### Setup

```powershell
winget install Rustlang.Rustup OpenJS.NodeJS.LTS Git.Git
winget install Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
rustup default stable-msvc
npm create tauri-app@latest tunvia -- --template react-ts
```

---

## 5. Repo layout

```
tunvia/
├─ SPEC.md  LICENSE  THIRD_PARTY_NOTICES.md
├─ Cargo.toml                    # workspace
├─ crates/
│  ├─ tunvia-core/                 # pure logic, no Windows APIs, fully unit tested
│  │  └─ src/{node.rs, links/, subscription.rs, config.rs, ipc.rs, problem.rs}
│  └─ tunvia-service/
│     └─ src/{main.rs, install.rs, pipe.rs, supervisor.rs, core_api.rs, netwatch.rs}
├─ src-tauri/
│  ├─ src/{main.rs, commands.rs, store.rs, tray.rs, ipc_client.rs}
│  ├─ binaries/                  # git-ignored, filled by scripts/fetch-core.ps1
│  ├─ windows/hooks.nsh
│  └─ tauri.conf.json
├─ src/                          # React
│  ├─ screens/{Home,Servers,Settings}.tsx
│  ├─ components/  lib/  locales/{en,si}.json  styles/tokens.css
├─ resources/rules/              # .srs files shipped with the app
├─ fixtures/{links,subscriptions,configs}/
└─ scripts/{fetch-core.ps1, fetch-rules.ps1, smoke.ps1}
```

`fetch-core.ps1` downloads `sing-box-1.14.4-windows-amd64.zip` from the official GitHub release, **checks a SHA-256 value committed in the script**, and unpacks it. It does the same for the Windows x64 zip of Xray-core, keeping only `xray.exe` and its licence. Fail the build if the hash differs.

Rule files come from the `rule-set` branches of `SagerNet/sing-geosite` (`geosite-category-ads-all.srs`) and `SagerNet/sing-geoip` (`geoip-lk.srs`). Ship them in the installer, so the first connection never depends on a download.

---

## 6. Connection engine

### 6.1 Server model

The app turns every link into this type. Only this type crosses the pipe.

```rust
pub struct Node {
    pub id: String,            // stable hash of protocol + host + port + credential
    pub name: String,          // display only, max 80 chars, control chars removed
    pub server: String,        // hostname or IP, validated
    pub port: u16,
    pub protocol: Protocol,    // enum carrying each protocol's own fields
    pub tls: Option<Tls>,      // sni, alpn, insecure, fingerprint, reality
    pub transport: Transport,  // Tcp | Ws | Grpc | Http | HttpUpgrade | Xhttp
    pub host_override: Option<HostOverride>,  // see 6.6; never merged into the fields above
}
```

Use `#[serde(deny_unknown_fields)]` on every IPC type. There must be no field anywhere that holds a file path, a command or raw JSON.

### 6.2 Config template (sing-box 1.14)

Most tutorials online use removed syntax. Do **not** generate any of these:

| Old | Status | Use instead |
|---|---|---|
| `"address": "tls://…"` in DNS servers | Removed in 1.14 | `"type": "https", "server": "…"` |
| `block` and `dns` outbounds | Removed in 1.13 | `reject` and `hijack-dns` rule actions |
| `sniff` on an inbound | Removed in 1.13 | `{"action": "sniff"}` route rule |
| `geoip` / `geosite` in routes | Removed | `rule_set` |
| `outbound` DNS rule | Deprecated | `route.default_domain_resolver` |
| `independent_cache`, `store_rdrc`, `download_detour` | Deprecated, removed in 1.16 | Leave out, or see the migration docs |

Smart mode, with ad blocking on:

```json
{
  "log": { "level": "info", "timestamp": true },
  "dns": {
    "servers": [
      { "type": "https", "tag": "dns-remote", "server": "1.1.1.1", "detour": "proxy" },
      { "type": "local", "tag": "dns-local" }
    ],
    "rules": [
      { "domain_suffix": [".lk"], "action": "route", "server": "dns-local" }
    ],
    "final": "dns-remote",
    "strategy": "ipv4_only"
  },
  "inbounds": [
    {
      "type": "tun",
      "tag": "tun-in",
      "interface_name": "Tunvia",
      "address": ["172.19.0.1/30", "fdfe:dcba:9876::1/126"],
      "mtu": 1500,
      "auto_route": true,
      "strict_route": true,
      "stack": "mixed"
    }
  ],
  "outbounds": [
    {
      "type": "selector", "tag": "proxy",
      "outbounds": ["auto", "n-1"], "default": "auto",
      "interrupt_exist_connections": true
    },
    {
      "type": "urltest", "tag": "auto", "outbounds": ["n-1"],
      "url": "https://www.gstatic.com/generate_204",
      "interval": "5m", "tolerance": 50
    },
    {
      "type": "vless", "tag": "n-1",
      "server": "server.example.com", "server_port": 443,
      "uuid": "bf000d23-0752-40b4-affe-68f7707a9661",
      "tls": {
        "enabled": true, "server_name": "server.example.com",
        "utls": { "enabled": true, "fingerprint": "chrome" }
      },
      "transport": {
        "type": "ws", "path": "/ws",
        "headers": { "Host": "server.example.com" }
      }
    },
    { "type": "direct", "tag": "direct" }
  ],
  "route": {
    "rules": [
      { "action": "sniff" },
      { "protocol": "dns", "action": "hijack-dns" },
      { "ip_is_private": true, "action": "route", "outbound": "direct" },
      { "rule_set": ["ads"], "action": "reject" },
      { "domain_suffix": [".lk"], "action": "route", "outbound": "direct" },
      { "rule_set": ["geoip-lk"], "action": "route", "outbound": "direct" }
    ],
    "rule_set": [
      { "type": "local", "tag": "ads", "format": "binary", "path": "rules/geosite-category-ads-all.srs" },
      { "type": "local", "tag": "geoip-lk", "format": "binary", "path": "rules/geoip-lk.srs" }
    ],
    "final": "proxy",
    "auto_detect_interface": true,
    "default_domain_resolver": "dns-local"
  },
  "experimental": {
    "cache_file": { "enabled": true, "path": "cache.db" },
    "clash_api": {
      "external_controller": "127.0.0.1:PORT",
      "secret": "RANDOM_32_BYTES_HEX",
      "access_control_allow_origin": ["http://127.0.0.1"]
    }
  }
}
```

**Everything mode:** remove the two `.lk` rules (DNS and route), the `geoip-lk` rule and its rule set.
**Ad blocking off:** remove the `ads` rule and its rule set.

Notes:

- Tags are always `n-1`, `n-2` and so on. Never put a user-supplied server name in a tag or URL path.
- The `rules/` paths are relative to the folder given with `-D`. The service copies the installed rule files from `Program Files` into its protected folder at start.
- `ipv4_only` avoids slow failures on servers without IPv6. The TUN still has an IPv6 address, so IPv6 traffic does not go around it.
- In Smart mode the ISP can see `.lk` lookups. Say this in the setting's description.
- `strict_route` can disturb VirtualBox and similar apps. Provide an off switch under Settings → Troubleshooting.
- If `mixed` misbehaves on a PC, offer `gvisor` in the same place.

**Status of this template:** every field name was checked against the sing-box 1.14.4 source. It has *not* been run through the binary or tested on Windows. The first job in phase 2 is `sing-box check` on it.

### 6.3 Connect sequence

```
Off → Starting → Checking → On
         │           │        │
         └───────────┴────────┴──→ Problem(kind)      Any state → Stopping → Off
```

1. Service validates the servers and picks a free loopback port and a new random secret.
2. Service writes `config.json` to its protected folder and runs `sing-box check -c config.json -D <dir>`.
3. Service starts `sing-box run` in a Job Object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
4. Wait up to 10 s for `GET /version` on the control API → **Checking**.
5. Call `GET /proxies/proxy/delay?url=…&timeout=5000`. Also make one normal HTTPS request from the service, which must travel through the TUN.
6. Both succeed → **On**. The first fails → `ServerUnreachable`. Only the second fails → `TunnelNotCarryingTraffic`.
7. On any failure, stop the core. Never leave a dead tunnel up.

One connect runs at a time. Pressing the button while starting cancels it. Every attempt has a number, and late events from an older attempt are ignored.

**Stopping:** attach to the core's console and send CTRL+BREAK, wait 3 s, then end the Job Object.

**Unexpected exit:** restart after 1, 3 and 9 s. Then stop and show `CoreCrashed`. Reset the counter after 5 minutes of stable running.

**Sleep and network change:** handle the service's power events and `NotifyIpInterfaceChange`. Wait 2 s for things to settle, rerun step 5, and restart the core only if it fails.

### 6.4 Problems and wording

| Kind | Detected by | Message | Button |
|---|---|---|---|
| `NoInternet` | No default route | You're offline. Check your Wi-Fi or cable. | Try again |
| `ServerUnreachable` | Delay test fails | This server isn't answering. | Try another server |
| `SubscriptionExpired` | `expire` is in the past, or usage ≥ total | This subscription has ended or run out of data. | Update subscription |
| `ClockWrong` | HTTPS `Date` header differs by more than 90 s | Your PC's clock is wrong, so secure servers refuse it. | Open time settings |
| `SharingConflict` | IP forwarding on for the active adapter | Mobile hotspot or internet sharing is blocking the VPN. | Open hotspot settings |
| `OtherVpn` | Another tunnel adapter owns the default route | Another VPN is on. Turn it off first. | Try again |
| `TunnelNotCarryingTraffic` | Step 5, second test | The server works, but Windows isn't using it. | Restart connection |
| `CoreBlocked` | File missing or access denied at start | Antivirus may have removed part of Tunvia. | Repair |
| `ServiceMissing` | Pipe cannot be opened | Tunvia's helper isn't running. | Repair |
| `CoreCrashed` | Three restarts failed | The connection keeps stopping. | Copy diagnostics |
| `PortInUse` | The local proxy port cannot be opened (6.9) | Another program is using port N. | Open settings |

Never turn off the user's hotspot or change the clock automatically.

### 6.5 About the kill switch

`strict_route` is **not** a kill switch. sing-box adds its Windows firewall (WFP) filters in a *dynamic* session, which Windows removes when the process ends. If the core crashes, traffic goes out normally.

A real kill switch needs our own WFP filters, owned by the service: block everything except the core, loopback, DHCP and optionally LAN. Build it in 1.1 with its own tests and a guaranteed way to remove it.

### 6.6 Custom SNI / host (required for 1.0)

The user can change three separate values. Treating them as one "bug host" box is the usual reason this feature fails, so keep them apart in the data and in the config builder.

| Value | What it is | sing-box field |
|---|---|---|
| **SNI** | Name sent in the TLS handshake | `tls.server_name` |
| **Host** | HTTP `Host` header inside the connection | `ws`: `transport.headers.Host` · `httpupgrade`: `transport.host` · `http`: `transport.host[]` |
| **Address** | Where the TCP/UDP connection really goes | `server` |

```rust
#[serde(deny_unknown_fields)]
pub struct HostOverride {
    pub sni: Option<String>,
    pub host: Option<String>,
    pub address: Option<String>,   // hostname or IP; the port never changes
    pub trust: Trust,
}

pub enum Trust {
    Normal,                        // certificate must match the name sent
    Pinned { sha256: [u8; 32] },   // certificate key must match this value
    Unverified,                    // accepts any certificate; needs explicit consent
}

pub struct HostProfile { pub id: String, pub name: String, pub value: HostOverride }  // app side only
```

#### Rules

- An empty field means "keep the server's own value". Never copy SNI into Host silently.
- When the original link has no Host and the user sets only an SNI, write the **original** SNI or server name into Host. WebSocket would otherwise use the server address, and HTTPUpgrade would use the new SNI.
- Precedence: server's own override → subscription's host profile → original link.
- Store overrides apart from servers, keyed by `Node.id`. The id is made from the **original** values, so a subscription update keeps the override.
- Validate: a hostname (IDN converted to punycode) or an IP, 253 characters at most, no scheme, path, port, spaces or control characters. If someone pastes `https://example.com/x`, offer `example.com`.
- An SNI cannot be an IP address.

#### What works with what

| Server type | SNI | Host | Address |
|---|---|---|---|
| WebSocket / HTTPUpgrade / HTTP with TLS | Yes | Yes | Yes |
| WebSocket / HTTPUpgrade / HTTP without TLS | Hidden | Yes | Yes |
| gRPC with TLS | Yes | Hidden: gRPC takes its authority from the SNI | Yes |
| XHTTP with TLS (see 6.7) | Yes | Yes | Yes |
| Plain TCP with TLS (VLESS, Trojan) | Yes | Hidden | Yes |
| Reality | Yes, with a warning: only names allowed in the server's `serverNames` work | Hidden | Yes |
| Hysteria2 / TUIC | Yes | Hidden | Yes |
| Shadowsocks, no TLS | Hidden | Hidden | Yes |

Changing these values works only if the server or CDN accepts them. A CDN normally routes by SNI and Host, so an unknown name there will fail.

#### Certificates

With a changed SNI, the server's certificate usually no longer matches the name, and the connection fails. Most clients fix that with `insecure: true`, which lets anyone on the network impersonate the server. Use a pin instead:

1. When the user saves a custom SNI, the app connects once to the original address with the **original** name and full certificate checking.
2. If that succeeds, store the SHA-256 of the certificate's public key as `Pinned`.
3. Build the config with `tls.certificate_public_key_sha256` (base64). sing-box then checks that key instead of the name.
4. If the pin later fails, repeat step 1. The server may have renewed its key. Accept a new pin only after a full check succeeds.
5. If step 1 is impossible (self-signed certificate or blocked network), offer **Paste a pin** or **Connect without checking**. The second shows a warning and marks the server "Not verified".

Never set `insecure` automatically. Skip this for Reality, which verifies the server by its own public key.

Example: custom SNI, original Host kept, key pinned:

```json
{
  "type": "vless", "tag": "n-1",
  "server": "server.example.com", "server_port": 443,
  "uuid": "bf000d23-0752-40b4-affe-68f7707a9661",
  "tls": {
    "enabled": true,
    "server_name": "custom.example.net",
    "certificate_public_key_sha256": ["BASE64_SHA256_OF_PUBLIC_KEY="],
    "utls": { "enabled": true, "fingerprint": "chrome" }
  },
  "transport": {
    "type": "ws", "path": "/ws",
    "headers": { "Host": "server.example.com" }
  }
}
```

#### Test button

**Test** runs the short-lived core from section 10 (no TUN) and reports the first step that failed:

| Result | Message |
|---|---|
| Address not reached | Can't reach this address. |
| TLS failed | The server refused this SNI. |
| Certificate or pin mismatch | The server's certificate doesn't match. |
| HTTP 4xx/5xx on upgrade | The server refused this host. |
| Works | Works · 84 ms |

#### Responsible use

This is a general setting, like the one in other clients. Ship it with no host lists, no mobile-package presets and no scanner. Add one line in the README: using a host name to pass other traffic through a data package meant for one service may break the network provider's terms.

### 6.7 XHTTP through Xray-core

```
apps → TUN → sing-box ─┬─ normal server ──────────────→ internet
                       └─ SOCKS 127.0.0.1:P → xray.exe → XHTTP server
```

sing-box always owns the TUN, DNS, routing, server choice and traffic numbers. Xray only carries XHTTP connections. Home, latency tests, Smart mode and automatic choice work the same for both kinds of server.

#### Choosing the core

```rust
pub fn engine(node: &Node) -> Engine {
    match node.transport {
        Transport::Xhttp { .. } => Engine::Xray,
        _ => Engine::SingBox,
    }
}
```

- No XHTTP server in the connection: `xray.exe` is never started.
- One or more: one Xray process, with one SOCKS port per XHTTP server. Use at most 50 XHTTP servers per connection, always including the selected one. Tell the user if some were left out.

#### What sing-box needs

For each XHTTP server, use this outbound in place of the real one. It keeps the normal `n-…` tag, so nothing else changes:

```json
{
  "type": "socks", "tag": "n-2", "version": "5",
  "server": "127.0.0.1", "server_port": 41002,
  "username": "RANDOM_USER", "password": "RANDOM_32_BYTES_HEX"
}
```

Add this as the **first** route rule. Without it, Xray's own traffic goes back into the TUN and loops forever:

```json
{
  "process_path": ["C:\\Program Files\\Tunvia\\xray.exe"],
  "action": "route", "outbound": "direct"
}
```

Add this as the **first** DNS rule, listing the address of every XHTTP server. Windows may do the lookup in another process, so the process rule alone does not cover DNS:

```json
{ "domain": ["xhttp.example.com"], "action": "route", "server": "dns-local" }
```

#### Xray config

```json
{
  "log": { "logLevel": "warning", "access": "none" },
  "inbounds": [
    {
      "tag": "in-2", "listen": "127.0.0.1", "port": 41002, "protocol": "socks",
      "settings": {
        "auth": "password", "udp": true, "ip": "127.0.0.1",
        "users": [{ "user": "RANDOM_USER", "pass": "RANDOM_32_BYTES_HEX" }]
      }
    }
  ],
  "outbounds": [
    {
      "tag": "out-2", "protocol": "vless",
      "settings": {
        "address": "xhttp.example.com", "port": 443,
        "id": "bf000d23-0752-40b4-affe-68f7707a9661", "encryption": "none"
      },
      "streamSettings": {
        "network": "xhttp",
        "security": "tls",
        "tlsSettings": { "serverName": "xhttp.example.com", "fingerprint": "chrome" },
        "xhttpSettings": { "host": "xhttp.example.com", "path": "/x", "mode": "auto" }
      }
    }
  ],
  "routing": {
    "rules": [{ "inboundTag": ["in-2"], "outboundTag": "out-2" }]
  }
}
```

Current Xray rejects several things older guides show:

| Old | Now |
|---|---|
| `vnext` in a VLESS outbound | Flat fields, as above |
| `allowInsecure: true` | Removed: use `pinnedPeerCertSha256` or `verifyPeerCertByName` |
| `Host` inside `xhttpSettings.headers` | Must be `xhttpSettings.host` |
| VLESS or Trojan without TLS to a public address | Refused, unless VLESS encryption is on |

#### Reading XHTTP links

- Accept `type=xhttp` and `type=splithttp`. Read `path`, `host`, `mode`, `sni`, `alpn`, `fp`, the Reality fields, `encryption` and `extra`.
- `mode` is `auto` when missing.
- `extra` is JSON written by the provider. Copy only known fields with the right types: `xPaddingBytes`, `noGRPCHeader`, `noSSEHeader`, `scMaxEachPostBytes`, `scMinPostsIntervalMs`, and `xmux` with its number fields. Never pass it through whole.
- If `extra` has `downloadSettings`, or another field we do not copy, skip the server with the reason "uses advanced XHTTP options". Dropping a field silently would cause a connection that fails for no visible reason.

#### Custom SNI / host with XHTTP

SNI → `tlsSettings.serverName`. Host → `xhttpSettings.host`. Address → `settings.address`. All three apply with TLS; Reality keeps its warning from 6.6.

Certificate checking is easier here than in sing-box. Do not use the public-key pin from 6.6:

| `Trust` | Xray setting |
|---|---|
| `Normal`, own SNI | Nothing extra |
| Custom SNI (default) | `verifyPeerCertByName` = the **original** server name. The certificate is still fully checked |
| Self-signed certificate | `pinnedPeerCertSha256` = SHA-256 of the **whole certificate**, in hex. This differs from sing-box, which uses the public key in base64. Store it as a separate `Trust` variant |
| `Unverified` | Not possible in Xray. Hide **Connect without checking** and offer **Paste a pin** |

#### Running both

1. Pick free loopback ports and new random SOCKS credentials on every start. Without a password, any program on the PC could use the tunnel.
2. Run `xray run -test -c xray.json`, then start Xray, then sing-box.
3. Put both in the same Job Object. Stop sing-box first, then Xray.
4. If Xray crashes, restart it alone with the 6.3 timing; other servers keep working. After three failures, show `CoreCrashed`.
5. All section 7 rules apply to `xray.exe` too: fixed path, compiled-in hash, protected config folder, redacted logs.

**Status:** field names were checked against the Xray-core and sing-box source. The two-core setup has *not* been run. Phase 2 must prove it on a real Windows machine before the interface is built.

---

### 6.8 Editing by hand

A form with fields, never a raw config. It is built and checked in `tunvia-core::edit`.

- The protocol of a server cannot be changed. Settings the form does not show are kept.
- The window never receives an ID, a password or a subscription link. Those fields start empty, and empty means "keep the current one".
- `Node.id` stays the same, so the choice, a custom host and later updates still find the server.
- An edit survives a subscription update. The provider's version is kept beside it for **Undo my changes**. Adding the same link again also brings the original back.
- A pin the app captured (6.6) is dropped with every edit and captured again.
- An edit can keep `insecure` from the link, but can never turn it on.
- A subscription can be renamed, and given a new link. The new link is saved only when it returns servers. `http://` asks first.

### 6.9 Connection modes

| Mode | What it does | Who uses the connection |
|---|---|---|
| VPN (default) | TUN adapter, as in 6.2 | Every program |
| System proxy | Local proxy, and the app sets it as the Windows proxy of the current user | Browsers and programs that follow the Windows proxy |
| Proxy | Local proxy only | Programs the user sets up |

- The local proxy is one `mixed` inbound (HTTP and SOCKS) on **127.0.0.1**, port 2080 by default. It is never opened to the network. It has no password, because the Windows proxy cannot hold one, so any program on this PC can use it.
- Without a TUN, the "other VPN" and "sharing" checks do not apply. Step 5 of 6.3 sends its second request through the local proxy.
- The **app** sets the Windows proxy, because the service runs as SYSTEM and has no user settings.
- The settings from before are saved (DPAPI) *before* anything changes. They return on disconnect, on any problem, on quit, and when the helper is lost. They are not restored over a proxy that somebody else has set since.
- A `RunOnce` entry runs `tunvia.exe --restore-proxy` at the next sign-in, for a power cut or shutdown while connected. The uninstaller runs it too. It does nothing while the proxy still answers.
- Neither proxy mode protects programs that ignore the proxy. The Home screen says who uses the connection whenever the mode is not VPN.

### 6.10 The user's own rules

Under **Settings → Advanced**. Everything starts empty. Tunvia never offers a ready-made list of sites.

| Setting | Rule | Works in |
|---|---|---|
| Apps: only these / all except these | `process_path_regex` on the file name | VPN |
| Sites that never go through the server | `domain` + `domain_suffix` → `direct`, and their DNS → `dns-local` | All modes |
| Blocked sites | `domain` + `domain_suffix` → `reject`, for DNS too | All modes |
| DNS: Cloudflare, Google, Quad9, AdGuard | The address of `dns-remote`, always through the server | All modes |

- An app is a **file name** such as `chrome.exe`, never a path (section 7, rule 1). Upper and lower case do not matter. The pattern says so itself, which `process_name` does not.
- "Only these" with an empty list means every app. "Only these" also includes `tunvia-service.exe`, so that step 5 of 6.3 checks the tunnel.
- At most 200 entries in each list. The service checks every entry again and refuses the message if one is wrong.
- Order: the cores, sniffing, DNS, private addresses, blocked sites, direct sites, apps, Smart.
- Logs and diagnostics contain only how many entries there are.
- **DNS lookups of every app go through the server**, also for apps that do not use the VPN, because Windows makes them in one shared service.

### 6.11 Where the connection comes out

After connecting, and when the server changes, the service asks `https://1.1.1.1/cdn-cgi/trace` through the connection for the public address and country. The app hides the middle of the address (`203.*.*.161`) before the window gets it. Neither is saved or logged. Without an answer after three tries, Home shows a globe and no address.

---

## 7. Security rules (must pass before any release)

Earlier clients in this category shipped serious holes in exactly this part. CVE-2025-50505 let any local user pass a program path to an unauthenticated service, which then ran it with high privileges.

1. The service **never** accepts a path, command line, environment variable or raw config.
2. The path of each core (`sing-box.exe`, `xray.exe`) is fixed: next to `tunvia-service.exe`, in `Program Files`. Check its SHA-256 against a value compiled into the service before every start.
3. Pipe access: SYSTEM and the interactive user only. Use `PIPE_REJECT_REMOTE_CLIENTS` and `FILE_FLAG_FIRST_PIPE_INSTANCE`.
4. The service checks that the connecting process is `tunvia.exe` in the install folder. The app checks that the pipe's server process is our service.
5. Message limit 1 MB, server limit 2,000, 5 s read timeout.
6. The service's folder, `C:\ProgramData\Tunvia`, is writable only by SYSTEM and Administrators. Set that ACL explicitly, and refuse to use the folder if it is a link or has another owner.
7. The control API listens on 127.0.0.1 only, with a new port and secret on every start. The UI never receives the secret.
8. Subscription links and server credentials are encrypted with Windows DPAPI (`CryptProtectData`, current user).
9. The **app** downloads subscriptions, never the service. HTTPS by default, a warning for HTTP, 5 MB limit, 15 s timeout, 5 redirects.
10. Logs and diagnostics hide server addresses, UUIDs, passwords and subscription URLs.
11. A `tunvia://` link always shows a confirmation naming the host before anything is added.
12. If a link asks for `allowInsecure=1`, import it but mark the server "Not verified". Never turn it on because of a custom SNI (6.6).
13. Strict Tauri CSP, no remote content, and only the capabilities the app uses.

---

## 8. Import formats

### Links

| Link | Main fields | Watch out for |
|---|---|---|
| `vless://uuid@host:port?…#name` | `type`, `security`, `sni`, `fp`, `pbk`, `sid`, `flow`, `path`, `host`, `serviceName` | `security=reality` needs `pbk`; `flow` is only for TCP |
| `vmess://base64(json)` | `add`, `port`, `id`, `aid`, `scy`, `net`, `host`, `path`, `tls`, `sni` | `port` and `aid` can be strings or numbers |
| `trojan://password@host:port?…#name` | same TLS and transport fields | Password is percent-encoded |
| `ss://…` | method, password | Two forms: base64 user info, or everything in base64 |
| `hysteria2://` and `hy2://` | `sni`, `insecure`, `obfs`, `obfs-password` | Port ranges such as `443,5000-6000` map to `server_ports` |
| `tuic://uuid:password@host:port?…` | `congestion_control`, `udp_relay_mode`, `alpn`, `sni` | v5 only |

Parser rules: accept standard and URL-safe base64, with or without padding; accept IPv6 in brackets; decode Sinhala and emoji names; ignore unknown parameters; never panic.

### Subscriptions

Detect the format from the content, not the content type: JSON object → sing-box; otherwise try base64; otherwise read lines.

For sing-box JSON, read `outbounds` only and convert them to `Node`. Ignore every other section.

Read these response headers when present:

- `subscription-userinfo: upload=…; download=…; total=…; expire=…`
- `profile-title` (may start with `base64:`)
- `profile-update-interval` (hours; default 12)

Import what works and report the rest: **"Added 18 servers. 2 couldn't be read."** If an update returns no usable servers, keep the old list.

---

## 9. Interface

### Principles

- The window answers one question: *am I connected?*
- One primary action on each screen.
- No protocol names, ports or JSON outside "Server details", "Edit", "Advanced", the server card on Home, and the address shown in Proxy mode.
- Colour is never the only signal; each state also has words.

### Window

400 × 640, resizable from 360 × 560. Native title bar and a solid `--bg` background. No Mica: where Windows does not draw it (remote desktop, a VM, no graphics driver) the window is white, and the dark theme cannot be read. Closing the window keeps the app in the tray; explain this once.

### Home

```
┌──────────────────────────────────────┐
│ Tunvia                           ⚙   │
│                                   ┌──┤
│                                   │⇅ │   connection mode (6.9)
│                                   └──┤
│              ╭────────╮              │
│              │   ⏻    │              │   120 px button
│              ╰────────╯              │
│              Connected               │   20 px semibold
│              00:42:10                │   13 px muted
│                                      │
│ ┌────────────────┬─────────────────┐ │
│ │   ↓ Download   │    ↑ Upload     │ │   only when connected
│ │    4.2 MB/s    │    310 KB/s     │ │
│ │ 1.2 GB in total│ 84 MB in total  │ │
│ └────────────────┴─────────────────┘ │
│ ┌──────────────────────────────────┐ │
│ │ 🏳 Singapore 2              ◔    │ │   opens Servers; ◔ measures
│ │   203.*.*.161 · VLESS · TCP 48 ms│ │   6.11
│ └──────────────────────────────────┘ │
│       Only 2 apps use the VPN        │   only if something is left out
│ ┌────────────────┬─────────────────┐ │
│ │   Everything   │     Smart       │ │
│ └────────────────┴─────────────────┘ │
│  12.4 GB of 50 GB left · 9 days      │   only if the provider sends it
└──────────────────────────────────────┘
```

| State | Button | Text under it |
|---|---|---|
| No servers | Hidden | "Add a server to get started", with a **Paste link** button |
| Off | Outline | Not connected |
| Starting / Checking | Thin ring turning | Connecting… / Checking the connection… |
| On | Filled accent | Connected, and the time |
| Problem | Outline, danger colour | Message and button from 6.4 |

The mode button sits at the right side of the window. A click slides it open over Home with VPN, System proxy and Proxy, one line of explanation each. Choosing one closes it; so do Escape and a click elsewhere.

The flag comes from `country-flag-icons` (MIT), because Windows has no flags in its emoji. A tick on it means connected.

Animation of the button: a ring breathes slowly when off, two arcs turn in opposite directions while connecting, the accent fills the button from the middle when connected and rings then travel outwards, the fill shrinks away on disconnect, and a problem shakes it once.

### Servers

```
┌──────────────────────────────────────┐
│ ‹  Servers                     +     │
│ ┌ Search ──────────────────────────┐ │   only with 8 or more servers
│ ● Automatic                          │
│   Uses the fastest server            │
│                                      │
│ My subscription            ↻  ⋯      │
│ ○ Singapore 1                 52 ms  │
│ ○ Singapore 2                 48 ms  │
│ ○ Germany 1               No answer  │
└──────────────────────────────────────┘
```

- Choosing a server while connected switches at once through the control API, with no full reconnect.
- **+** opens: Paste link, Scan QR image, Open file. If the clipboard holds a valid link, offer it first.
- Test when the screen opens, 10 at a time. Do not reorder rows while results arrive.

### Edit

Open from **⋯ → Edit** on a server (a form) or a subscription heading (a dialog). See 6.8. A wrong value is explained under its own field. Edited servers show a small "Edited" label.

### Custom SNI / host

Open from **⋯ → Custom SNI / host** on a server or on a subscription heading. Servers using one show a small "Custom host" label.

```
┌──────────────────────────────────────┐
│ ‹  Custom SNI / host                 │
│ Use saved      [ None            ▾ ] │
│                                      │
│ SNI                                  │
│ [ server.example.com               ] │   original value as placeholder
│ Host                                 │
│ [ server.example.com               ] │   hidden when it doesn't apply
│ ▸ Change connection address          │   closed by default
│                                      │
│ Works · 84 ms                        │
│ [ Test ]                   [ Save ]  │
│ Save as profile…       Reset         │
└──────────────────────────────────────┘
```

- Saving while connected reconnects, after telling the user.
- Saved hosts can be renamed and deleted under Settings → Connection. Deleting one lists the servers that use it first.
- Applying a profile to a subscription skips servers it cannot apply to and says how many.

### Settings

| Group | Items |
|---|---|
| General | Start with Windows · Connect on start · Language · Theme |
| Connection | Saved SNI hosts · Block ads · Smart mode explanation · **Advanced** (apps, sites, DNS, local proxy port) |
| Troubleshooting | Compatibility mode (gVisor) · Strict routing · Copy diagnostics · Repair |
| About | Version · Developer (name, description, company, website, support address, country, copyright) · Licences · Source code · Check for updates |

### Tray

Different icon *shapes* for off, connecting, on and problem. Left click opens the window. Right click: Connect/Disconnect, server list (first 10), Proxy/System proxy/VPN, Everything/Smart, Quit. Quit disconnects first.

### Design tokens

```css
:root {
  --bg: #F6F7F7;  --surface: #FFFFFF;  --line: #DFE3E4;
  --text: #14181A;  --muted: #5B6468;
  --accent: #0B6E5F;  --on-accent: #FFFFFF;
  --warn: #9A5B00;  --danger: #B3261E;
  --radius: 10px;
  --font: "Segoe UI Variable Text", "Segoe UI", "Nirmala UI", sans-serif;
}
[data-theme="dark"] {
  --bg: #111415;  --surface: #1A1E20;  --line: #2B3134;
  --text: #ECEFF0;  --muted: #9BA5A9;
  --accent: #4CC9B0;  --on-accent: #0A1F1B;
  --warn: #E8B45A;  --danger: #F2857C;
}
```

Each text colour has a contrast of at least 5:1 on its background.

- Type sizes: 20, 15, 13. Weights: 400 and 600. Use tabular numbers for speed and time.
- Spacing: 4, 8, 12, 16, 24, 40.
- No gradients, glow, glass cards or shadows. Separate things with space and one thin line.
- Motion: 150 ms colour and opacity changes, the button on Home and the mode panel as described there. Token colours only, no glow. With `prefers-reduced-motion` nothing moves.
- `Nirmala UI` is the Sinhala font on Windows. Sinhala needs line height 1.6, and buttons must grow with their text.

### Words

| English | Sinhala |
|---|---|
| Connected | සම්බන්ධයි |
| Not connected | සම්බන්ධ වී නැත |
| Connecting… | සම්බන්ධ වෙමින්… |
| Servers | සර්වර් |
| Paste link | ලින්ක් එක අලවන්න |
| Everything | සියල්ල |
| Smart | ස්මාර්ට් |
| Custom SNI / host | SNI / Host වෙනස් කරන්න |
| Test | පරීක්ෂා කරන්න |
| Try again | නැවත උත්සාහ කරන්න |

Have a second Sinhala speaker review these before release.

### Accessibility

Full keyboard use, visible focus, screen reader announcements for state changes, 40 px minimum targets, and correct layout at 200% scaling and in Windows contrast themes.

---

## 10. Messages between app and service

```rust
#[serde(tag = "type", deny_unknown_fields)]
pub enum Request {
    Hello { protocol: u32 },
    Connect { nodes: Vec<Node>, selected: Option<String>, options: Options },
    Disconnect,
    Select { node_id: Option<String> },      // None = automatic
    TestLatency { node_ids: Vec<String> },
    TestNode { node: Node },                 // used by the Test button in 6.6
    Diagnostics,
}

pub struct Options {
    pub mode: ConnectionMode,   // Vpn | SystemProxy | Proxy
    pub proxy_port: u16,        // 1024 or higher; loopback only
    pub route: RouteMode,       // Everything | Smart
    pub block_ads: bool,
    pub strict_route: bool,
    pub stack: Stack,           // Mixed | Gvisor
    pub dns: Dns,               // Cloudflare | Google | Quad9 | Adguard
    pub rules: Rules,           // 6.10: apps_mode, apps, direct, blocked
}

#[serde(tag = "type")]
pub enum Event {
    State { state: State, attempt: u64 },
    Traffic { up_bps: u64, down_bps: u64, up_total: u64, down_total: u64 },  // once per second
    Active { node_id: String, latency_ms: Option<u32> },
    Latency { node_id: String, ms: Option<u32> },
    Exit { ip: IpAddr, country: Option<String> },   // 6.11
    NodeTest { node_id: String, result: NodeTestResult },
}
```

If `protocol` differs, the app shows `ServiceMissing` with **Repair**. This happens after a half-finished update.

Core control API calls the service uses:

| Need | Call |
|---|---|
| Ready check | `GET /version` |
| Traffic | `GET /traffic` (stream) |
| Current servers | `GET /proxies` |
| Switch server | `PUT /proxies/proxy` with `{"name":"n-2"}` |
| Test one / test group | `GET /proxies/{tag}/delay` · `GET /group/{tag}/delay` |

All need `Authorization: Bearer <secret>`. Testing while disconnected needs a short-lived core with no TUN inbound.

---

## 11. Installer

`tauri.conf.json` (part):

```json
{
  "bundle": {
    "targets": ["nsis"],
    "externalBin": ["binaries/tunvia-service", "binaries/sing-box", "binaries/xray"],
    "resources": { "../resources/rules": "rules" },
    "windows": {
      "webviewInstallMode": { "type": "downloadBootstrapper" },
      "nsis": {
        "installMode": "perMachine",
        "installerHooks": "./windows/hooks.nsh"
      }
    }
  }
}
```

Files in `binaries/` need the target suffix, for example `sing-box-x86_64-pc-windows-msvc.exe`.

`windows/hooks.nsh`:

```nsis
!macro NSIS_HOOK_PREINSTALL
  ${If} ${FileExists} "$INSTDIR\tunvia-service.exe"
    nsExec::ExecToLog '"$INSTDIR\tunvia-service.exe" stop --wait'
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  nsExec::ExecToLog '"$INSTDIR\tunvia-service.exe" install --start'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  nsExec::ExecToLog '"$INSTDIR\tunvia-service.exe" uninstall --wait'
!macroend
```

- The service must be stopped before files are replaced. Tauri issue #15134 describes helper programs not being updated on reinstall. Give `tunvia-service.exe` a proper version resource too.
- `install` sets automatic start and restart-on-failure. It must be safe to run twice, because **Repair** uses it.
- `uninstall` stops the core, removes the service and `C:\ProgramData\Tunvia`, and asks before deleting saved servers.

---

## 12. Signing and licence

### Signing

Unsigned builds of this kind get SmartScreen warnings and antivirus false positives. Hiddify's own signing notes say a self-signed certificate made this worse.

| Option | For an individual in Sri Lanka |
|---|---|
| Azure Artifact Signing | Not available: individuals only in the USA and Canada |
| OV certificate | Available worldwide, about $150–300 a year; reputation builds over time |
| EV certificate | $400+ a year; no longer skips SmartScreen, so not worth the extra |
| SignPath | Used by Hiddify; check its terms for open-source projects |

Sign `tunvia.exe`, `tunvia-service.exe`, the installer and the uninstaller. Use the same certificate every time. Submit false positives to Microsoft from the first beta.

### Licence

- sing-box is **GPLv3 or later**, with an extra term: a derivative may not use its name or imply association without consent. Do not call the app anything with "sing-box" in it.
- Xray-core is **MPL-2.0**. Shipping its unmodified program next to a GPLv3 app is fine; include its licence and a link to the exact source version.
- **Decision: Tunvia is open source under GPL-3.0-or-later.** Put the full text in `LICENSE` and an SPDX line at the top of each source file.
- Every dependency must be GPLv3-compatible. Run `cargo deny check licenses` and a licence check for npm packages in CI.
- Hiddify is also GPLv3, so its code may be reused if copyright notices and changes are kept. Its name, logo and artwork may not be used. Prefer writing our own.
- You may still charge for builds or support, but anyone who receives the app may share the source.
- Ship sing-box's licence text, and offer the exact source of the sing-box version in each release.
- Never commit signing keys, real server links or test credentials to the public repo. Turn on GitHub secret scanning before the first push.

This is a summary, not legal advice.

---

## 13. Coding rules

```markdown
# Tunvia: rules for the coding agent

Read SPEC.md before each task. If the code and SPEC.md disagree, stop and ask.

## Never
- Accept a path, command, environment variable or raw JSON config over the pipe
- Run the UI as administrator
- Send the control API secret to the web view
- Log server addresses, UUIDs, passwords or subscription URLs
- Use sing-box syntax listed as "Old" in SPEC 6.2
- Upgrade to Tauri 3 or sing-box 1.15 alphas
- Copy code from other clients without asking first and recording the source and licence
- Pass a link's "extra" JSON to Xray without the allow-list in SPEC 6.7
- Set tls.insecure because of a custom SNI; follow SPEC 6.6
- Add host lists, data-package presets or a host scanner
- Say a check passed without running it

## Always
- Put parsing and config building in crates/tunvia-core, with no Windows APIs
- Add a fixture and a test for each link format and each fixed bug
- Return typed errors that map to a Problem kind; no unwrap() outside tests
- Put all interface text in locales/en.json and locales/si.json
- Use the tokens in SPEC section 9; no new colours or font sizes
- Work in small commits

## Before saying "done"
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm run typecheck && npm run lint && npm test
Then list what you did NOT test.
```

---

## 14. Build phases and prompts

### Phase 1: Parsing

```text
Read SPEC.md sections 5, 6.1, 6.6, 6.7 and 8. Create the Cargo workspace and crates/tunvia-core.
Implement Node, HostOverride with its validation and precedence rules, all link parsers and
subscription parsing. No Windows code and no UI.
For each link type, add fixtures covering: a normal link, missing optional fields, an IPv6
host, a Sinhala and emoji name, and a broken link. For XHTTP (6.7), also cover: allowed
"extra" fields, downloadSettings, and an unknown "extra" field. Use invented hosts and credentials only.
Add a property test that random input never panics.
```

**Pass when:** tests are green, and one broken line in a 20-line subscription still yields 19 servers.

### Phase 2: Config

```text
Read SPEC.md sections 6.2, 6.6 and 6.7. Write scripts/fetch-core.ps1 and scripts/fetch-rules.ps1 with
pinned SHA-256 values. First, run "sing-box check" on the template in 6.2, exactly as written
apart from PORT and the secret. If it fails, fix the template and tell me what changed.
Then implement config.rs: (nodes, options, port, secret) -> JSON. Add snapshot tests for each
protocol, Everything and Smart, ads on and off, and every row of the "What works with what"
table in 6.6 with SNI only, Host only, Address only and all three. Every snapshot must pass "sing-box check".
```

**Pass when:** every generated config passes `sing-box check` with no deprecation warnings.

### Phase 2b: Prove the two-core setup

```text
Read SPEC.md section 6.7. Generate the Xray config next to the sing-box config for: one XHTTP
server, XHTTP plus normal servers, TLS, Reality, and a custom SNI and Host. Every Xray config must
pass "xray run -test". Then write scripts/two-core.ps1, which I will run as administrator in a VM
with my own server link. It starts both cores, checks the public IP, checks that xray.exe traffic
is not looping through the TUN, and always stops both at the end. Do not print the link.
```

**Pass when:** the script shows the server's IP over XHTTP, in a VM. Do not start phase 3 before this works.

### Phase 3: Service

```text
Read SPEC.md sections 3, 6.3, 6.5, 7 and 10. Build crates/tunvia-service with install,
uninstall, stop and run commands, the secured named pipe, the core supervisor with a Job
Object, and the state machine. Add a small command-line test client that connects, prints
events and disconnects. Write a test for each rule in section 7 that can be tested, including:
an extra "path" field is rejected, an oversized message is rejected, and a changed
sing-box.exe or xray.exe is refused. Start xray.exe only when 6.7 says so.
```

**Pass when:** in a VM, the test client connects from a **standard user** account with no UAC prompt, and ending `sing-box.exe` or the service in Task Manager leaves the internet working.

### Phase 4: Interface

```text
Read SPEC.md section 9. Build Home, Servers, Custom SNI / host and Settings in React with the given tokens and
wording. Use a fake backend with a hidden switcher for every state in the Home table and every
problem in 6.4. Do not connect the real service yet. Add no extra screens, cards or decoration.
Take screenshots of every state in light and dark, English and Sinhala, at 100% and 200% scale.
```

**Pass when:** no text is cut off in any screenshot, and everything works by keyboard.

### Phase 5: Join them

```text
Read SPEC.md sections 6.6, 7, 8 and 10. Replace the fake backend with the pipe client. Add encrypted
storage, subscription download and automatic updates, the tray menu, single instance, start with
Windows, tunvia:// links with a confirmation, saved host profiles, certificate pinning and the
Test button. Changing server while connected must use the
control API and must not restart the core.
```

**Pass when:** a first-time user can go from an empty app to Connected by pasting a link and pressing one button.

### Phase 6: Reliability

```text
Read SPEC.md sections 6.3 and 6.4. Implement detection for every problem kind, sleep and network
change handling, and redacted diagnostics. Write scripts/smoke.ps1 for the parts of the section
15 matrix that can be automated. Give me a checklist for the rest.
```

**Pass when:** section 15 is complete.

### Phase 7: Release

```text
Read SPEC.md sections 11 and 12. Configure the NSIS installer and hooks, signing through
environment variables, the signed updater, THIRD_PARTY_NOTICES.md, and a GitHub Actions release
workflow. Test install, upgrade while connected, repair and uninstall in a clean VM.
```

**Pass when:** an upgrade made while connected ends with the new version of all three programs, and uninstalling leaves no service, adapter or route.

---

## 15. Test matrix

Run on Windows 10 22H2 and Windows 11, as a standard user.

| Test | Expected |
|---|---|
| Each protocol against your own test server | Connected; public IP is the server's |
| DNS leak test in Everything mode | ISP resolvers do not appear |
| Smart mode: a `.lk` site and a foreign site | `.lk` goes direct, the other through the server |
| Wrong UUID or server switched off | `ServerUnreachable` within 15 s; internet works again |
| Custom SNI on your own server, original Host kept | Connects; a packet capture shows the new SNI |
| Same, with a different certificate on the server | Refused: certificate doesn't match |
| Update the subscription after setting a custom SNI | Custom value is still there |
| Custom SNI on a Reality server that doesn't allow it | Clear message, no crash |
| Reset the custom SNI | Original values return exactly |
| Sleep for 10 minutes, then wake | Working again within 10 s |
| Wi-Fi → mobile hotspot → Ethernet | Working again within 10 s each time |
| XHTTP server: TLS, Reality, custom SNI | Connects; public IP is the server's |
| Only normal servers in use | `xray.exe` is not running |
| Automatic choice with both kinds of server | Switches between them |
| XHTTP connected, no traffic for 5 minutes | `xray.exe` CPU near 0%, which shows there is no loop |
| End `xray.exe` | Restarts by itself; normal servers unaffected |
| End `sing-box.exe` | Restarts by itself |
| End `tunvia-service.exe` | Core also ends; internet works |
| End `tunvia.exe` | VPN stays up; reopening shows the right state |
| Power off while connected | Internet works after restart, before Tunvia opens |
| PC clock 10 minutes wrong | `ClockWrong` |
| Mobile hotspot on | `SharingConflict` |
| Tailscale or another VPN running | Clear message, no broken routing |
| 1,000 servers | List scrolls smoothly |
| Connected for 24 hours | No steady memory growth |
| A second standard user on the same PC | Cannot read the first user's servers |

### Targets

These are goals to measure against, not measured results.

| Measure | Target |
|---|---|
| Window visible after launch | under 1 s |
| Connect, on a healthy server | under 3 s |
| UI process memory, excluding WebView2 | under 60 MB |
| CPU while idle and connected | under 1% |
| Installer size | under 60 MB |

---

## 16. Answer these before phase 1

1. Do you have one test server for each protocol, including one where you can change the accepted SNI and Host, and one with XHTTP?
2. Are the Tunvia domain, GitHub name and trademark free? The name appears in the service, pipe, link scheme and signing certificate, so changing it later is painful.

---

## 17. Sources

- sing-box source and docs, tag v1.14.4: https://github.com/SagerNet/sing-box
- sing-tun (Windows filters, embedded Wintun): https://github.com/SagerNet/sing-tun
- Xray-core source, tag v26.12.22: https://github.com/XTLS/Xray-core
- Hiddify app source, changelog and docs, v6.2.1: https://github.com/hiddify/hiddify-app
- Hiddify issues: https://github.com/hiddify/hiddify-app/issues/283 · https://github.com/hiddify/hiddify-app/issues/2203 · https://sourceforge.net/p/hiddify-app/tickets/1677/
- CVE-2025-50505: https://nvd.nist.gov/vuln/detail/CVE-2025-50505
- CVE-2026-26422: https://nvd.nist.gov/vuln/detail/CVE-2026-26422
- Tauri Windows installer: https://v2.tauri.app/distribute/windows-installer/
- Tauri sidecar naming: https://v2.tauri.app/develop/sidecar/
- Tauri issue #15134: https://github.com/tauri-apps/tauri/issues/15134
- Microsoft code signing options: https://learn.microsoft.com/windows/apps/package-and-deploy/code-signing-options
- Client comparison by the singbox-launcher author: https://habr.com/en/articles/990292/
