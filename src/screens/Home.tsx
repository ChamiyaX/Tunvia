// SPDX-License-Identifier: GPL-3.0-or-later
import { useEffect, useState } from 'react';
import { Confirm, Icon } from '../components/ui';
import { pasteLink, run } from '../lib/add';
import { backend } from '../lib/backend';
import { bytes, clock, daysLeft, isBusy } from '../lib/format';
import { useT } from '../lib/i18n';
import { useStore } from '../lib/store';
import type { ProblemKind, Settings, View } from '../lib/types';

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

function ModeChoice({ settings }: { settings: Settings }) {
  const t = useT();
  const help = { proxy: 'mode.proxyHelp', system_proxy: 'mode.systemHelp', vpn: 'mode.vpnHelp' }[settings.mode];
  return (
    <div>
      <Segments label={t('mode.label')} value={settings.mode} onChange={(mode) => run(backend.setSettings({ ...settings, mode }))}
        options={[['proxy', t('mode.proxy')], ['system_proxy', t('mode.system_proxy')], ['vpn', t('mode.vpn')]]} />
      <p className="selectable num mt-1 text-center text-sm text-muted">{t(help, { address: `127.0.0.1:${settings.proxy_port}` })}</p>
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
          <section className="flex flex-1 flex-col items-center justify-center gap-3 px-4 py-2 text-center">
            <button className="power shrink-0" data-state={on ? 'on' : problem ? 'problem' : busy ? 'busy' : 'off'} autoFocus={moved}
              disabled={state.name === 'stopping'} onClick={press}
              aria-label={t(on ? 'home.disconnect' : busy ? 'home.cancel' : 'home.connect')}>
              <Icon name="power" size={44} />
            </button>
            <div className="flex min-h-16 flex-col items-center gap-1">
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
            {on && <Speed />}
          </section>
          <section className="flex shrink-0 flex-col gap-2 px-4 pt-2 pb-3">
            <button className="btn w-full justify-between! gap-3 text-left!" onClick={() => go({ name: 'servers' })}>
              <span className="min-w-0 flex-1">
                <span className="block truncate font-semibold">{shown?.name ?? t('home.auto')}</span>
                <span className="block text-sm text-muted">
                  {view.selected ? t('home.chosenByYou') : shown ? t('home.chosenAuto') : t('home.fastest')}
                </span>
              </span>
              {on && active?.ms != null && active.id === shownId && (
                <span className="num text-sm text-muted">{t('servers.ms', { ms: active.ms })}</span>
              )}
              <Icon name="next" size={16} />
            </button>
            <ModeChoice settings={view.settings} />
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
