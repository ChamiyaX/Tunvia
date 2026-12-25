// SPDX-License-Identifier: GPL-3.0-or-later
// Writes fixtures/links and fixtures/subscriptions. All hosts and credentials are invented.
import fs from 'node:fs';
const U = 'bf000d23-0752-40b4-affe-68f7707a9661';
const PBK = 'jNXHt1yRo0vDuchQlIP6Z0ZvjT3KtzVI-T4E7RoLJS0';
const NAME = encodeURIComponent('ශ්‍රී ලංකා 🇱🇰');
const b64 = (s) => Buffer.from(s, 'utf8').toString('base64');
const vm = (o) => 'vmess://' + b64(JSON.stringify(o));
const x = (o) => encodeURIComponent(JSON.stringify(o));
const links = {
  vless: {
    normal: `vless://${U}@server.example.com:443?type=ws&security=tls&sni=server.example.com&fp=chrome&path=%2Fws%3Fed%3D2048&host=cdn.example.com&encryption=none#Singapore%201`,
    minimal: `vless://${U}@server.example.com:443`,
    ipv6: `vless://${U}@[2001:db8::10]:8443?security=tls&type=grpc&serviceName=svc&sni=v6.example.com#v6`,
    unicode: `vless://${U}@server.example.com:443?security=reality&pbk=${PBK}&sid=6ba85179e30d4fc2&sni=www.example.org&fp=firefox&flow=xtls-rprx-vision&type=tcp#${NAME}`,
    broken: `vless://${U}@server.example.com:443?security=reality&type=tcp#no-key`,
  },
  vmess: {
    normal: vm({ v: '2', ps: 'Germany 1', add: 'vm.example.com', port: '443', id: U, aid: '0', scy: 'auto', net: 'ws', type: 'none', host: 'cdn.example.com', path: '/vm', tls: 'tls', sni: 'vm.example.com' }),
    minimal: vm({ add: 'vm.example.com', port: 80, id: U, aid: 0 }),
    ipv6: vm({ ps: 'v6', add: '2001:db8::20', port: 443, id: U, aid: 0, net: 'grpc', path: 'svc', tls: 'tls', sni: 'v6.example.com' }),
    unicode: vm({ ps: 'ශ්‍රී ලංකා 🇱🇰', add: 'vm.example.com', port: 443, id: U, aid: 0, net: 'httpupgrade', path: '/u', host: 'vm.example.com', tls: 'tls' }),
    broken: 'vmess://eyJhZGQiOiJ2bS5leGFtcGxl',
  },
  trojan: {
    normal: 'trojan://p%40ss%2Fword@tr.example.com:443?sni=tr.example.com&type=ws&path=%2Ft&host=tr.example.com#Trojan%201',
    minimal: 'trojan://password@tr.example.com:443',
    ipv6: 'trojan://password@[2001:db8::30]:443?sni=tr.example.com#v6',
    unicode: `trojan://password@tr.example.com:443?allowInsecure=1#${NAME}`,
    broken: 'trojan://tr.example.com:443',
  },
  ss: {
    normal: `ss://${b64('chacha20-ietf-poly1305:pass:word')}@ss.example.com:8388#SS%201`,
    minimal: `ss://${b64('aes-256-gcm:password@ss.example.com:8388').replace(/=+$/, '')}`,
    ipv6: `ss://${b64('aes-128-gcm:password')}@[2001:db8::40]:8388#v6`,
    unicode: `ss://2022-blake3-aes-128-gcm:${encodeURIComponent(b64('0123456789abcdef'))}@ss.example.com:8388#${NAME}`,
    broken: `ss://${b64('no-such-cipher:password')}@ss.example.com:8388`,
  },
  hysteria2: {
    normal: 'hysteria2://secret@hy.example.com:443,5000-6000?sni=hy.example.com&obfs=salamander&obfs-password=hidden#Hy%201',
    minimal: 'hy2://secret@hy.example.com',
    ipv6: 'hy2://secret@[2001:db8::50]:443?sni=hy.example.com#v6',
    unicode: `hysteria2://user:secret@hy.example.com:443/?insecure=1#${NAME}`,
    broken: 'hysteria2://secret@hy.example.com:70000',
  },
  tuic: {
    normal: `tuic://${U}:secret@tu.example.com:443?congestion_control=bbr&udp_relay_mode=quic&alpn=h3&sni=tu.example.com#Tuic%201`,
    minimal: `tuic://${U}:secret@tu.example.com:443`,
    ipv6: `tuic://${U}:secret@[2001:db8::60]:443?sni=tu.example.com#v6`,
    unicode: `tuic://${U}%3Asecret@tu.example.com:443#${NAME}`,
    broken: `tuic://${U}@tu.example.com:443`,
  },
  xhttp: {
    normal: `vless://${U}@xhttp.example.com:443?type=xhttp&security=tls&sni=xhttp.example.com&host=xhttp.example.com&path=%2Fx&mode=auto&fp=chrome&extra=${x({ xPaddingBytes: '100-1000', noGRPCHeader: false, noSSEHeader: true, scMaxEachPostBytes: 1000000, scMinPostsIntervalMs: '30', xmux: { maxConcurrency: '16-32', maxConnections: 0, cMaxReuseTimes: '64-128', hMaxRequestTimes: '600-900', hMaxReusableSecs: '1800-3000', hKeepAlivePeriod: 0 } })}#XHTTP%201`,
    minimal: `vless://${U}@xhttp.example.com:443?type=splithttp&security=tls`,
    ipv6: `trojan://password@[2001:db8::70]:443?type=xhttp&sni=xhttp.example.com&path=x#v6`,
    unicode: `vless://${U}@xhttp.example.com:443?type=xhttp&security=reality&pbk=${PBK}&sid=01&sni=www.example.org&mode=stream-one#${NAME}`,
    broken: `vless://${U}@xhttp.example.com:443?type=xhttp&security=none`,
    download_settings: `vless://${U}@xhttp.example.com:443?type=xhttp&security=tls&extra=${x({ downloadSettings: { address: 'other.example.com' } })}`,
    unknown_extra: `vless://${U}@xhttp.example.com:443?type=xhttp&security=tls&extra=${x({ headers: { 'X-Test': '1' } })}`,
  },
};
for (const [k, v] of Object.entries(links)) fs.writeFileSync(`fixtures/links/${k}.json`, JSON.stringify(v, null, 2) + '\n');
const lines = Array.from({ length: 20 }, (_, i) =>
  i === 7 ? 'vless://this-line-is-broken' : `trojan://password@s${i + 1}.example.com:443#Server%20${i + 1}`);
fs.writeFileSync('fixtures/subscriptions/plain.txt', lines.join('\n') + '\n');
fs.writeFileSync('fixtures/subscriptions/base64.txt', b64(lines.join('\r\n')) + '\n');
fs.writeFileSync('fixtures/subscriptions/sing-box.json', JSON.stringify({
  log: { output: 'C:\\Windows\\evil.log' },
  inbounds: [{ type: 'mixed', listen: '0.0.0.0', listen_port: 1 }],
  outbounds: [
    { type: 'selector', tag: 'proxy', outbounds: ['a', 'b'] },
    { type: 'direct', tag: 'direct' },
    { type: 'vless', tag: 'a', server: 'a.example.com', server_port: 443, uuid: U, future_field: 1,
      tls: { enabled: true, server_name: 'a.example.com', utls: { enabled: true, fingerprint: 'chrome' } },
      transport: { type: 'ws', path: '/ws', headers: { Host: 'a.example.com' } } },
    { type: 'hysteria2', tag: 'b', server: 'b.example.com', server_ports: ['5000:6000'], password: 'secret', tls: { enabled: true, server_name: 'b.example.com' } },
    { type: 'shadowsocks', tag: 'c', server: 'c.example.com', server_port: 8388, method: 'aes-128-gcm', password: 'secret' },
    { type: 'ssh', tag: 'd', server: 'd.example.com', private_key_path: 'C:\\key' },
    { type: 'vless', tag: 'e', server: 'e.example.com', server_port: 443, uuid: U, tls: { enabled: true, certificate_path: 'C:\\cert' } },
  ],
}, null, 2) + '\n');
