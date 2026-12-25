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
  | 'CoreCrashed';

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

export type Settings = {
  route: 'everything' | 'smart';
  block_ads: boolean;
  strict_route: boolean;
  gvisor: boolean;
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
  | { type: 'traffic'; up: number; down: number }
  | { type: 'active'; id: string; ms: number | null }
  | { type: 'latency'; id: string; ms: number | null }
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
  serverDetails(id: string): Promise<ServerDetails>;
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
  openPage(page: 'time' | 'hotspot' | 'source' | 'licences'): Promise<void>;
  checkUpdates(): Promise<void>;
};

export type Backend = Commands & { listen(each: (event: AppEvent) => void): Promise<() => void> };
