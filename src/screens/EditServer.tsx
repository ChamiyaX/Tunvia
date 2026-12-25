// SPDX-License-Identifier: GPL-3.0-or-later
import { useEffect, useId, useState, type ReactNode } from 'react';
import { Confirm, Dialog, Header, Switch } from '../components/ui';
import { run } from '../lib/add';
import { backend } from '../lib/backend';
import { useT } from '../lib/i18n';
import { useStore } from '../lib/store';
import type { Draft, DraftField, EditView, Group, SaveGroupResult } from '../lib/types';

function Field({ label, value, onChange, error, help, placeholder, inputMode }: {
  label: string; value: string; onChange: (v: string) => void; error?: string | false; help?: string;
  placeholder?: string; inputMode?: 'numeric';
}) {
  const id = useId();
  const note = error || help;
  return (
    <div className="mt-3">
      <label htmlFor={id} className="text-sm text-muted">{label}</label>
      <input id={id} className="field" value={value} placeholder={placeholder} spellCheck={false} autoComplete="off"
        inputMode={inputMode} aria-invalid={!!error} aria-describedby={note ? `${id}n` : undefined}
        onChange={(e) => onChange(e.target.value)} />
      {note && <p id={`${id}n`} role={error ? 'alert' : undefined} className={`mt-1 text-sm ${error ? 'text-danger' : 'text-muted'}`}>{note}</p>}
    </div>
  );
}

function Pick({ label, value, onChange, error, children }: {
  label: string; value: string; onChange: (v: string) => void; error?: string | false; children: ReactNode;
}) {
  const id = useId();
  return (
    <div className="mt-3">
      <label htmlFor={id} className="text-sm text-muted">{label}</label>
      <select id={id} className="field" value={value} aria-invalid={!!error} aria-describedby={error ? `${id}n` : undefined}
        onChange={(e) => onChange(e.target.value)}>{children}</select>
      {error && <p id={`${id}n`} role="alert" className="mt-1 text-sm text-danger">{error}</p>}
    </div>
  );
}

const NETWORKS = [['tcp', 'TCP'], ['ws', 'WebSocket'], ['grpc', 'gRPC'], ['http', 'HTTP'], ['http_upgrade', 'HTTPUpgrade'], ['xhttp', 'XHTTP']] as const;

export function EditServer({ server }: { server: string }) {
  const t = useT();
  const { view, state, go } = useStore();
  const [info, setInfo] = useState<EditView | null>(null);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [error, setError] = useState<DraftField | null>(null);
  const [saving, setSaving] = useState(false);

  useEffect(() => run(backend.editView(server).then((v) => { setInfo(v); setDraft(v.draft); })), [server]);

  if (!view || !info || !draft) return null;
  const { shows } = info;
  const inSubscription = view.groups.some((g) => g.subscription && g.servers.some((s) => s.id === server));
  const set = (change: Partial<Draft>) => { setDraft({ ...draft, ...change }); setError(null); };
  const bad = (field: DraftField) => error === field && t(`edit.error.${field}`);
  const back = () => go({ name: 'servers' });
  const save = async () => {
    setSaving(true);
    try {
      const r = await backend.saveServer(server, draft);
      if (r.status === 'saved') return back();
      setError(r.field);
      // Bring the message into view: the form is longer than the window.
      requestAnimationFrame(() => document.querySelector<HTMLElement>('[aria-invalid=true]')?.focus());
    } finally {
      setSaving(false);
    }
  };
  const secure = shows.quic || (shows.security && draft.security !== 'none');
  const reality = shows.security && draft.security === 'reality';

  return (
    <main className="flex h-full flex-col">
      <Header title={t('edit.title')} onBack={back} />
      <form className="flex min-h-0 flex-1 flex-col" onSubmit={(e) => { e.preventDefault(); run(save()); }}>
        <div className="min-h-0 flex-1 overflow-y-auto px-4 pt-1 pb-4">
          <Field label={t('edit.name')} value={draft.name} onChange={(name) => set({ name })} />
          <Field label={t('edit.address')} value={draft.server} error={bad('server')} onChange={(v) => set({ server: v })} />
          <Field label={t('edit.port')} value={draft.port ? String(draft.port) : ''} inputMode="numeric" error={bad('port')}
            onChange={(v) => set({ port: Number(v.replace(/\D/g, '').slice(0, 6)) })} />
          {shows.uuid && <Field label={t('edit.uuid')} value={draft.uuid} placeholder={t('edit.keep')} error={bad('uuid')} onChange={(uuid) => set({ uuid })} />}
          {shows.password && <Field label={t('edit.password')} value={draft.password} placeholder={t('edit.keep')} error={bad('password')} onChange={(password) => set({ password })} />}
          {shows.method && (
            <Pick label={t('edit.method')} value={draft.method} error={bad('method')} onChange={(method) => set({ method })}>
              {info.methods.map((m) => <option key={m}>{m}</option>)}
            </Pick>
          )}
          {shows.network && (
            <>
              <Pick label={t('edit.network')} value={draft.network} error={bad('network')} onChange={(v) => set({ network: v as Draft['network'] })}>
                {NETWORKS.map(([v, text]) => <option key={v} value={v}>{text}</option>)}
              </Pick>
              {draft.network !== 'tcp' && (
                <Field label={t(draft.network === 'grpc' ? 'edit.service' : 'edit.path')} value={draft.path} error={bad('path')} onChange={(path) => set({ path })} />
              )}
              {draft.network !== 'tcp' && draft.network !== 'grpc' && (
                <Field label={t('edit.host')} value={draft.host} error={bad('host')} onChange={(host) => set({ host })} />
              )}
            </>
          )}
          {shows.security && (
            <Pick label={t('edit.security')} value={draft.security} error={bad('security')} onChange={(v) => set({ security: v as Draft['security'] })}>
              <option value="none">{t('edit.none')}</option>
              <option value="tls">TLS</option>
              <option value="reality">Reality</option>
            </Pick>
          )}
          {reality && (
            <>
              <Field label={t('edit.publicKey')} value={draft.public_key} error={bad('public_key')} onChange={(v) => set({ public_key: v })} />
              <Field label={t('edit.shortId')} value={draft.short_id} error={bad('short_id')} onChange={(v) => set({ short_id: v })} />
            </>
          )}
          {secure && (
            <>
              <Field label={t('edit.sni')} value={draft.sni} placeholder={draft.server} error={bad('sni')} onChange={(sni) => set({ sni })} />
              <Field label={t('edit.alpn')} value={draft.alpn} placeholder={t('edit.automatic')} error={bad('alpn')} onChange={(alpn) => set({ alpn })} />
            </>
          )}
          {secure && !shows.quic && (
            <Pick label={t('edit.fingerprint')} value={draft.fingerprint} error={bad('fingerprint')} onChange={(fingerprint) => set({ fingerprint })}>
              <option value="">{t('edit.automatic')}</option>
              {info.fingerprints.map((f) => <option key={f}>{f}</option>)}
            </Pick>
          )}
          {shows.vision && draft.network === 'tcp' && secure && (
            <div className="mt-3"><Switch label={t('edit.vision')} on={draft.vision} onChange={(vision) => set({ vision })} /></div>
          )}
          {inSubscription && <p className="mt-3 text-sm text-muted">{t('edit.updates')}</p>}
        </div>
        <div className="shrink-0 border-t border-line p-4">
          {state.name === 'on' && <p className="mb-2 text-sm text-muted">{t('host.reconnects')}</p>}
          <div className="flex flex-wrap justify-between gap-2">
            {info.edited
              ? <button type="button" className="btn" disabled={saving} onClick={() => run(backend.undoEdit(server).then(back))}>{t('edit.undo')}</button>
              : <span />}
            <button className="btn btn-primary" disabled={saving}>{t('host.save')}</button>
          </div>
        </div>
      </form>
    </main>
  );
}

export function EditGroup({ group, onClose }: { group: Group; onClose: () => void }) {
  const t = useT();
  const [name, setName] = useState(group.name);
  const [link, setLink] = useState('');
  const [result, setResult] = useState<SaveGroupResult | null>(null);
  const [saving, setSaving] = useState(false);
  const save = async (allowHttp: boolean) => {
    setSaving(true);
    try {
      const r = await backend.saveGroup(group.id, name, link, allowHttp);
      if (r === 'saved') onClose();
      else setResult(r);
    } finally {
      setSaving(false);
    }
  };
  return (
    <>
      <Dialog title={t('edit.groupTitle')} onClose={onClose}>
        <form onSubmit={(e) => { e.preventDefault(); run(save(false)); }}>
          <Field label={t('edit.name')} value={name} onChange={setName} />
          <Field label={t('edit.link')} value={link} placeholder={t('edit.keep')} help={t('edit.linkText')}
            error={result !== null && result !== 'insecure' && t(`edit.link_error.${result}`)}
            onChange={(v) => { setLink(v); setResult(null); }} />
          <div className="mt-4 flex flex-wrap justify-end gap-2">
            <button type="button" className="btn" onClick={onClose}>{t('common.cancel')}</button>
            <button className="btn btn-primary" disabled={saving || !name.trim()}>{t('host.save')}</button>
          </div>
        </form>
      </Dialog>
      {result === 'insecure' && (
        <Confirm title={t('add.httpTitle')} text={t('add.httpText')} yes={t('add.httpYes')} danger
          onYes={() => run(save(true))} onClose={() => setResult(null)} />
      )}
    </>
  );
}
