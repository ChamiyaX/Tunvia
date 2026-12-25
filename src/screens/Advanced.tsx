// SPDX-License-Identifier: GPL-3.0-or-later
import { useId, useState } from 'react';
import { Header, Icon } from '../components/ui';
import { run } from '../lib/add';
import { backend } from '../lib/backend';
import { useT } from '../lib/i18n';
import { useStore } from '../lib/store';
import type { Rules, Settings } from '../lib/types';
import { Choice, Section } from './Settings';

/** Saved when the field is left or Enter is pressed, so typing never reconnects. */
function Port({ value, onSave }: { value: number; onSave: (port: number) => void }) {
  const t = useT();
  const id = useId();
  const [text, setText] = useState(String(value));
  const port = Number(text);
  const ok = /^\d+$/.test(text) && port >= 1024 && port <= 65535;
  const save = () => { if (ok && port !== value) onSave(port); };
  return (
    <div className="py-1">
      <div className="flex min-h-12 flex-wrap items-center gap-x-4 gap-y-1">
        <label htmlFor={id} className="flex-1">{t('settings.port')}</label>
        <input id={id} className="field num w-24!" inputMode="numeric" maxLength={5} value={text} aria-invalid={!ok} aria-describedby={`${id}h`}
          onChange={(e) => setText(e.target.value)} onBlur={save} onKeyDown={(e) => { if (e.key === 'Enter') save(); }} />
      </div>
      <p id={`${id}h`} role={ok ? undefined : 'alert'} className={`text-sm ${ok ? 'text-muted' : 'text-danger'}`}>{t(ok ? 'settings.portText' : 'settings.badPort')}</p>
    </div>
  );
}

function Entries({ items, onRemove }: { items: string[]; onRemove: (item: string) => void }) {
  const t = useT();
  return (
    <ul>
      {items.map((item) => (
        <li key={item} className="flex items-center">
          <span className="min-w-0 flex-1 truncate text-muted">{item}</span>
          <button className="icon-btn" aria-label={t('advanced.remove', { name: item })} onClick={() => onRemove(item)}>
            <Icon name="close" size={16} />
          </button>
        </li>
      ))}
    </ul>
  );
}

function Sites({ title, help, items, onChange }: { title: string; help: string; items: string[]; onChange: (items: string[]) => void }) {
  const t = useT();
  const id = useId();
  const [text, setText] = useState('');
  const [bad, setBad] = useState(false);
  const add = async () => {
    const site = await backend.cleanSite(text);
    setBad(!site);
    if (!site) return;
    setText('');
    if (!items.includes(site)) onChange([...items, site]);
  };
  return (
    <div className="py-2">
      <label htmlFor={id}>{title}</label>
      <p id={`${id}h`} className="mb-2 text-sm text-muted">{help}</p>
      <form className="flex gap-2" onSubmit={(e) => { e.preventDefault(); run(add()); }}>
        <input id={id} className="field min-w-0 flex-1" placeholder="example.com" value={text} aria-invalid={bad} aria-describedby={`${id}h`}
          spellCheck={false} onChange={(e) => { setText(e.target.value); setBad(false); }} />
        <button className="btn" disabled={!text.trim()}>{t('advanced.add')}</button>
      </form>
      {bad && <p role="alert" className="mt-1 text-sm text-danger">{t('advanced.badSite')}</p>}
      <Entries items={items} onRemove={(item) => onChange(items.filter((i) => i !== item))} />
    </div>
  );
}

export function Advanced() {
  const t = useT();
  const { view, go } = useStore();
  if (!view) return null;
  const s = view.settings;
  const set = (change: Partial<Settings>) => run(backend.setSettings({ ...s, ...change }));
  const rules = (change: Partial<Rules>) => set({ rules: { ...s.rules, ...change } });
  const vpn = s.mode === 'vpn';
  const addApp = async () => {
    const app = await backend.pickApp();
    if (app && !s.rules.apps.some((a) => a.toLowerCase() === app.toLowerCase())) rules({ apps: [...s.rules.apps, app] });
  };

  return (
    <main className="flex h-full flex-col">
      <Header title={t('advanced.title')} onBack={() => go({ name: 'settings' })} />
      <div className="min-h-0 flex-1 overflow-y-auto">
        <Section title={t('advanced.apps')}>
          {vpn ? (
            <>
              <Choice label={t('advanced.appsMode')} value={s.rules.apps_mode} onChange={(apps_mode) => rules({ apps_mode })}
                options={[['all', t('advanced.all')], ['only', t('advanced.only')], ['except', t('advanced.except')]]} />
              {s.rules.apps_mode !== 'all' && (
                <>
                  <p className="text-sm text-muted">{t(s.rules.apps.length ? `advanced.help_${s.rules.apps_mode}` : 'advanced.noApps')}</p>
                  <Entries items={s.rules.apps} onRemove={(app) => rules({ apps: s.rules.apps.filter((a) => a !== app) })} />
                  <button className="btn my-2" onClick={() => run(addApp())}>{t('advanced.addApp')}</button>
                </>
              )}
            </>
          ) : <p className="py-1 text-sm text-muted">{t('advanced.appsVpnOnly')}</p>}
        </Section>
        <Section title={t('advanced.sites')}>
          <Sites title={t('advanced.direct')} help={t('advanced.directText')} items={s.rules.direct} onChange={(direct) => rules({ direct })} />
          <Sites title={t('advanced.blocked')} help={t('advanced.blockedText')} items={s.rules.blocked} onChange={(blocked) => rules({ blocked })} />
        </Section>
        <Section title={t('advanced.dns')}>
          <Choice label={t('advanced.dnsWho')} value={s.dns} onChange={(dns) => set({ dns })}
            options={[['cloudflare', 'Cloudflare'], ['google', 'Google'], ['quad9', 'Quad9'], ['adguard', 'AdGuard']]} />
          <p className="text-sm text-muted">{t(s.dns === 'adguard' ? 'advanced.dnsAdguard' : 'advanced.dnsText')}</p>
        </Section>
        <Section title={t('advanced.localProxy')}>
          <Port value={s.proxy_port} onSave={(proxy_port) => set({ proxy_port })} />
        </Section>
      </div>
    </main>
  );
}
