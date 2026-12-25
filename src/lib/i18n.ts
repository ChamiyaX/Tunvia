// SPDX-License-Identifier: GPL-3.0-or-later
import i18next from 'i18next';
import { useStore } from './store';
import en from '../locales/en.json';
import si from '../locales/si.json';

void i18next.init({
  lng: 'en',
  fallbackLng: 'en',
  resources: { en: { translation: en }, si: { translation: si } },
  interpolation: { escapeValue: false }, // React escapes already
});

/** Text in the current language. Components using it update when the language changes. */
export function useT() {
  const language = useStore((s) => s.view?.settings.language ?? 'en');
  return (key: string, values?: Record<string, string | number>): string => i18next.t(key, { ...values, lng: language });
}
