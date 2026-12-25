// SPDX-License-Identifier: GPL-3.0-or-later
import { useEffect, useId, useState } from 'react';
import { Dialog, Header } from '../components/ui';
import { run } from '../lib/add';
import { backend } from '../lib/backend';
import { useT } from '../lib/i18n';
import { useStore } from '../lib/store';
import type { HostField, HostOverride, HostProblem, HostTarget, ServerDetails, TestResult, Trust } from '../lib/types';

const EMPTY: HostOverride = { sni: null, host: null, address: null, trust: { kind: 'normal' } };
const blank = (v: HostOverride) => !v.sni && !v.host && !v.address;

/** Accepts hex, with or without colons, or base64. The Rust side checks it again. */
export function readPin(text: string): string | null {
  const t = text.trim().replace(/[:\s]/g, '');
  if (/^[0-9a-f]{64}$/i.test(t)) return t.toLowerCase();
  return /^[A-Za-z0-9+/_-]{43}=?$/.test(t) ? t : null;
}

function TrustChoice({ canSkip, xhttp, onChoose, onClose }: {
  canSkip: boolean; xhttp: boolean; onChoose: (t: Trust) => void; onClose: () => void;
}) {
  const t = useT();
  const [text, setText] = useState('');
  const [bad, setBad] = useState(false);
  const id = useId();
  const use = () => {
    const sha256 = readPin(text);
    if (sha256) onChoose({ kind: xhttp ? 'pinned_certificate' : 'pinned', sha256 });
    else setBad(true);
  };
  return (
    <Dialog title={t('host.trustTitle')} onClose={onClose}>
      <p className="mb-3 text-muted">{t('host.trustText')}</p>
      <label htmlFor={id} className="text-sm">{t('host.pin')}</label>
      <input id={id} className="field" value={text} aria-invalid={bad} spellCheck={false}
        onChange={(e) => { setText(e.target.value); setBad(false); }} />
      {bad && <p role="alert" className="mt-1 text-sm text-danger">{t('host.badPin')}</p>}
      <button className="btn btn-primary mt-3 w-full" onClick={use}>{t('host.usePin')}</button>
      {canSkip && (
        <div className="mt-4 border-t border-line pt-4">
          <p className="mb-2 text-sm text-warn">{t('host.skipWarn')}</p>
          <button className="btn btn-danger w-full" onClick={() => onChoose({ kind: 'unverified' })}>{t('host.skip')}</button>
        </div>
      )}
    </Dialog>
  );
}

function NameDialog({ onSave, onClose }: { onSave: (name: string) => void; onClose: () => void }) {
  const t = useT();
  const [name, setName] = useState('');
  return (
    <Dialog title={t('host.saveProfile')} onClose={onClose}>
      <form onSubmit={(e) => { e.preventDefault(); if (name.trim()) onSave(name.trim()); }}>
        <input className="field" autoFocus maxLength={80} value={name} aria-label={t('host.profileName')}
          placeholder={t('host.profileName')} onChange={(e) => setName(e.target.value)} />
        <div className="mt-4 flex flex-wrap justify-end gap-2">
          <button type="button" className="btn" onClick={onClose}>{t('common.cancel')}</button>
          <button className="btn btn-primary" disabled={!name.trim()}>{t('host.save')}</button>
        </div>
      </form>
    </Dialog>
  );
}

export function CustomHost({ target, title }: { target: HostTarget; title: string }) {
  const t = useT();
  const { view, state, go, say } = useStore();
  const [details, setDetails] = useState<ServerDetails | null>(null);
  const [ready, setReady] = useState(false);
  const [value, setValue] = useState<HostOverride>(EMPTY);
  const [showAddress, setShowAddress] = useState(false);
  const [error, setError] = useState<{ field: HostField; problem: HostProblem } | null>(null);
  const [result, setResult] = useState<TestResult | 'testing' | null>(null);
  const [dialog, setDialog] = useState<'trust' | 'name' | null>(null);
  const base = useId();
  const server = 'server' in target ? target.server : null;
  const group = 'group' in target ? target.group : null;

  useEffect(() => {
    const fill = (own: HostOverride | null) => {
      if (own) setValue(own);
      setShowAddress(!!own?.address);
      setReady(true);
    };
    run(server
      ? backend.serverDetails(server).then((d) => { setDetails(d); fill(d.own); })
      : backend.groupHost(group!).then(fill));
  }, [server, group]);

  if (!view || !ready) return null;
  const applies = details?.applies ?? { sni: true, host: true, address: true, sni_warning: false, can_skip_verification: false };
  const connected = state.name === 'on';

  // A changed name needs a new decision about the certificate.
  const edit = (field: HostField, text: string) => {
    setValue({ ...value, [field]: text || null, trust: { kind: 'normal' } });
    setError(null);
    setResult(null);
  };
  const save = async (v: HostOverride) => {
    const r = await backend.saveHost(target, v);
    if (r.status === 'invalid') setError(r);
    else if (r.status === 'needs_trust') setDialog('trust');
    else {
      if (r.skipped > 0) say({ key: 'host.skipped', values: { count: r.skipped } });
      go({ name: 'servers' });
    }
  };
  const test = async () => {
    setResult('testing');
    try {
      setResult(await backend.testHost(server!, value));
    } catch {
      setResult({ name: 'no_answer' });
    }
  };
  const saveProfile = async (name: string) => {
    const r = await backend.saveProfile(name, value);
    setDialog(null);
    if (r.status === 'invalid') setError(r);
  };

  const field = (name: HostField, own: string | null | undefined) => {
    const bad = error?.field === name ? error.problem : null;
    const suggest = bad && typeof bad === 'object' ? bad.suggest : null;
    return (
      <div className="mt-3">
        <label htmlFor={base + name} className="text-sm text-muted">{t(`host.${name}`)}</label>
        <input id={base + name} className="field" value={value[name] ?? ''} placeholder={own ?? t('host.own')} spellCheck={false}
          autoComplete="off" aria-invalid={!!bad} aria-describedby={bad ? `${base}${name}e` : undefined}
          onChange={(e) => edit(name, e.target.value)} />
        {bad && (
          <p id={`${base}${name}e`} role="alert" className="mt-1 text-sm text-danger">
            {t(`host.${suggest ? 'not_a_host' : (bad as string)}`)}{' '}
            {suggest && <button className="min-h-10 underline" onClick={() => edit(name, suggest)}>{t('host.use', { host: suggest })}</button>}
          </p>
        )}
      </div>
    );
  };

  return (
    <main className="flex h-full flex-col">
      <Header title={t('host.title')} onBack={() => go({ name: 'servers' })} />
      <div className="min-h-0 flex-1 overflow-y-auto p-4">
        <p className="mb-3 truncate font-semibold">{title}</p>
        {view.profiles.length > 0 && (
          <div>
            <label htmlFor={`${base}p`} className="text-sm text-muted">{t('host.saved')}</label>
            <select id={`${base}p`} className="field" value=""
              onChange={(e) => {
                const p = view.profiles.find((x) => x.id === e.target.value);
                setValue(p ? p.value : EMPTY);
                setShowAddress(!!p?.value.address);
                setError(null);
                setResult(null);
              }}>
              <option value="">
                {view.profiles.find((p) => p.value.sni === value.sni && p.value.host === value.host && p.value.address === value.address)?.name ?? t('host.none')}
              </option>
              {view.profiles.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
            </select>
          </div>
        )}
        {applies.sni && field('sni', details?.sni)}
        {applies.sni && applies.sni_warning && <p className="mt-1 text-sm text-warn">{t('host.reality')}</p>}
        {applies.host && field('host', details?.host)}
        <button className="mt-3 flex min-h-10 items-center gap-2 text-left" aria-expanded={showAddress} onClick={() => setShowAddress(!showAddress)}>
          <span aria-hidden="true">{showAddress ? '▾' : '▸'}</span>{t('host.changeAddress')}
        </button>
        {showAddress && field('address', details?.address)}
      </div>
      <div className="shrink-0 border-t border-line p-4">
        <p role="status" className={`num mb-2 min-h-5 text-sm ${result && result !== 'testing' && result.name !== 'works' ? 'text-danger' : 'text-muted'}`}>
          {result === 'testing' ? t('host.testing')
            : result ? t(`host.result.${result.name}`, result.name === 'works' ? { ms: result.ms } : {})
              : connected ? t('host.reconnects') : ''}
        </p>
        <div className="flex flex-wrap justify-between gap-2">
          {server ? <button className="btn" disabled={result === 'testing'} onClick={() => void test()}>{t('host.test')}</button> : <span />}
          <button className="btn btn-primary" onClick={() => run(save(value))}>{t('host.save')}</button>
        </div>
        <div className="mt-1 flex flex-wrap justify-between gap-2">
          <button className="min-h-10 text-accent" disabled={blank(value)} onClick={() => setDialog('name')}>{t('host.saveProfile')}</button>
          <button className="min-h-10 text-accent" onClick={() => { setValue(EMPTY); setResult(null); run(save(EMPTY)); }}>{t('host.reset')}</button>
        </div>
      </div>
      {dialog === 'trust' && (
        <TrustChoice canSkip={applies.can_skip_verification} xhttp={!!details?.xhttp} onClose={() => setDialog(null)}
          onChoose={(trust) => { const v = { ...value, trust }; setValue(v); setDialog(null); run(save(v)); }} />
      )}
      {dialog === 'name' && <NameDialog onSave={(n) => run(saveProfile(n))} onClose={() => setDialog(null)} />}
    </main>
  );
}
