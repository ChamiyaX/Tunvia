// SPDX-License-Identifier: GPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import en from '../locales/en.json';
import si from '../locales/si.json';
import { bytes, clock, daysLeft, importNotice, usageOver } from './format';

describe('format', () => {
  it('shows sizes', () => {
    expect([0, 999, 1000, 310_000, 4_200_000, 12.4e9, 150e9].map(bytes)).toEqual([
      '0 B', '999 B', '1 KB', '310 KB', '4.2 MB', '12.4 GB', '150 GB',
    ]);
  });
  it('shows time', () => {
    expect(clock(2530)).toBe('00:42:10');
    expect(clock(90_000)).toBe('25:00:00');
  });
  it('knows when a subscription is over', () => {
    expect(daysLeft(86_400 * 9, 0)).toBe(9);
    expect(usageOver({ used: 5, total: 5, expire: null }, 0)).toBe(true);
    expect(usageOver({ used: 5, total: null, expire: 10 }, 9_999)).toBe(false);
    expect(usageOver({ used: 5, total: null, expire: 10 }, 10_000)).toBe(true);
  });
  it('reports skipped servers', () => {
    const r = { reasons: [], insecureUrl: false };
    expect(importNotice({ added: 18, skipped: 2, ...r }).key).toBe('notice.importedSome');
    expect(importNotice({ added: 0, skipped: 2, ...r }).key).toBe('notice.nothingFound');
  });
});

describe('languages', () => {
  type Tree = { [k: string]: string | Tree };
  const flat = (o: Tree, at = ''): [string, string][] =>
    Object.entries(o).flatMap(([k, v]) => (typeof v === 'string' ? [[at + k, v] as [string, string]] : flat(v, `${at}${k}.`)));
  it('have the same keys and placeholders', () => {
    const holes = (t: string) => [...t.matchAll(/{{\w+}}/g)].map(String).sort();
    const other = new Map(flat(si));
    for (const [key, text] of flat(en)) {
      expect(other.has(key), key).toBe(true);
      expect(holes(other.get(key)!), key).toEqual(holes(text));
    }
    expect(other.size).toBe(flat(en).length);
  });
});
