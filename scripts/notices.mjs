// SPDX-License-Identifier: GPL-3.0-or-later
// Writes THIRD_PARTY_NOTICES.md and fails when a package's licence is not GPLv3-compatible.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const OK = /^(MIT|MIT-0|ISC|0BSD|Apache-2\.0|Apache-2\.0 WITH LLVM-exception|BSD-2-Clause|BSD-3-Clause|Zlib|Unicode-3\.0|Unlicense|CC0-1\.0|BSL-1\.0|MPL-2\.0|CDLA-Permissive-2\.0|GPL-3\.0-or-later)$/;
const compatible = (l) => (l ?? '').replace(/[()]/g, '').replaceAll('/', ' OR ').split(' OR ')
  .some((any) => any.split(' AND ').every((x) => OK.test(x.trim())));
const texts = (dir) => fs.readdirSync(dir).filter((f) => /^(licen[cs]e|copying|notice|unlicense)/i.test(f) && fs.statSync(path.join(dir, f)).isFile())
  .map((f) => fs.readFileSync(path.join(dir, f), 'utf8').replace(/\r/g, '').trim());
const all = [];

const meta = JSON.parse(execFileSync('cargo', ['metadata', '--format-version', '1', '--locked', '--filter-platform', 'x86_64-pc-windows-msvc'], { maxBuffer: 1 << 28 }));
const byId = new Map(meta.packages.map((p) => [p.id, p]));
const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
const seen = new Set();
const visit = (id) => {
  if (seen.has(id)) return;
  seen.add(id);
  for (const d of nodes.get(id).deps) if (d.dep_kinds.some((k) => k.kind !== 'dev')) visit(d.pkg);
};
meta.workspace_members.forEach(visit);
for (const id of seen) {
  const p = byId.get(id);
  if (p.source) all.push({ name: p.name, version: p.version, licence: p.license, url: p.repository, dir: path.dirname(p.manifest_path) });
}
const lock = JSON.parse(fs.readFileSync('package-lock.json', 'utf8'));
for (const [dir, p] of Object.entries(lock.packages)) {
  if (!dir || p.dev || p.optional) continue;
  const j = JSON.parse(fs.readFileSync(path.join(dir, 'package.json'), 'utf8'));
  const url = typeof j.repository === 'string' ? j.repository : j.repository?.url;
  all.push({ name: j.name, version: j.version, licence: j.license, url, dir });
}
all.sort((a, b) => a.name.localeCompare(b.name));
const bad = all.filter((p) => !compatible(p.licence));
if (bad.length) {
  console.error('Not clearly GPLv3-compatible:', bad.map((p) => `${p.name} (${p.licence})`).join(', '));
  process.exit(1);
}
const groups = new Map();
for (const p of all) for (const t of texts(p.dir)) groups.set(t, [...(groups.get(t) ?? []), `${p.name} ${p.version}`]);
const out = [`# Third-party notices

Tunvia is free software under GPL-3.0-or-later. It ships these separate, unmodified programs:

| Program | Licence | Exact source |
|---|---|---|
| sing-box 1.14.4 | GPL-3.0-or-later, with an additional naming term | https://github.com/SagerNet/sing-box/tree/v1.14.4 |
| Xray-core 26.12.22 | MPL-2.0 | https://github.com/XTLS/Xray-core/tree/v26.12.22 |

It also ships rule files from https://github.com/SagerNet/sing-geosite and
https://github.com/SagerNet/sing-geoip (branch \`rule-set\`; exact commits in \`scripts/fetch-rules.ps1\`).
The licence texts are in the \`licenses\` folder. Tunvia is not connected to or endorsed by these projects.

## Libraries

| Library | Version | Licence |
|---|---|---|
${all.map((p) => `| ${p.url ? `[${p.name}](${p.url.replace(/^git\+/, '').replace(/^git:/, 'https:')})` : p.name} | ${p.version} | ${p.licence} |`).join('\n')}

## Licence texts
`];
for (const [text, users] of groups) out.push(`### ${users.join(', ')}\n\n\`\`\`text\n${text}\n\`\`\`\n`);
fs.writeFileSync('THIRD_PARTY_NOTICES.md', out.join('\n'));
console.log(`${all.length} libraries, ${groups.size} licence texts`);
