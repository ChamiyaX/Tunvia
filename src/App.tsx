// SPDX-License-Identifier: GPL-3.0-or-later
import { lazy, Suspense, useEffect } from 'react';
import { Confirm } from './components/ui';
import { run } from './lib/add';
import { backend, canFake } from './lib/backend';
import { useT } from './lib/i18n';
import { useStore } from './lib/store';
import { Advanced } from './screens/Advanced';
import { CustomHost } from './screens/CustomHost';
import { EditServer } from './screens/EditServer';
import { Home } from './screens/Home';
import { Servers } from './screens/Servers';
import { Settings } from './screens/Settings';

const Switcher = __FAKE__ && canFake ? lazy(() => import('./components/FakeSwitcher')) : null;

function useTheme() {
  const theme = useStore((s) => s.view?.settings.theme ?? 'system');
  const language = useStore((s) => s.view?.settings.language ?? 'en');
  useEffect(() => {
    const dark = matchMedia('(prefers-color-scheme: dark)');
    const set = () => {
      document.documentElement.dataset.theme = theme === 'system' ? (dark.matches ? 'dark' : 'light') : theme;
    };
    set();
    dark.addEventListener('change', set);
    return () => dark.removeEventListener('change', set);
  }, [theme]);
  useEffect(() => {
    document.documentElement.lang = language;
  }, [language]);
}

/** Reads state changes to screen readers, whichever screen is open. */
function Announcer() {
  const t = useT();
  const state = useStore((s) => s.state);
  const port = useStore((s) => s.view?.settings.proxy_port ?? 0);
  return (
    <div className="sr-only" role="status" aria-live="polite">
      {state.name === 'problem' ? t(`problem.${state.kind}.text`, { port }) : t(`state.${state.name}`)}
    </div>
  );
}

function Notice() {
  const t = useT();
  const { notice, say } = useStore();
  useEffect(() => {
    if (!notice) return;
    const id = setTimeout(() => say(null), 6000);
    return () => clearTimeout(id);
  }, [notice, say]);
  return (
    <div role="status" aria-live="polite" className="pointer-events-none fixed inset-x-4 bottom-4 z-20">
      {notice && (
        <div className="pointer-events-auto flex items-center gap-2 rounded-md border border-line bg-surface py-1 pr-1 pl-4">
          <span className="min-w-0 flex-1 py-1 text-sm">{t(notice.key, notice.values)}</span>
          <button className="icon-btn" aria-label={t('common.close')} onClick={() => say(null)}>✕</button>
        </div>
      )}
    </div>
  );
}

function LinkQuestion() {
  const t = useT();
  const link = useStore((s) => s.link);
  if (!link) return null;
  const answer = (yes: boolean) => {
    // Confirm calls onYes and then onClose; only the first answer counts.
    if (!useStore.getState().link) return;
    useStore.setState({ link: null });
    run(backend.answerLink(yes));
  };
  return (
    <Confirm title={t('add.linkTitle', { host: link.host })} text={t('add.linkText')} yes={t('add.linkYes')}
      onYes={() => answer(true)} onClose={() => answer(false)} />
  );
}

export function App() {
  const { screen, go, apply } = useStore();
  useTheme();
  useEffect(() => {
    let stop: (() => void) | undefined;
    run(backend.listen(apply).then((f) => { stop = f; return backend.load(); }));
    return () => stop?.();
  }, [apply]);
  useEffect(() => {
    const back = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && screen.name !== 'home') go({ name: screen.name === 'host' || screen.name === 'edit' ? 'servers' : screen.name === 'advanced' ? 'settings' : 'home' });
    };
    window.addEventListener('keydown', back);
    return () => window.removeEventListener('keydown', back);
  }, [screen, go]);

  return (
    <>
      {screen.name === 'home' && <Home />}
      {screen.name === 'servers' && <Servers />}
      {screen.name === 'settings' && <Settings />}
      {screen.name === 'advanced' && <Advanced />}
      {screen.name === 'host' && <CustomHost target={screen.target} title={screen.title} />}
      {screen.name === 'edit' && <EditServer server={screen.server} />}
      <Announcer />
      <Notice />
      <LinkQuestion />
      {Switcher && <Suspense><Switcher /></Suspense>}
    </>
  );
}
