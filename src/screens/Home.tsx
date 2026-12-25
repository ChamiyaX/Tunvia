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
      case 'CoreCrashed': return run(backend.copyDiagnostics());
      default: return run(backend.connect());
    }
  };
}

function Routing({ settings }: { settings: Settings }) {
  const t = useT();
  const options = ['everything', 'smart'] as const;
  const pick = (route: Settings['route']) => run(backend.setSettings({ ...settings, route }));
  return (
    <div role="radiogroup" aria-label={t('home.routing')} className="flex rounded-md border border-line bg-surface p-1"
      onKeyDown={(e) => {
        if (!e.key.startsWith('Arrow')) return;
        const other = settings.route === 'smart' ? 'everything' : 'smart';
        pick(other);
        e.currentTarget.querySelector<HTMLElement>(`[data-route=${other}]`)?.focus();
        e.preventDefault();
      }}>
      {options.map((r) => (
        <button key={r} role="radio" data-route={r} aria-checked={settings.route === r} tabIndex={settings.route === r ? 0 : -1}
          onClick={() => pick(r)}
          className={`min-h-10 flex-1 rounded-md border px-2 py-2 ${settings.route === r ? 'border-accent font-semibold text-accent' : 'border-transparent text-muted'}`}>
          {t(`route.${r}`)}
        </button>
      ))}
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
  const { view, state, since, traffic, active, go, moved } = useStore();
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
          <section className="flex flex-1 flex-col items-center justify-center gap-4 px-6 py-4 text-center">
            <button className="power shrink-0" data-state={on ? 'on' : problem ? 'problem' : busy ? 'busy' : 'off'} autoFocus={moved}
              disabled={state.name === 'stopping'} onClick={press}
              aria-label={t(on ? 'home.disconnect' : busy ? 'home.cancel' : 'home.connect')}>
              <Icon name="power" size={44} />
            </button>
            <div className="flex min-h-16 flex-col items-center gap-1">
              {problem ? (
                <>
                  <p className="text-md text-danger">{t(`problem.${problem}.text`)}</p>
                  <button className="btn mt-2" onClick={() => act(problem)}>{t(`problem.${problem}.button`)}</button>
                </>
              ) : (
                <p className="text-lg font-semibold">{t(`state.${state.name}`)}</p>
              )}
              {on && <Uptime since={since} />}
              {on && traffic && (
                <div className="num mt-3 flex gap-6 text-sm">
                  <span className="flex items-center gap-1"><Icon name="down" size={13} /><span className="sr-only">{t('home.download')}</span>{bytes(traffic.down)}/s</span>
                  <span className="flex items-center gap-1"><Icon name="up" size={13} /><span className="sr-only">{t('home.upload')}</span>{bytes(traffic.up)}/s</span>
                </div>
              )}
            </div>
          </section>
          <section className="flex shrink-0 flex-col gap-3 p-4">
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
            <Routing settings={view.settings} />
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
