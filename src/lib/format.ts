// SPDX-License-Identifier: GPL-3.0-or-later
import type { ImportResult, State, Usage } from './types';

/** 1000-based, as providers and Windows' network pages show it. */
export function bytes(n: number): string {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let i = 0;
  while (n >= 999.5 && i < units.length - 1) {
    n /= 1000;
    i++;
  }
  return `${i < 2 || n >= 100 ? Math.round(n) : Number(n.toFixed(1))} ${units[i]}`;
}

export function clock(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  return [Math.floor(s / 3600), Math.floor(s / 60) % 60, s % 60].map((n) => String(n).padStart(2, '0')).join(':');
}

export function daysLeft(expire: number, nowMs: number): number {
  return Math.max(0, Math.ceil((expire * 1000 - nowMs) / 86_400_000));
}

export const usageOver = (u: Usage, nowMs: number) =>
  (u.expire !== null && u.expire * 1000 <= nowMs) || (u.total !== null && u.used >= u.total);

export const isBusy = (s: State) => s.name === 'starting' || s.name === 'checking' || s.name === 'stopping';

export function importNotice(r: ImportResult) {
  const key = r.added === 0 ? 'notice.nothingFound' : r.skipped > 0 ? 'notice.importedSome' : 'notice.imported';
  return { key, values: { count: r.added, skipped: r.skipped } };
}
