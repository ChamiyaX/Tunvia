# Where the code differs from SPEC.md

| SPEC | Difference | Why |
|---|---|---|
| 6.2, 6.7 | The process rule is always the first route rule and also lists `sing-box.exe` | A test core started while connected must reach its server directly, not through the tunnel |
| 6.3 step 5 | "Travels through the TUN" is confirmed in the core's `/connections` list | A successful request alone proves nothing: it also succeeds without the tunnel |
| 6.3 step 5 | With automatic choice, all servers are tested first | Otherwise a dead first server makes the whole connection fail |
| 6.3 | `cache.db` is deleted before each start | It remembers a chosen tag, and tags are numbered again for each connection |
| 6.6 | `Trust` has a fourth value, `PinnedCertificate` | Asked for in 6.7: Xray pins the whole certificate |
| 6.6 | A shared profile skips servers whose certificate could not be checked | Without a pin they could only fail, or skip checking |
| 6.7 | A link with `allowInsecure` on XHTTP is still fully checked | Xray cannot skip the check |
| 8 | Hysteria2 links with `pinSHA256`, Shadowsocks links with a plugin, and VLESS encryption without XHTTP are skipped with a reason | Dropping a security setting silently would be wrong |
| 10 | `TestLatency` carries servers, not IDs | The service does not know them while disconnected |
| 10 | Extra events: `Hello`, `LeftOut`, `Diagnostics`; extra result `NoAnswer` | The section has no answer defined for these requests |
| 10 | Requests without fields are written `Disconnect {}` in Rust | serde ignores unknown fields on unit variants even with `deny_unknown_fields` |
| 11 | The service refuses to register outside Program Files | Elsewhere, a normal user could replace a program that runs as SYSTEM |
| 12 | `sing-box.exe` and `xray.exe` are never signed by us | A signature changes the file, and rule 2 of section 7 pins its hash |
