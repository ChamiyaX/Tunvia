// SPDX-License-Identifier: GPL-3.0-or-later
import { useVirtualizer } from '@tanstack/react-virtual';
import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import { Confirm, Dialog, Header, Icon, Menu } from '../components/ui';
import { EditGroup } from './EditServer';
import { importFile, importQr, pasteLink, run } from '../lib/add';
import { backend } from '../lib/backend';
import { useT } from '../lib/i18n';
import { useStore } from '../lib/store';
import type { Group, Server, ServerDetails } from '../lib/types';

type Row = { kind: 'auto' } | { kind: 'group'; group: Group } | { kind: 'server'; server: Server };

function Dot({ on }: { on: boolean }) {
  return (
    <span className={`grid h-4 w-4 shrink-0 place-items-center rounded-full border ${on ? 'border-accent' : 'border-muted'}`}>
      {on && <span className="h-2 w-2 rounded-full bg-accent" />}
    </span>
  );
}

function Details({ id, onClose }: { id: string; onClose: () => void }) {
  const t = useT();
  const [d, setD] = useState<ServerDetails | null>(null);
  useEffect(() => run(backend.serverDetails(id).then(setD)), [id]);
  if (!d) return null;
  const rows = [
    ['protocol', d.protocol], ['transport', d.transport], ['security', d.security], ['address', d.address], ['port', String(d.port)],
  ] as const;
  return (
    <Dialog title={d.name} onClose={onClose}>
      <dl className="selectable grid grid-cols-[auto_1fr] gap-x-4 gap-y-2">
        {rows.map(([k, v]) => (
          <div key={k} className="contents">
            <dt className="text-muted">{t(`details.${k}`)}</dt>
            <dd className="min-w-0 break-words">{v}</dd>
          </div>
        ))}
      </dl>
      <div className="mt-4 flex justify-end"><button className="btn" onClick={onClose}>{t('common.close')}</button></div>
    </Dialog>
  );
}

export function Servers() {
  const t = useT();
  const { view, latency, go } = useStore();
  const [query, setQuery] = useState('');
  const [clip, setClip] = useState(false);
  const [askHttp, setAskHttp] = useState(false);
  const [details, setDetails] = useState<string | null>(null);
  const [remove, setRemove] = useState<{ name: string; run: () => Promise<void> } | null>(null);
  const [edit, setEdit] = useState<Group | null>(null);
  const [focus, setFocus] = useState(0);
  const scroller = useRef<HTMLDivElement>(null);

  useEffect(() => {
    run(backend.testLatency());
    backend.clipboardHasLink().then(setClip, () => {});
  }, []);

  const total = view?.groups.reduce((n, g) => n + g.servers.length, 0) ?? 0;
  const rows = useMemo(() => {
    const q = query.trim().toLocaleLowerCase();
    const out: Row[] = q ? [] : [{ kind: 'auto' }];
    for (const group of view?.groups ?? []) {
      const servers = q ? group.servers.filter((s) => s.name.toLocaleLowerCase().includes(q)) : group.servers;
      if (q && servers.length === 0) continue;
      out.push({ kind: 'group', group });
      servers.forEach((server) => out.push({ kind: 'server', server }));
    }
    return out;
  }, [view?.groups, query]);

  // The React compiler is not used here, so this hook is safe.
  // eslint-disable-next-line react-hooks/incompatible-library
  const list = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scroller.current,
    estimateSize: (i) => (rows[i]?.kind === 'server' ? 48 : 64),
    overscan: 10,
  });

  if (!view) return null;
  const pick = (id: string | null) => run(backend.select(id));
  const paste = async (allow = false) => setAskHttp(await pasteLink(allow));
  const add = [
    { label: t(clip ? 'add.pasteFound' : 'add.paste'), run: () => void paste() },
    { label: t('add.qr'), run: () => void importQr() },
    { label: t('add.file'), run: () => void importFile() },
  ];

  const canFocus = (i: number) => rows[i] !== undefined && rows[i].kind !== 'group';
  const first = rows.findIndex((_, i) => canFocus(i));
  const current = canFocus(focus) ? focus : first;
  const move = (e: KeyboardEvent) => {
    let next = current;
    const step = { ArrowDown: 1, ArrowUp: -1, PageDown: 10, PageUp: -10, Home: -rows.length, End: rows.length }[e.key];
    if (step === undefined) return;
    e.preventDefault();
    next = Math.min(rows.length - 1, Math.max(0, current + step));
    while (rows[next]?.kind === 'group') next += step > 0 ? 1 : -1;
    if (!canFocus(next)) return;
    setFocus(next);
    list.scrollToIndex(next);
    requestAnimationFrame(() => scroller.current?.querySelector<HTMLElement>(`[data-row="${next}"]`)?.focus());
  };

  const row = (r: Row, i: number) => {
    if (r.kind === 'group') {
      const { group } = r;
      const groupName = group.name || t('servers.manual');
      return (
        <div className="px-4 pt-4 pb-1">
          <div className="flex items-center">
            <h2 className="min-w-0 flex-1 truncate text-sm font-semibold text-muted">{groupName}</h2>
            {group.subscription && (
              <button className="icon-btn" aria-label={`${t('servers.update')}: ${groupName}`} onClick={() => run(backend.updateSubscription(group.id))}>
                <Icon name="refresh" size={16} />
              </button>
            )}
            <Menu icon="more" label={t('servers.more', { name: groupName })} items={[
              ...(group.subscription ? [{ label: t('servers.edit'), run: () => setEdit(group) }] : []),
              { label: t('host.title'), run: () => go({ name: 'host', target: { group: group.id }, title: groupName }) },
              { label: t('servers.remove'), danger: true, run: () => setRemove({ name: groupName, run: () => backend.removeGroup(group.id) }) },
            ]} />
          </div>
          {group.updateFailed && <p className="text-sm text-warn">{t('servers.updateFailed')}</p>}
        </div>
      );
    }
    const server = r.kind === 'server' ? r.server : null;
    const checked = view.selected === (server?.id ?? null);
    const ms = server ? latency[server.id] : undefined;
    const labels = [server?.edited && t('servers.edited'), server?.customHost && t('servers.customHost'), server?.notVerified && t('servers.notVerified')].filter(Boolean);
    return (
      <div className="flex items-center px-2">
        <button role="radio" aria-checked={checked} data-row={i} tabIndex={i === current ? 0 : -1} onFocus={() => setFocus(i)}
          onClick={() => pick(server?.id ?? null)}
          className="flex min-h-12 min-w-0 flex-1 items-center gap-3 rounded-md px-2 py-1 text-left hover:bg-surface">
          <Dot on={checked} />
          <span className="min-w-0 flex-1">
            <span className={`block truncate ${checked ? 'font-semibold' : ''}`}>{server?.name ?? t('home.auto')}</span>
            {!server && <span className="block text-sm text-muted">{t('home.fastest')}</span>}
            {labels.length > 0 && <span className={`block text-sm ${server?.notVerified ? 'text-warn' : 'text-muted'}`}>{labels.join(' · ')}</span>}
          </span>
          {ms !== undefined && (
            <span className="num shrink-0 text-sm text-muted">{ms === null ? t('servers.noAnswer') : t('servers.ms', { ms })}</span>
          )}
        </button>
        {server && (
          <Menu icon="more" tabIndex={i === current ? 0 : -1} label={t('servers.more', { name: server.name })} items={[
            { label: t('servers.edit'), run: () => go({ name: 'edit', server: server.id }) },
            { label: t('host.title'), run: () => go({ name: 'host', target: { server: server.id }, title: server.name }) },
            { label: t('servers.details'), run: () => setDetails(server.id) },
            { label: t('servers.remove'), danger: true, run: () => setRemove({ name: server.name, run: () => backend.removeServer(server.id) }) },
          ]} />
        )}
      </div>
    );
  };

  return (
    <main className="flex h-full flex-col">
      <Header title={t('servers.title')} onBack={() => go({ name: 'home' })}>
        <Menu icon="plus" label={t('servers.add')} items={add} />
      </Header>
      {total >= 8 && (
        <div className="shrink-0 px-4 pt-3 pb-1">
          <input type="search" className="field" placeholder={t('servers.search')} aria-label={t('servers.search')}
            value={query} onChange={(e) => setQuery(e.target.value)} />
        </div>
      )}
      {rows.length === 0 && <p className="p-4 text-muted">{t('servers.none')}</p>}
      <div ref={scroller} className="min-h-0 flex-1 overflow-y-auto pb-2" onKeyDown={move}>
        <div role="radiogroup" aria-label={t('servers.title')} className="relative" style={{ height: list.getTotalSize() }}>
          {list.getVirtualItems().map((v) => (
            <div key={v.key} data-index={v.index} ref={list.measureElement} className="absolute top-0 left-0 w-full"
              style={{ transform: `translateY(${v.start}px)` }}>
              {row(rows[v.index]!, v.index)}
            </div>
          ))}
        </div>
      </div>
      {details && <Details id={details} onClose={() => setDetails(null)} />}
      {edit && <EditGroup group={edit} onClose={() => setEdit(null)} />}
      {remove && (
        <Confirm title={t('servers.removeAsk', { name: remove.name })} yes={t('servers.remove')} danger
          onYes={() => run(remove.run())} onClose={() => setRemove(null)} />
      )}
      {askHttp && (
        <Confirm title={t('add.httpTitle')} text={t('add.httpText')} yes={t('add.httpYes')} danger
          onYes={() => void paste(true)} onClose={() => setAskHttp(false)} />
      )}
    </main>
  );
}
