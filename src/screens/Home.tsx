// SPDX-License-Identifier: GPL-3.0-or-later
import { useEffect, useRef, useState } from 'react';
import { Confirm, Icon } from '../components/ui';
import { pasteLink, run } from '../lib/add';
import { backend } from '../lib/backend';
import { bytes, clock, daysLeft, isBusy } from '../lib/format';
import { useT } from '../lib/i18n';
import { useStore } from '../lib/store';
import type { ProblemKind, Server, Settings, View } from '../lib/types';

/** One small picture for each country. Windows has no flags in its own emoji. */
const FLAGS = Object.fromEntries(
  Object.entries(import.meta.glob<string>('/node_modules/country-flag-icons/1x1/??.svg', { eager: true, import: 'default', query: '?url&no-inline' }))
    .map(([file, url]) => [file.slice(-6, -4), url]),
);

function Uptime({ since }: { since: number }) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(id);
  }, []);
  return <div className="num text-sm text-muted">{clock((now - since) / 1000)}</div>;
}

function useProblemAction() {
  const go = useStore((s) => s.go);
  return (kind: ProblemKind) => {
    switch (kind) {
      case 'ServerUnreachable': return go({ name: 'servers' });
      case 'SubscriptionExpired': return run(backend.updateSubscription(null));
      case 'ClockWrong': return run(backend.openPage('time'));
      case 'SharingConflict': return run(backend.openPage('hotspot'));
      case 'CoreBlocked':
      case 'ServiceMissing': return run(backend.repair());
      case 'PortInUse': return go({ name: 'settings' });
      case 'CoreCrashed': return run(backend.copyDiagnostics());
      default: return run(backend.connect());
    }
  };
}

function Segments<T extends string>({ label, value, options, onChange }: {
  label: string; value: T; options: [T, string][]; onChange: (v: T) => void;
}) {
  return (
    <div role="radiogroup" aria-label={label} className="flex rounded-md border border-line bg-surface p-1"
      onKeyDown={(e) => {
        const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
        if (!step) return;
        const at = (options.findIndex(([v]) => v === value) + step + options.length) % options.length;
        onChange(options[at]![0]);
        e.currentTarget.querySelectorAll('button')[at]?.focus();
        e.preventDefault();
      }}>
      {options.map(([v, text]) => (
        <button key={v} role="radio" aria-checked={value === v} tabIndex={value === v ? 0 : -1} onClick={() => { if (v !== value) onChange(v); }}
          className={`min-h-10 min-w-0 flex-1 rounded-md border px-1 py-1 ${value === v ? 'border-accent font-semibold text-accent' : 'border-transparent text-muted'}`}>
          {text}
        </button>
      ))}
    </div>
  );
}

const MODES = [['vpn', 'mode.vpnHelp'], ['system_proxy', 'mode.systemHelp'], ['proxy', 'mode.proxyHelp']] as const;

/** A small tab at the side of the window that slides open. */
function ModeTab({ settings }: { settings: Settings }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!open) return;
    const away = (e: Event) => { if (!box.current?.contains(e.target as Node)) setOpen(false); };
    document.addEventListener('pointerdown', away);
    document.addEventListener('focusin', away);
    return () => {
      document.removeEventListener('pointerdown', away);
      document.removeEventListener('focusin', away);
    };
  }, [open]);
  const close = () => { setOpen(false); button.current?.focus(); };
  return (
    <div ref={box} className="mode-tab" data-open={open} onKeyDown={(e) => { if (open && e.key === 'Escape') { e.stopPropagation(); close(); } }}>
      <button ref={button} className="flex min-h-12 w-10 shrink-0 items-center justify-center text-muted hover:text-text" aria-expanded={open}
        title={t('mode.label')} aria-label={`${t('mode.label')}: ${t(`mode.${settings.mode}`)}`} onClick={() => setOpen(!open)}>
        <Icon name={open ? 'next' : 'route'} />
      </button>
      {open && (
        <div role="group" aria-label={t('mode.label')} className="mode-list">
          {MODES.map(([mode, help]) => (
            <button key={mode} className="flex min-h-12 w-full items-center gap-2 rounded-md px-3 py-2 text-left hover:bg-line" aria-pressed={settings.mode === mode}
              onClick={() => { close(); if (settings.mode !== mode) run(backend.setSettings({ ...settings, mode })); }}>
              <span className="min-w-0 flex-1">
                <span className={settings.mode === mode ? 'block font-semibold text-accent' : 'block'}>{t(`mode.${mode}`)}</span>
                <span className="block text-sm break-words text-muted">{t(help, { address: `127.0.0.1:${settings.proxy_port}` })}</span>
              </span>
              {settings.mode === mode && <span className="text-accent"><Icon name="check" size={16} /></span>}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

/** What does not go through the VPN. Shown only when that is not simply "nothing". */
function Limits({ settings }: { settings: Settings }) {
  const t = useT();
  const go = useStore((s) => s.go);
  const { mode, rules } = settings;
  const text = mode === 'proxy' ? t('mode.proxyHelp', { address: `127.0.0.1:${settings.proxy_port}` })
    : mode === 'system_proxy' ? t('mode.systemHelp')
      : rules.apps.length && rules.apps_mode !== 'all' ? t(`advanced.note_${rules.apps_mode}`, { count: rules.apps.length }) : null;
  if (!text) return null;
  return (
    <button className="num min-h-10 rounded-md px-2 text-center text-sm text-muted hover:text-text" onClick={() => go({ name: 'advanced' })}>{text}</button>
  );
}

function Flag({ country, on }: { country: string | null; on: boolean }) {
  const src = country && FLAGS[country];
  return (
    <span className="relative flex h-9 w-9 shrink-0 items-center justify-center">
      {src
        ? <img src={src} alt={country} className="h-8 w-8 rounded-md border border-line" />
        : <span className="text-muted"><Icon name="globe" size={28} /></span>}
      {on && (
        <span className="absolute -top-1 -right-1 flex h-4 w-4 items-center justify-center rounded-full border border-surface bg-accent text-on-accent">
          <Icon name="check" size={10} />
        </span>
      )}
    </span>
  );
}

function ServerCard({ server, chosen }: { server: Server | undefined; chosen: boolean }) {
  const t = useT();
  const { state, active, exit, latency, go } = useStore();
  /** The results that were there when the button was pressed. New ones end the wait. */
  const [asked, setAsked] = useState<typeof latency | null>(null);
  const on = state.name === 'on' && server !== undefined && active?.id === server.id;
  const testing = asked === latency;
  // The helper may stop before it answers; the button must not stay busy.
  useEffect(() => {
    if (!testing) return;
    const id = setTimeout(() => setAsked(null), 15000);
    return () => clearTimeout(id);
  }, [testing]);
  const ms = server && (server.id in latency ? latency[server.id] : on ? active?.ms : undefined);
  const details = server && [...(on && exit ? [exit.ip] : []), ...server.kind.filter((k) => k !== '—')];
  return (
    <div className="flex items-stretch rounded-md border border-line bg-surface">
      <button className="flex min-w-0 flex-1 items-center gap-3 rounded-md py-2 pr-2 pl-3 text-left" onClick={() => go({ name: 'servers' })}>
        <Flag country={on ? exit?.country ?? null : null} on={on} />
        <span className="min-w-0 flex-1">
          <span className="block truncate font-semibold">{server?.name ?? t('home.auto')}</span>
          <span className="num block text-sm break-words text-muted">{details?.join(' · ') ?? t('home.fastest')}</span>
          {on && !chosen && <span className="sr-only">{t('home.chosenAuto')}</span>}
        </span>
        {!server && <Icon name="next" size={16} />}
      </button>
      {server && (
        <button className="flex min-w-15 shrink-0 flex-col items-center justify-center rounded-md px-2 text-muted hover:text-text"
          aria-label={t('home.measure', { name: server.name })} disabled={testing}
          onClick={() => { setAsked(latency); run(backend.testServer(server.id)); }}>
          <Icon name="gauge" />
          <span className="num text-sm" aria-live="polite">{testing ? '…' : ms === null ? t('servers.noAnswer') : ms === undefined ? t('host.test') : t('servers.ms', { ms })}</span>
        </button>
      )}
    </div>
  );
}

function Speed() {
  const t = useT();
  const traffic = useStore((s) => s.traffic) ?? { up: 0, down: 0, upTotal: 0, downTotal: 0 };
  const side = (icon: 'down' | 'up', label: string, speed: number, total: number) => (
    <div className="min-w-0 flex-1 px-3 py-2">
      <div className="flex items-center justify-center gap-1 text-sm text-muted"><Icon name={icon} size={13} />{label}</div>
      <div className="text-lg font-semibold">{bytes(speed)}/s</div>
      <div className="text-sm text-muted">{t('home.total', { total: bytes(total) })}</div>
    </div>
  );
  return (
    <div className="num flex w-full max-w-90 divide-x divide-line rounded-md border border-line bg-surface">
      {side('down', t('home.download'), traffic.down, traffic.downTotal)}
      {side('up', t('home.upload'), traffic.up, traffic.upTotal)}
    </div>
  );
}

function UsageLine({ view, serverId }: { view: View; serverId: string | null }) {
  const t = useT();
  const [now] = useState(() => Date.now());
  const group = view.groups.find((g) => g.servers.some((s) => s.id === serverId)) ?? view.groups.find((g) => g.usage);
  if (!group?.usage) return null;
  const { used, total, expire } = group.usage;
  const parts = [
    total !== null
      ? t('home.usageLeft', { left: bytes(Math.max(0, total - used)), total: bytes(total) })
      : t('home.used', { used: bytes(used) }),
  ];
  if (expire !== null) parts.push(t('home.days', { days: daysLeft(expire, now) }));
  return <div className="num text-center text-sm text-muted">{parts.join(' · ')}</div>;
}

export function Home() {
  const t = useT();
  const { view, state, since, active, go, moved } = useStore();
  const [askHttp, setAskHttp] = useState(false);
  const act = useProblemAction();
  if (!view) return null;

  const servers = view.groups.flatMap((g) => g.servers);
  const problem = state.name === 'problem' ? state.kind : null;
  const busy = isBusy(state);
  const on = state.name === 'on';
  const look = on ? 'on' : problem ? 'problem' : busy ? 'busy' : 'off';
  // The helper can be missing before any server exists, and that needs its own button.
  const empty = servers.length === 0 && problem !== 'ServiceMissing';
  const shownId = view.selected ?? active?.id ?? null;
  const shown = servers.find((s) => s.id === shownId);
  const paste = async (allow = false) => setAskHttp(await pasteLink(allow));

  const press = () => run(on || busy ? backend.disconnect() : backend.connect());

  return (
    <main className="flex h-full flex-col overflow-y-auto">
      <header className="flex shrink-0 items-center justify-between px-4 py-2">
        <h1 className="text-md font-semibold">{t('app')}</h1>
        <button className="icon-btn" aria-label={t('settings.title')} onClick={() => go({ name: 'settings' })}>
          <Icon name="settings" />
        </button>
      </header>

      {empty ? (
        <section className="flex flex-1 flex-col items-center justify-center gap-4 px-6 text-center">
          <p className="text-lg font-semibold">{t('home.empty')}</p>
          <button className="btn btn-primary" autoFocus={moved} onClick={() => void paste()}>{t('add.paste')}</button>
        </section>
      ) : (
        <>
          <section className="relative flex flex-1 flex-col items-center justify-center gap-3 px-4 py-2 text-center">
            <div className="halo" data-state={look}>
              <span className="ring" />
              <span className="ring" />
              <button className="power" data-state={look} autoFocus={moved} disabled={state.name === 'stopping'} onClick={press}
                aria-label={t(on ? 'home.disconnect' : busy ? 'home.cancel' : 'home.connect')}>
                <Icon name="power" size={44} />
              </button>
            </div>
            <ModeTab settings={view.settings} />
            <div key={state.name} className="appear flex min-h-16 flex-col items-center gap-1">
              {problem ? (
                <>
                  <p className="text-md text-danger">{t(`problem.${problem}.text`, { port: view.settings.proxy_port })}</p>
                  <button className="btn mt-2" onClick={() => act(problem)}>{t(`problem.${problem}.button`)}</button>
                </>
              ) : (
                <p className="text-lg font-semibold">{t(`state.${state.name}`)}</p>
              )}
              {on && <Uptime since={since} />}
            </div>
            {on && <div className="appear flex w-full justify-center"><Speed /></div>}
          </section>
          <section className="flex shrink-0 flex-col gap-2 px-4 pt-2 pb-3">
            <ServerCard server={shown} chosen={view.selected !== null} />
            <Limits settings={view.settings} />
            <Segments label={t('home.routing')} value={view.settings.route} options={[['everything', t('route.everything')], ['smart', t('route.smart')]]}
              onChange={(route) => run(backend.setSettings({ ...view.settings, route }))} />
            {view.leftOut > 0 && <p className="text-center text-sm text-muted">{t('home.leftOut', { count: view.leftOut })}</p>}
            <UsageLine view={view} serverId={shownId} />
          </section>
        </>
      )}
      {askHttp && (
        <Confirm title={t('add.httpTitle')} text={t('add.httpText')} yes={t('add.httpYes')} danger
          onYes={() => void paste(true)} onClose={() => setAskHttp(false)} />
      )}
    </main>
  );
}
