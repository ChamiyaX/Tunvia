// SPDX-License-Identifier: GPL-3.0-or-later
// What the Rust side sends to the window. It never contains passwords, IDs, subscription
// links or the control API secret.
export type ProblemKind =
  | 'NoInternet'
  | 'ServerUnreachable'
  | 'SubscriptionExpired'
  | 'ClockWrong'
  | 'SharingConflict'
  | 'OtherVpn'
  | 'TunnelNotCarryingTraffic'
  | 'CoreBlocked'
  | 'ServiceMissing'
  | 'CoreCrashed'
  | 'PortInUse';

export type State =
  | { name: 'off' | 'starting' | 'checking' | 'stopping' }
  | { name: 'on'; seconds: number }
  | { name: 'problem'; kind: ProblemKind };

export type Applies = {
  sni: boolean;
  host: boolean;
  address: boolean;
  sni_warning: boolean;
  can_skip_verification: boolean;
};

export type Server = {
  id: string;
  name: string;
  customHost: boolean;
  notVerified: boolean;
  edited: boolean;
  /** Protocol, connection type, security. */
  kind: [string, string, string];
};

export type Usage = { used: number; total: number | null; expire: number | null };

export type Group = {
  id: string;
  name: string;
  subscription: boolean;
  servers: Server[];
  usage: Usage | null;
  updateFailed: boolean;
};

export type Mode = 'proxy' | 'system_proxy' | 'vpn';

export type AppsMode = 'all' | 'only' | 'except';
export type Rules = { apps_mode: AppsMode; apps: string[]; direct: string[]; blocked: string[] };

export type Settings = {
  mode: Mode;
  proxy_port: number;
  route: 'everything' | 'smart';
  block_ads: boolean;
  strict_route: boolean;
  gvisor: boolean;
  dns: 'cloudflare' | 'google' | 'quad9' | 'adguard';
  rules: Rules;
  start_with_windows: boolean;
  connect_on_start: boolean;
  language: 'en' | 'si';
  theme: 'system' | 'light' | 'dark';
};

export type Trust = { kind: 'normal' | 'unverified' } | { kind: 'pinned' | 'pinned_certificate'; sha256: string };
export type HostOverride = { sni: string | null; host: string | null; address: string | null; trust: Trust };
export type HostProfile = { id: string; name: string; value: HostOverride };

export type View = {
  groups: Group[];
  selected: string | null;
  settings: Settings;
  profiles: HostProfile[];
  leftOut: number;
  version: string;
};

/** A deep link that waits for the user's answer. Only the host is shown. */
export type LinkRequest = { host: string; count: number };

export type ServerDetails = {
  id: string;
  name: string;
  protocol: string;
  transport: string;
  security: string;
  address: string;
  port: number;
  sni: string | null;
  host: string | null;
  xhttp: boolean;
  applies: Applies;
  own: HostOverride | null;
};

/** The edit form. An ID or a password is only ever sent, never received: empty keeps the old one. */
export type Draft = {
  name: string;
  server: string;
  port: number;
  uuid: string;
  password: string;
  method: string;
  vision: boolean;
  network: 'tcp' | 'ws' | 'grpc' | 'http' | 'http_upgrade' | 'xhttp';
  path: string;
  host: string;
  security: 'none' | 'tls' | 'reality';
  sni: string;
  alpn: string;
  fingerprint: string;
  public_key: string;
  short_id: string;
};
export type DraftField = 'server' | 'port' | 'uuid' | 'password' | 'method' | 'network' | 'path' | 'host' | 'security'
  | 'sni' | 'alpn' | 'fingerprint' | 'public_key' | 'short_id';
export type EditView = {
  draft: Draft;
  shows: { uuid: boolean; password: boolean; method: boolean; vision: boolean; network: boolean; security: boolean; quic: boolean };
  methods: string[];
  fingerprints: string[];
  edited: boolean;
};
export type SaveServerResult = { status: 'saved' } | { status: 'invalid'; field: DraftField };
export type SaveGroupResult = 'saved' | 'insecure' | 'not_a_link' | 'already_added' | 'no_servers';

export type ImportResult = { added: number; skipped: number; reasons: string[]; insecureUrl: boolean };
export type HostField = 'sni' | 'host' | 'address';
export type HostProblem = 'empty' | 'too_long' | 'not_a_host' | 'sni_is_ip' | { suggest: string };
export type SaveHostResult =
  | { status: 'saved'; skipped: number }
  | { status: 'invalid'; field: HostField; problem: HostProblem }
  /** The certificate could not be checked, so the user has to choose (SPEC 6.6, step 5). */
  | { status: 'needs_trust' };
export type TestResult =
  | { name: 'address_not_reached' | 'tls_failed' | 'certificate_mismatch' | 'host_refused' | 'no_answer' }
  | { name: 'works'; ms: number };

export type AppEvent =
  | { type: 'view'; view: View }
  | { type: 'state'; state: State }
  | { type: 'traffic'; up: number; down: number; up_total: number; down_total: number }
  | { type: 'active'; id: string; ms: number | null }
  | { type: 'latency'; id: string; ms: number | null }
  /** Where the connection comes out. The middle of the address is already hidden. */
  | { type: 'exit'; ip: string; country: string | null }
  | { type: 'link'; request: LinkRequest }
  | { type: 'notice'; key: NoticeKey; count?: number; skipped?: number };

export type NoticeKey = 'imported' | 'importedSome' | 'nothingFound' | 'copied' | 'failed' | 'upToDate' | 'noUpdates';
export type HostTarget = { server: string } | { group: string };

export type Commands = {
  load(): Promise<void>;
  connect(): Promise<void>;
  disconnect(): Promise<void>;
  select(id: string | null): Promise<void>;
  setSettings(settings: Settings): Promise<void>;
  clipboardHasLink(): Promise<boolean>;
  pasteLink(allowHttp: boolean): Promise<ImportResult>;
  importQr(): Promise<ImportResult | null>;
  importFile(): Promise<ImportResult | null>;
  updateSubscription(id: string | null): Promise<void>;
  removeGroup(id: string): Promise<void>;
  removeServer(id: string): Promise<void>;
  testLatency(): Promise<void>;
  testServer(id: string): Promise<void>;
  /** The file name of a program, such as chrome.exe. */
  pickApp(): Promise<string | null>;
  /** The site's name in a pasted address, or null. */
  cleanSite(text: string): Promise<string | null>;
  serverDetails(id: string): Promise<ServerDetails>;
  editView(id: string): Promise<EditView>;
  saveServer(id: string, draft: Draft): Promise<SaveServerResult>;
  undoEdit(id: string): Promise<void>;
  saveGroup(id: string, name: string, link: string, allowHttp: boolean): Promise<SaveGroupResult>;
  groupHost(id: string): Promise<HostOverride | null>;
  testHost(id: string, value: HostOverride): Promise<TestResult>;
  saveHost(target: HostTarget, value: HostOverride): Promise<SaveHostResult>;
  saveProfile(name: string, value: HostOverride): Promise<SaveHostResult>;
  renameProfile(id: string, name: string): Promise<void>;
  profileUsers(id: string): Promise<string[]>;
  deleteProfile(id: string): Promise<void>;
  answerLink(accept: boolean): Promise<void>;
  copyDiagnostics(): Promise<void>;
  repair(): Promise<void>;
  openPage(page: 'time' | 'hotspot' | 'source' | 'licences' | 'developer' | 'support'): Promise<void>;
  checkUpdates(): Promise<void>;
};

export type Backend = Commands & { listen(each: (event: AppEvent) => void): Promise<() => void> };
