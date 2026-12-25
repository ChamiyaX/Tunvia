// SPDX-License-Identifier: GPL-3.0-or-later
// Development only. Never part of a release build (see backend.ts).
import type { AppEvent, Backend, Draft, HostOverride, ProblemKind, Server, State, View } from './types';

export const PROBLEMS: ProblemKind[] = [
  'NoInternet', 'ServerUnreachable', 'SubscriptionExpired', 'ClockWrong', 'SharingConflict',
  'OtherVpn', 'TunnelNotCarryingTraffic', 'CoreBlocked', 'ServiceMissing', 'CoreCrashed', 'PortInUse',
];
export const FAKE_STATES = ['empty', 'off', 'starting', 'checking', 'on', ...PROBLEMS] as const;

const params = new URLSearchParams(location.search);
const names = ['Singapore 1', 'Singapore 2', 'Germany 1', 'ශ්‍රී ලංකා 🇱🇰', 'Japan 1', 'India 3', 'France 2', 'A very long server name that a provider really might send us'];
const count = Number(params.get('servers') ?? names.length);
const servers: Server[] = Array.from({ length: count }, (_, i) => ({
  id: `s${i}`,
  name: names[i] ?? `Server ${i + 1}`,
  customHost: i === 1,
  notVerified: i === 2,
  edited: i === 1,
  kind: i === 1 ? ['VLESS', 'TCP', 'Reality'] : ['VLESS', 'WebSocket', 'TLS'],
}));

const none: HostOverride = { sni: null, host: null, address: null, trust: { kind: 'normal' } };
let view: View = {
  groups: [
    { id: 'g1', name: 'My subscription', subscription: true, servers, updateFailed: false,
      usage: { used: 37.6e9, total: 50e9, expire: Date.now() / 1000 + 9 * 86400 } },
  ],
  selected: null,
  settings: {
    mode: (params.get('mode') as 'proxy' | 'system_proxy' | null) ?? 'vpn', proxy_port: 2080, route: 'everything', block_ads: false, strict_route: true, gvisor: false, dns: 'cloudflare',
    rules: params.has('rules')
      ? { apps_mode: 'only', apps: ['chrome.exe', 'A program with quite a long name.exe'], direct: ['bank.example.lk'], blocked: ['ads.example.com'] }
      : { apps_mode: 'all', apps: [], direct: [], blocked: [] },
    start_with_windows: false,
    connect_on_start: false, language: params.get('lang') === 'si' ? 'si' : 'en',
    theme: (params.get('theme') as 'light' | 'dark' | null) ?? 'system',
  },
  profiles: [{ id: 'p1', name: 'Work network', value: { ...none, sni: 'custom.example.net' } }],
  leftOut: 0,
  version: '0.1.1',
};
const allGroups = view.groups;
let each: (e: AppEvent) => void = () => {};
let timer: number | undefined;

const pushView = (next: Partial<View> = {}) => {
  view = { ...view, ...next };
  each({ type: 'view', view });
};

export function showFake(name: string) {
  clearInterval(timer);
  pushView({ groups: name === 'empty' ? [] : allGroups });
  const kind = PROBLEMS.find((p) => p === name);
  const state: State = kind
    ? { name: 'problem', kind }
    : name === 'on'
      ? { name: 'on', seconds: 2530 }
      : { name: name === 'starting' || name === 'checking' ? name : 'off' };
  each({ type: 'state', state });
  if (name === 'on') {
    let seconds = 0;
    const tick = () => {
      seconds++;
      each({ type: 'traffic', up: 310_000, down: 4_200_000, up_total: 84e6 + seconds * 310_000, down_total: 1.2e9 + seconds * 4_200_000 });
    };
    each({ type: 'active', id: 's1', ms: 48 });
    if (!params.has('nowhere')) each({ type: 'exit', ip: '203.*.*.161', country: 'SG' });
    tick();
    timer = window.setInterval(tick, 1000);
  }
}

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

export const fakeBackend: Backend = {
  async listen(f) {
    each = f;
    return () => {};
  },
  async load() {
    showFake(params.get('state') ?? 'off');
  },
  async connect() {
    showFake('starting');
    await wait(700);
    showFake('checking');
    await wait(700);
    showFake('on');
  },
  async disconnect() { showFake('off'); },
  async select(id) { pushView({ selected: id }); },
  async setSettings(settings) { pushView({ settings }); },
  async clipboardHasLink() { return params.has('clipboard'); },
  async pasteLink() {
    showFake('off');
    return { added: 18, skipped: 2, reasons: ['uses a plugin'], insecureUrl: false };
  },
  async importQr() { return null; },
  async importFile() { return null; },
  async updateSubscription() {},
  async removeGroup(id) { pushView({ groups: view.groups.filter((g) => g.id !== id) }); },
  async removeServer(id) {
    pushView({ groups: view.groups.map((g) => ({ ...g, servers: g.servers.filter((s) => s.id !== id) })) });
  },
  async testLatency() {
    servers.slice(0, 40).forEach((s, i) => each({ type: 'latency', id: s.id, ms: i === 2 ? null : 40 + i * 6 }));
  },
  async testServer(id) { await wait(600); each({ type: 'latency', id, ms: 52 }); },
  async pickApp() { return 'firefox.exe'; },
  async cleanSite(text) { return text.includes('.') ? text.replace(/^https?:\/\//, '').split('/')[0]! : null; },
  async serverDetails(id) {
    return {
      id, name: servers.find((s) => s.id === id)?.name ?? id, protocol: 'VLESS', transport: 'WebSocket', security: 'TLS',
      address: 'server.example.com', port: 443, sni: 'server.example.com', host: 'server.example.com', xhttp: false,
      applies: { sni: true, host: true, address: true, sni_warning: params.has('reality'), can_skip_verification: true }, own: null,
    };
  },
  async editView(id) {
    const reality = params.has('reality');
    const draft: Draft = {
      name: servers.find((s) => s.id === id)?.name ?? id, server: 'server.example.com', port: 443, uuid: '', password: '', method: '',
      vision: false, network: reality ? 'tcp' : 'ws', path: '/chat', host: 'server.example.com', security: reality ? 'reality' : 'tls',
      sni: '', alpn: '', fingerprint: 'chrome', public_key: '', short_id: '',
    };
    return {
      draft, methods: [], fingerprints: ['chrome', 'firefox', 'edge'], edited: true,
      shows: { uuid: true, password: false, method: false, vision: true, network: true, security: true, quic: false },
    };
  },
  async saveServer(id, draft) {
    if (draft.uuid && draft.uuid.length !== 36) return { status: 'invalid', field: 'uuid' };
    pushView({ groups: view.groups.map((g) => ({ ...g, servers: g.servers.map((s) => (s.id === id ? { ...s, name: draft.name, edited: true } : s)) })) });
    return { status: 'saved' };
  },
  async undoEdit() {},
  async saveGroup(id, name, link, allowHttp) {
    if (link.startsWith('http://') && !allowHttp) return 'insecure';
    if (link && !link.startsWith('http')) return 'not_a_link';
    pushView({ groups: view.groups.map((g) => (g.id === id ? { ...g, name } : g)) });
    return 'saved';
  },
  async groupHost() { return null; },
  async testHost() { await wait(300); return { name: 'works', ms: 84 }; },
  async saveHost(_, value) {
    return value.sni === 'https://example.com/x'
      ? { status: 'invalid', field: 'sni', problem: { suggest: 'example.com' } }
      : params.has('trust') && value.trust.kind === 'normal' ? { status: 'needs_trust' } : { status: 'saved', skipped: 0 };
  },
  async saveProfile(name, value) {
    pushView({ profiles: [...view.profiles, { id: `p${view.profiles.length + 1}`, name, value }] });
    return { status: 'saved', skipped: 0 };
  },
  async renameProfile(id, name) { pushView({ profiles: view.profiles.map((p) => (p.id === id ? { ...p, name } : p)) }); },
  async profileUsers() { return ['Singapore 2']; },
  async deleteProfile(id) { pushView({ profiles: view.profiles.filter((p) => p.id !== id) }); },
  async answerLink() {},
  async copyDiagnostics() { each({ type: 'notice', key: 'copied' }); },
  async repair() {},
  async openPage() {},
  async checkUpdates() { each({ type: 'notice', key: 'noUpdates' }); },
};
