// SPDX-License-Identifier: GPL-3.0-or-later
import { useId, useState, type ReactNode } from 'react';
import { Confirm, Dialog, Header, Icon, Menu, Switch } from '../components/ui';
import { run } from '../lib/add';
import { backend } from '../lib/backend';
import { useT } from '../lib/i18n';
import { useStore } from '../lib/store';
import type { HostProfile, Settings as Values } from '../lib/types';

export function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="border-b border-line px-4 py-3 last:border-0">
      <h2 className="mb-1 text-sm font-semibold text-muted">{title}</h2>
      {children}
    </section>
  );
}

export function Choice<T extends string>({ label, value, options, onChange }: {
  label: string; value: T; options: [T, string][]; onChange: (v: T) => void;
}) {
  const id = useId();
  return (
    <div className="flex min-h-12 flex-wrap items-center gap-x-4 gap-y-1 py-1">
      <label htmlFor={id} className="flex-1">{label}</label>
      <select id={id} className="field w-auto!" value={value} onChange={(e) => onChange(e.target.value as T)}>
        {options.map(([v, text]) => <option key={v} value={v}>{text}</option>)}
      </select>
    </div>
  );
}

function Rename({ profile, onClose }: { profile: HostProfile; onClose: () => void }) {
  const t = useT();
  const [name, setName] = useState(profile.name);
  return (
    <Dialog title={t('settings.rename')} onClose={onClose}>
      <form onSubmit={(e) => { e.preventDefault(); run(backend.renameProfile(profile.id, name.trim())); onClose(); }}>
        <input className="field" autoFocus maxLength={80} value={name} aria-label={t('host.profileName')} onChange={(e) => setName(e.target.value)} />
        <div className="mt-4 flex flex-wrap justify-end gap-2">
          <button type="button" className="btn" onClick={onClose}>{t('common.cancel')}</button>
          <button className="btn btn-primary" disabled={!name.trim()}>{t('host.save')}</button>
        </div>
      </form>
    </Dialog>
  );
}

function Developer() {
  const t = useT();
  const link = (page: 'developer' | 'support', text: string) => (
    <button role="link" className="min-h-10 min-w-10 text-left break-words text-accent underline underline-offset-4" onClick={() => run(backend.openPage(page))}>{text}</button>
  );
  const rows = [
    [t('about.company'), 'HelaCode'],
    [t('about.website'), link('developer', 'HelaCode')],
    [t('about.support'), link('support', 'support@helacode.lk')],
    [t('about.country'), t('about.sriLanka')],
  ] as const;
  return (
    <div className="selectable my-2 rounded-md border border-line bg-surface px-4 py-3">
      <p className="text-sm text-muted">{t('about.developer')}</p>
      <p className="text-md font-semibold">Chamidu Rathnayake</p>
      <p className="mt-1 text-sm text-muted">{t('about.text')}</p>
      <dl className="mt-2 border-t border-line pt-1">
        {rows.map(([name, value]) => (
          <div key={name} className="flex min-h-10 flex-wrap items-center gap-x-3">
            <dt className="w-24 shrink-0 text-sm text-muted">{name}</dt>
            <dd className="min-w-0">{value}</dd>
          </div>
        ))}
      </dl>
      <p className="mt-1 border-t border-line pt-2 text-sm text-muted">{t('about.copyright')}</p>
    </div>
  );
}

export function Settings() {
  const t = useT();
  const { view, go } = useStore();
  const [rename, setRename] = useState<HostProfile | null>(null);
  const [remove, setRemove] = useState<{ profile: HostProfile; users: string[] } | null>(null);
  if (!view) return null;
  const s = view.settings;
  const set = (change: Partial<Values>) => run(backend.setSettings({ ...s, ...change }));
  const ask = (profile: HostProfile) => run(backend.profileUsers(profile.id).then((users) => setRemove({ profile, users })));

  return (
    <main className="flex h-full flex-col">
      <Header title={t('settings.title')} onBack={() => go({ name: 'home' })} />
      <div className="min-h-0 flex-1 overflow-y-auto">
        <Section title={t('settings.general')}>
          <Switch label={t('settings.startWithWindows')} on={s.start_with_windows} onChange={(v) => set({ start_with_windows: v })} />
          <Switch label={t('settings.connectOnStart')} on={s.connect_on_start} onChange={(v) => set({ connect_on_start: v })} />
          <Choice label={t('settings.language')} value={s.language} options={[['en', 'English'], ['si', 'සිංහල']]} onChange={(language) => set({ language })} />
          <Choice label={t('settings.theme')} value={s.theme} onChange={(theme) => set({ theme })}
            options={[['system', t('settings.themeSystem')], ['light', t('settings.themeLight')], ['dark', t('settings.themeDark')]]} />
        </Section>
        <Section title={t('settings.connection')}>
          <h3 className="pt-1">{t('settings.savedHosts')}</h3>
          {view.profiles.length === 0 && <p className="text-sm text-muted">{t('settings.noHosts')}</p>}
          {view.profiles.map((p) => (
            <div key={p.id} className="flex items-center">
              <span className="min-w-0 flex-1 truncate text-muted">{p.name}</span>
              <Menu icon="more" label={t('servers.more', { name: p.name })} items={[
                { label: t('settings.rename'), run: () => setRename(p) },
                { label: t('settings.delete'), danger: true, run: () => ask(p) },
              ]} />
            </div>
          ))}
          <Switch label={t('settings.blockAds')} on={s.block_ads} onChange={(v) => set({ block_ads: v })} />
          <h3 className="pt-1">{t('settings.smartTitle')}</h3>
          <p className="text-sm text-muted">{t('settings.smartText')}</p>
          <button className="btn mt-3 mb-1 w-full justify-between! gap-3 text-left!" onClick={() => go({ name: 'advanced' })}>
            <span className="min-w-0 flex-1">
              <span className="block">{t('advanced.title')}</span>
              <span className="block text-sm text-muted">{t('advanced.about')}</span>
            </span>
            <Icon name="next" size={16} />
          </button>
        </Section>
        <Section title={t('settings.troubleshooting')}>
          <Switch label={t('settings.gvisor')} help={t('settings.gvisorText')} on={s.gvisor} onChange={(v) => set({ gvisor: v })} />
          <Switch label={t('settings.strict')} help={t('settings.strictText')} on={s.strict_route} onChange={(v) => set({ strict_route: v })} />
          <div className="flex flex-wrap gap-2 py-2">
            <button className="btn" onClick={() => run(backend.copyDiagnostics())}>{t('settings.copy')}</button>
            <button className="btn" onClick={() => run(backend.repair())}>{t('settings.repair')}</button>
          </div>
        </Section>
        <Section title={t('settings.about')}>
          <p className="num py-1">{t('settings.version', { version: view.version })}</p>
          <Developer />
          <div className="flex flex-wrap gap-2 py-2">
            <button className="btn" onClick={() => run(backend.openPage('licences'))}>{t('settings.licences')}</button>
            <button className="btn" onClick={() => run(backend.openPage('source'))}>{t('settings.source')}</button>
            <button className="btn" onClick={() => run(backend.checkUpdates())}>{t('settings.updates')}</button>
          </div>
        </Section>
      </div>
      {rename && <Rename profile={rename} onClose={() => setRename(null)} />}
      {remove && (
        <Confirm title={t('settings.deleteAsk', { name: remove.profile.name })} yes={t('settings.delete')} danger
          text={remove.users.length ? t('settings.deleteUsers', { names: remove.users.join(', ') }) : undefined}
          onYes={() => run(backend.deleteProfile(remove.profile.id))} onClose={() => setRemove(null)} />
      )}
    </main>
  );
}
